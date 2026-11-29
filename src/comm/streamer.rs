use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::comm::grbl::{GrblConnection, GrblEvent};
use crate::comm::status::{GrblState, GrblStatus};

pub enum StreamerCommand {
    Connect { port: String, baudrate: u32 },
    Disconnect,
    Start { lines: Vec<String> },
    Pause,
    Resume,
    Stop,
    Jog { dx: f64, dy: f64, feed: f64 },
    Home,
    Unlock,
    Shutdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamerState {
    Idle,
    Running,
    Paused,
    Stopping,
}

const RX_BUFFER_SIZE: usize = 120;
const OK_TIMEOUT: Duration = Duration::from_secs(10);
const STATUS_POLL_INTERVAL: Duration = Duration::from_millis(250);
const MAX_RESENDS: u32 = 5;

pub struct Streamer {
    cmd_tx: Sender<StreamerCommand>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Streamer {
    pub fn spawn(events_tx: Sender<GrblEvent>) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<StreamerCommand>();

        let handle = thread::spawn(move || {
            run_loop(cmd_rx, events_tx);
        });

        Self {
            cmd_tx,
            handle: Some(handle),
        }
    }

    pub fn send(&self, cmd: StreamerCommand) {
        if self.cmd_tx.send(cmd).is_err() {
            log::error!("streamer thread is dead");
        }
    }

    pub fn shutdown(mut self) {
        let _ = self.cmd_tx.send(StreamerCommand::Shutdown);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

struct InFlightLine {
    text: String,
    bytes: usize,
}

fn laser_off(g: &mut GrblConnection) {
    let _ = g.write_line_raw("M5");
}

fn send_tracked(
    g: &mut GrblConnection,
    line: &str,
    in_flight: &mut VecDeque<InFlightLine>,
    current_bytes: &mut usize,
) {
    if g.write_line_raw(line).is_err() {
        return;
    }
    let bytes = line.len() + 1;
    *current_bytes += bytes;
    in_flight.push_back(InFlightLine {
        text: line.to_string(),
        bytes,
    });
}

fn run_loop(cmd_rx: Receiver<StreamerCommand>, events_tx: Sender<GrblEvent>) {
    let mut grbl: Option<GrblConnection> = None;
    let mut state = StreamerState::Idle;

    let mut in_flight: VecDeque<InFlightLine> = VecDeque::new();
    let mut current_bytes: usize = 0;

    let mut pending: VecDeque<String> = VecDeque::new();
    let mut deferred: VecDeque<String> = VecDeque::new();
    let mut sent_total: usize = 0;
    let mut total: usize = 0;

    let mut last_laser_on: Option<String> = None;
    let mut stalled_resends: u32 = 0;

    let mut last_ok_at = Instant::now();
    let mut last_status_poll = Instant::now();
    let mut job_failed = false;

    loop {
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                StreamerCommand::Connect { port, baudrate } => {
                    let _ = events_tx.send(GrblEvent::Error(format!("Connecting to {}...", port)));
                    match GrblConnection::open(&port, baudrate) {
                        Ok(mut conn) => {
                            match conn.fetch_settings() {
                                Ok(settings) => {
                                    if let Some((w, h)) = settings.work_area {
                                        log::info!(
                                            "Work area from controller: {:.1} x {:.1} mm",
                                            w,
                                            h
                                        );
                                    } else {
                                        log::warn!("Failed to retrieve work area from controller");
                                    }
                                    if let Some(spindle) = settings.spindle_max {
                                        log::info!(
                                            "Full-scale S from controller: $30={:.0}",
                                            spindle
                                        );
                                    } else {
                                        log::warn!(
                                            "Controller did not report $30; assuming full-scale S 1000"
                                        );
                                    }
                                    match settings.laser_mode {
                                        Some(true) => log::info!("Laser mode is on ($32=1)"),
                                        Some(false) => log::warn!(
                                            "Laser mode is off ($32=0): travel moves keep the laser on and M4 dynamic power is ignored"
                                        ),
                                        None => log::warn!("Controller did not report $32"),
                                    }
                                    let _ = events_tx.send(GrblEvent::Settings(settings));
                                }
                                Err(e) => log::warn!("Failed to read controller settings: {}", e),
                            }
                            grbl = Some(conn);
                            let _ = events_tx.send(GrblEvent::Connected);
                        }
                        Err(e) => {
                            let _ = events_tx.send(GrblEvent::Error(e.to_string()));
                            let _ = events_tx.send(GrblEvent::Disconnected);
                        }
                    }
                }
                StreamerCommand::Disconnect => {
                    if let Some(mut g) = grbl.take() {
                        laser_off(&mut g);
                        g.close();
                    }
                    in_flight.clear();
                    pending.clear();
                    deferred.clear();
                    current_bytes = 0;
                    state = StreamerState::Idle;
                    job_failed = false;
                    last_laser_on = None;
                    stalled_resends = 0;
                    let _ = events_tx.send(GrblEvent::Disconnected);
                }
                StreamerCommand::Start { lines } => {
                    if grbl.is_none() {
                        let _ = events_tx.send(GrblEvent::Error("not connected".into()));
                        continue;
                    }
                    pending = lines.into_iter().collect();
                    total = pending.len();
                    sent_total = 0;
                    in_flight.clear();
                    deferred.clear();
                    current_bytes = 0;
                    job_failed = false;
                    last_laser_on = None;
                    stalled_resends = 0;
                    last_ok_at = Instant::now();
                    state = StreamerState::Running;
                    let _ = events_tx.send(GrblEvent::JobStarted { total_lines: total });
                }
                StreamerCommand::Pause => {
                    if state == StreamerState::Running {
                        if let Some(g) = grbl.as_mut() {
                            send_tracked(g, "M5", &mut in_flight, &mut current_bytes);
                            let _ = g.feed_hold();
                        }
                        state = StreamerState::Paused;
                    }
                }
                StreamerCommand::Resume => {
                    if state == StreamerState::Paused {
                        if let Some(g) = grbl.as_mut() {
                            if let Some(line) = last_laser_on.clone() {
                                send_tracked(g, &line, &mut in_flight, &mut current_bytes);
                            }
                            let _ = g.cycle_start();
                        }
                        state = StreamerState::Running;
                        last_ok_at = Instant::now();
                    }
                }
                StreamerCommand::Stop => {
                    if matches!(state, StreamerState::Running | StreamerState::Paused) {
                        state = StreamerState::Stopping;
                    }
                }
                StreamerCommand::Jog { dx, dy, feed } => {
                    if state == StreamerState::Idle {
                        if let Some(g) = grbl.as_mut() {
                            let _ = g.jog(dx, dy, feed);
                        }
                    } else {
                        let _ =
                            events_tx.send(GrblEvent::Error("jog ignored: job is running".into()));
                    }
                }
                StreamerCommand::Home => {
                    if state == StreamerState::Idle {
                        if let Some(g) = grbl.as_mut() {
                            let _ = g.home();
                        }
                    } else {
                        let _ =
                            events_tx.send(GrblEvent::Error("home ignored: job is running".into()));
                    }
                }
                StreamerCommand::Unlock => {
                    if state == StreamerState::Idle {
                        if let Some(g) = grbl.as_mut() {
                            let _ = g.unlock();
                        }
                    } else {
                        let _ = events_tx
                            .send(GrblEvent::Error("unlock ignored: job is running".into()));
                    }
                }
                StreamerCommand::Shutdown => {
                    if let Some(mut g) = grbl.take() {
                        g.close();
                    }
                    return;
                }
            }
        }

        if state == StreamerState::Stopping {
            if let Some(g) = grbl.as_mut() {
                laser_off(g);
                let _ = g.soft_reset();
            }
            pending.clear();
            in_flight.clear();
            deferred.clear();
            current_bytes = 0;
            state = StreamerState::Idle;
            job_failed = false;
            last_laser_on = None;
            stalled_resends = 0;
            let _ = events_tx.send(GrblEvent::JobFinished { success: false });
        }

        if let Some(g) = grbl.as_mut() {
            let mut incoming: Vec<String> = Vec::new();

            for _ in 0..8 {
                if let Some(line) = deferred.pop_front() {
                    incoming.push(line);
                    continue;
                }
                match g.read_line() {
                    Ok(Some(line)) => incoming.push(line),
                    Ok(None) => break,
                    Err(e) => {
                        let _ = events_tx.send(GrblEvent::Error(e.to_string()));
                        break;
                    }
                }
            }

            for line in incoming {
                if let Some(st) = GrblStatus::parse(&line) {
                    let _ = events_tx.send(GrblEvent::Status(st));
                } else if line == "ok" {
                    if let Some(sent) = in_flight.pop_front() {
                        current_bytes = current_bytes.saturating_sub(sent.bytes);
                        sent_total += 1;
                    }
                    stalled_resends = 0;
                    last_ok_at = Instant::now();
                    let _ = events_tx.send(GrblEvent::Ok);
                } else if line.starts_with("error:") || line.starts_with("ALARM:") {
                    if !job_failed {
                        laser_off(g);
                        last_laser_on = None;
                    }
                    if line.starts_with("error:") {
                        let _ = events_tx.send(GrblEvent::Error(line));
                    } else {
                        let _ = events_tx.send(GrblEvent::Alarm(line));
                    }
                    pending.clear();
                    in_flight.clear();
                    deferred.clear();
                    current_bytes = 0;
                    state = StreamerState::Idle;
                    job_failed = true;
                    stalled_resends = 0;
                    let _ = events_tx.send(GrblEvent::JobFinished { success: false });
                }
            }

            if state == StreamerState::Running {
                while let Some(line) = pending.front() {
                    let bytes = line.len() + 1;
                    if current_bytes + bytes > RX_BUFFER_SIZE && !in_flight.is_empty() {
                        break;
                    }
                    let line = pending.pop_front().unwrap();
                    let bytes = line.len() + 1;
                    if g.write_line_raw(&line).is_err() {
                        let _ = events_tx.send(GrblEvent::Error("write failed".into()));
                        break;
                    }
                    if line.starts_with("M3") || line.starts_with("M4") {
                        last_laser_on = Some(line.clone());
                    }
                    current_bytes += bytes;
                    in_flight.push_back(InFlightLine { text: line, bytes });
                    let _ = events_tx.send(GrblEvent::JobProgress {
                        sent: sent_total + in_flight.len(),
                        total,
                    });
                }

                if pending.is_empty() && in_flight.is_empty() && !job_failed {
                    state = StreamerState::Idle;
                    let _ = events_tx.send(GrblEvent::JobFinished { success: true });
                }
            }

            if state == StreamerState::Running
                && !in_flight.is_empty()
                && last_ok_at.elapsed() > OK_TIMEOUT
            {
                let mut controller_ready = false;

                if let Ok((status, lines)) = g.query_status() {
                    if let Some(st) = status {
                        controller_ready =
                            st.state == GrblState::Run || st.state == GrblState::Idle;
                        let _ = events_tx.send(GrblEvent::Status(st));
                    }
                    deferred.extend(lines);
                }

                if controller_ready && stalled_resends < MAX_RESENDS {
                    if let Some(front) = in_flight.pop_front() {
                        current_bytes = current_bytes.saturating_sub(front.bytes);
                        pending.push_front(front.text);
                        stalled_resends += 1;
                        last_ok_at = Instant::now();
                    }
                } else {
                    let _ = events_tx.send(GrblEvent::Error(format!(
                        "timeout waiting for ok (line {}/{})",
                        sent_total + in_flight.len(),
                        total
                    )));
                    laser_off(g);
                    let _ = g.soft_reset();
                    pending.clear();
                    in_flight.clear();
                    deferred.clear();
                    current_bytes = 0;
                    state = StreamerState::Idle;
                    job_failed = true;
                    last_laser_on = None;
                    stalled_resends = 0;
                    let _ = events_tx.send(GrblEvent::JobFinished { success: false });
                }
            }

            if state == StreamerState::Running && last_status_poll.elapsed() > STATUS_POLL_INTERVAL
            {
                if let Ok((status, lines)) = g.query_status() {
                    if let Some(st) = status {
                        let _ = events_tx.send(GrblEvent::Status(st));
                    }
                    deferred.extend(lines);
                }
                last_status_poll = Instant::now();
            }

            if state == StreamerState::Idle
                && in_flight.is_empty()
                && last_status_poll.elapsed() > STATUS_POLL_INTERVAL
            {
                if let Ok((status, lines)) = g.query_status() {
                    if let Some(st) = status {
                        let _ = events_tx.send(GrblEvent::Status(st));
                    }
                    deferred.extend(lines);
                }
                last_status_poll = Instant::now();
            }
        }

        thread::sleep(Duration::from_millis(2));
    }
}
