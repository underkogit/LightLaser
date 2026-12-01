use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use rust_i18n::t;

use crate::comm::{GrblEvent, GrblStatus, Streamer, StreamerState};
use crate::core::layer::Project;
use crate::logger::LogEntry;
use crate::ui::{
    app_config::AppConfig, history::History, panels::canvas::CanvasState,
    panels::right_panel::RightPanelState, selection::Selection, tools_state::ToolsState,
    widget::settings_window::SettingsTab, widget::status_bar::StatusBar,
};

pub mod app_config;
mod canvas_transform;
mod colors;
mod fonts;
mod history;
mod line_raster;
mod panels;
mod project_io;
mod selection;
mod tools_state;
mod widget;

pub(crate) use canvas_transform::CanvasTransform;
pub(crate) use fonts::apply_fonts;

#[derive(Debug, Default)]
pub struct UiState {
    pub selection: Selection,
}

pub struct LaserApp {
    pub(crate) project: Project,
    pub(crate) current_project_path: Option<PathBuf>,

    pub(crate) canvas: CanvasState,
    pub(crate) ui_state: UiState,
    pub(crate) status_bar: StatusBar,
    pub(crate) tools: ToolsState,
    pub(crate) history: History,
    pub(crate) right_panel_state: RightPanelState,

    pub(crate) streamer: Streamer,
    pub(crate) grbl_status: Option<GrblStatus>,
    pub(crate) grbl_laser_mode: Option<bool>,
    pub(crate) streamer_state: StreamerState,
    pub(crate) events_rx: Receiver<GrblEvent>,
    pub(crate) events_tx: Sender<GrblEvent>,
    pub(crate) job_progress: (usize, usize),

    pub(crate) log_buffer: Arc<Mutex<VecDeque<LogEntry>>>,
    pub(crate) app_config: AppConfig,
    pub(crate) config_folder: PathBuf,

    pub(crate) connection_dialog_open: bool,
    pub(crate) export_dialog_open: bool,
    pub(crate) start_end_gcode_open: bool,
    pub(crate) settings_open: bool,
    pub(crate) settings_tab: SettingsTab,
    pub(crate) console_open: bool,
    pub(crate) window_centered: bool,

    pub(crate) clipboard: Option<Vec<crate::core::layer::Layer>>,
}

impl LaserApp {
    pub fn new(
        _cc: &eframe::CreationContext<'_>,
        log_buffer: Arc<Mutex<VecDeque<LogEntry>>>,
        app_config: AppConfig,
        config_folder: PathBuf,
        streamer: Streamer,
        events_rx: Receiver<GrblEvent>,
        events_tx: Sender<GrblEvent>,
    ) -> Self {
        Self {
            project: Project::new(),
            current_project_path: None,
            canvas: CanvasState::default(),
            ui_state: UiState::default(),
            status_bar: StatusBar::default(),
            tools: ToolsState::default(),
            history: History::default(),
            right_panel_state: RightPanelState::default(),
            streamer,
            grbl_status: None,
            grbl_laser_mode: None,
            streamer_state: StreamerState::Idle,
            events_rx,
            events_tx,
            job_progress: (0, 0),
            log_buffer,
            app_config,
            config_folder,
            connection_dialog_open: false,
            export_dialog_open: false,
            start_end_gcode_open: false,
            settings_open: false,
            settings_tab: SettingsTab::default(),
            console_open: false,
            window_centered: false,
            clipboard: None,
        }
    }

    pub(crate) fn push_history(&mut self) {
        self.history.push(&self.project);
    }

    /// An app with nothing loaded, for tests that exercise canvas state without a window.
    #[cfg(test)]
    pub(crate) fn for_test() -> Self {
        let (events_tx, events_rx) = std::sync::mpsc::channel();

        Self {
            project: Project::new(),
            current_project_path: None,
            canvas: CanvasState::default(),
            ui_state: UiState::default(),
            status_bar: StatusBar::default(),
            tools: ToolsState::default(),
            history: History::default(),
            right_panel_state: RightPanelState::default(),
            streamer: Streamer::spawn(events_tx.clone()),
            grbl_status: None,
            grbl_laser_mode: None,
            streamer_state: StreamerState::Idle,
            events_rx,
            events_tx,
            job_progress: (0, 0),
            log_buffer: Arc::new(Mutex::new(VecDeque::new())),
            app_config: AppConfig::default(),
            config_folder: std::env::temp_dir(),
            connection_dialog_open: false,
            export_dialog_open: false,
            start_end_gcode_open: false,
            settings_open: false,
            settings_tab: SettingsTab::default(),
            console_open: false,
            window_centered: false,
            clipboard: None,
        }
    }

    pub(crate) fn undo(&mut self) {
        if let Some(prev) = self.history.undo(&self.project) {
            self.project = prev;
            self.ui_state.selection.clear();
            log::info!("Undo");
        } else {
            log::info!("Nothing to undo");
        }
    }

    pub(crate) fn redo(&mut self) {
        if let Some(next) = self.history.redo(&self.project) {
            self.project = next;
            self.ui_state.selection.clear();
            log::info!("Redo");
        } else {
            log::info!("Nothing to redo");
        }
    }

    pub(crate) fn drain_grbl_events(&mut self) {
        while let Ok(ev) = self.events_rx.try_recv() {
            match ev {
                GrblEvent::Connected => {
                    log::info!("{}", t!("comm.info.connected"));
                }
                GrblEvent::Disconnected => {
                    log::info!("{}", t!("comm.info.disconnected"));
                    self.grbl_status = None;
                    self.grbl_laser_mode = None;
                }
                GrblEvent::Settings(settings) => {
                    if let Some((w, h)) = settings.work_area {
                        self.project.machine.work_area_mm = (w, h);
                        self.center_view();
                    }
                    if let Some(spindle) = settings.spindle_max {
                        self.project.machine.spindle_max = spindle;
                    }
                    self.grbl_laser_mode = settings.laser_mode;
                }
                GrblEvent::Status(st) => {
                    self.grbl_status = Some(st);
                }
                GrblEvent::Ok => {}
                GrblEvent::Error(e) => {
                    log::error!("GRBL: {}", e);
                }
                GrblEvent::Alarm(a) => {
                    log::error!("GRBL ALARM: {}", a);
                }
                GrblEvent::JobStarted { total_lines } => {
                    log::info!("Job started: {} lines", total_lines);
                    self.streamer_state = StreamerState::Running;
                    self.job_progress = (0, total_lines);
                }
                GrblEvent::JobProgress { sent, total } => {
                    self.job_progress = (sent, total);
                }
                GrblEvent::JobFinished { success } => {
                    log::info!("Job finished: success={}", success);
                    self.streamer_state = StreamerState::Idle;
                    if !success {
                        self.job_progress = (0, 0);
                    }
                }
            }
        }
    }
}

impl eframe::App for LaserApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.drain_grbl_events();

        // Applied every frame; egui only reacts when the value actually changes.
        ui.ctx()
            .set_zoom_factor(self.app_config.ui_scale.clamp(0.5, 2.0));

        // Centre the window once the platform has reported the monitor size. Until then
        // `center_on_screen` returns `None`, so this simply retries on the next frame.
        if !self.window_centered {
            if let Some(command) = egui::ViewportCommand::center_on_screen(ui.ctx()) {
                ui.ctx().send_viewport_cmd(command);
                self.window_centered = true;
            }
        }

        let screen_rect = ui.ctx().viewport_rect();
        self.app_config.window_width = screen_rect.width();
        self.app_config.window_height = screen_rect.height();

        let mut copy = false;
        let mut paste = false;
        let mut duplicate = false;
        let mut save = false;
        let mut save_as = false;
        let mut undo = false;
        let mut redo = false;
        let mut dropped_paths: Vec<PathBuf> = Vec::new();

        ui.ctx().input(|i| {
            for event in &i.events {
                if let egui::Event::Copy = event {
                    copy = true;
                }
                if let egui::Event::Paste(_) = event {
                    paste = true;
                }
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                {
                    if modifiers.command {
                        match key {
                            egui::Key::D => duplicate = true,
                            egui::Key::S => {
                                if modifiers.shift {
                                    save_as = true;
                                } else {
                                    save = true;
                                }
                            }
                            egui::Key::Z => {
                                if modifiers.shift {
                                    redo = true;
                                } else {
                                    undo = true;
                                }
                            }
                            egui::Key::Y => redo = true,
                            _ => {}
                        }
                    }
                }
            }
            for f in &i.raw.dropped_files {
                dropped_paths.push(f.path().to_path_buf());
            }
        });

        if copy {
            log::info!("Global trigger: Copy");
            self.copy_selection();
        }
        if paste {
            log::info!("Global trigger: Paste");
            self.paste_selection();
        }
        if duplicate {
            log::info!("Global trigger: Duplicate");
            self.duplicate_selection();
        }
        if save {
            log::info!("Global trigger: Save");
            self.save_project_interactive();
        }
        if save_as {
            log::info!("Global trigger: Save As");
            self.save_project_as_interactive();
        }
        if undo {
            log::info!("Global trigger: Undo");
            self.undo();
        }
        if redo {
            log::info!("Global trigger: Redo");
            self.redo();
        }

        for path in dropped_paths {
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            match ext.as_str() {
                "png" | "jpg" | "jpeg" | "bmp" => {
                    log::info!("Dropped image: {}", path.display());
                    self.add_image_from_path(&path);
                    self.center_view();
                }
                "svg" => {
                    log::info!("Dropped svg: {}", path.display());
                    self.add_svg_from_path(&path);
                    self.center_view();
                }
                "nc" | "gcode" | "txt" => {
                    log::info!("Dropped gcode: {}", path.display());
                    self.add_gcode_from_path(&path);
                    self.center_view();
                }
                "gbr" | "ger" | "gerber" | "gtl" | "gbl" | "gts" | "gbs" | "gto" | "gbo"
                | "gko" | "gm1" => {
                    log::info!("Dropped gerber: {}", path.display());
                    self.add_gerber_from_path(&path);
                    self.center_view();
                }
                "toml" => {
                    log::info!("Dropped project: {}", path.display());
                    let _ = self.load_project_from(&path);
                    self.current_project_path = Some(path);
                    self.center_view();
                }
                _ => {
                    log::warn!("Dropped unsupported file: {}", path.display());
                }
            }
        }

        self.ui_top_bar(ui);
        self.ui_bottom_bar(ui);

        egui::Panel::left("left_tools")
            .resizable(false)
            .default_size(52.0)
            .min_size(52.0)
            .max_size(52.0)
            .show(ui, |ui| {
                self.ui_tool_panel(ui);
            });

        egui::Panel::right("right_panel")
            .resizable(true)
            .default_size(500.0)
            .min_size(300.0)
            .max_size(600.0)
            .show(ui, |ui| {
                self.ui_right_panel(ui);
            });

        egui::CentralPanel::default().show(ui, |ui| {
            self.ui_canvas(ui);
        });

        self.ui_connection_dialog(ui.ctx());
        self.ui_export_dialog(ui.ctx());
        self.ui_start_end_gcode(ui.ctx());
        self.ui_preview_window(ui.ctx());
        self.ui_gcode_window(ui.ctx());
        self.ui_settings_window(ui.ctx());
        self.ui_console_window(ui.ctx());
    }

    fn on_exit(&mut self) {
        self.app_config.save();
    }
}

impl LaserApp {
    fn copy_selection(&mut self) {
        let sel = self.ui_state.selection.clone();
        let Some(li) = sel.layer else {
            log::warn!("COPY FAILED: No layer selected");
            return;
        };
        let Some(layer) = self.project.layers.get(li) else {
            log::warn!("COPY FAILED: Layer {} not found", li);
            return;
        };

        if let Some(si) = sel.shape {
            if let Some(shape) = layer.shapes.get(si) {
                let mut layer_clone = layer.clone();
                layer_clone.shapes = vec![shape.clone()];
                layer_clone.recompute_bounds();
                self.clipboard = Some(vec![layer_clone]);
                log::info!("COPY SUCCESS: Shape {} from layer {} copied", si, li);
            } else {
                log::warn!("COPY FAILED: Shape {} not found in layer {}", si, li);
            }
        } else {
            let mut layers = Vec::new();
            let ids = if sel.layers.is_empty() {
                vec![li]
            } else {
                sel.layers
            };
            for id in ids {
                if let Some(l) = self.project.layers.get(id) {
                    layers.push(l.clone());
                }
            }
            self.clipboard = Some(layers);
            log::info!(
                "COPY SUCCESS: {} layers copied",
                self.clipboard.as_ref().unwrap().len()
            );
        }
    }

    fn paste_selection(&mut self) {
        let clipboard = self.clipboard.clone();

        if let Some(layers_src) = clipboard {
            self.push_history();
            let offset = self.duplicate_offset();
            let mut new_ids = Vec::new();
            for mut layer_src in layers_src {
                for shape in &mut layer_src.shapes {
                    for n in &mut shape.nodes {
                        n.translate(offset, offset);
                    }
                }
                layer_src.recompute_bounds();
                layer_src.name = format!("{} copy", layer_src.name);
                new_ids.push(self.project.add_layer(layer_src));
            }
            self.ui_state.selection.layers = new_ids.clone();
            self.ui_state.selection.layer = new_ids.last().copied();
            self.ui_state.selection.shape = None;
            self.ui_state.selection.node = None;
            self.ui_state.selection.handle = None;
            log::info!("PASTE SUCCESS: {} layers pasted", new_ids.len());
        } else {
            log::warn!("PASTE FAILED: Memory clipboard is empty");
        }
    }

    fn duplicate_selection(&mut self) {
        let sel = self.ui_state.selection.clone();
        let Some(li) = sel.layer else {
            log::warn!("DUPLICATE FAILED: No layer selected");
            return;
        };
        let Some(layer_src) = self.project.layers.get(li) else {
            log::warn!("DUPLICATE FAILED: Layer {} not found", li);
            return;
        };

        if let Some(si) = sel.shape {
            let Some(shape_src) = layer_src.shapes.get(si).cloned() else {
                log::warn!("DUPLICATE FAILED: Shape {} not found", si);
                return;
            };
            self.push_history();
            let offset = self.duplicate_offset();
            let mut new_shape = shape_src;
            for n in &mut new_shape.nodes {
                n.translate(offset, offset);
            }
            if let Some(layer_dst) = self.project.layers.get_mut(li) {
                layer_dst.shapes.push(new_shape);
                layer_dst.recompute_bounds();
                let new_si = layer_dst.shapes.len() - 1;
                self.ui_state.selection.shape = Some(new_si);
                self.ui_state.selection.node = None;
                self.ui_state.selection.handle = None;
                log::info!("DUPLICATE SUCCESS: Shape {} duplicated", si);
            }
            return;
        }

        let ids = if sel.layers.is_empty() {
            vec![li]
        } else {
            sel.layers
        };
        self.push_history();
        let offset = self.duplicate_offset();
        let sources: Vec<crate::core::layer::Layer> = ids
            .iter()
            .filter_map(|&index| self.project.layers.get(index))
            .cloned()
            .collect();
        let mut new_ids = Vec::new();
        for src in sources {
            let mut new_layer = src;
            new_layer.name = format!("{} copy", new_layer.name);
            for shape in &mut new_layer.shapes {
                for n in &mut shape.nodes {
                    n.translate(offset, offset);
                }
            }
            new_layer.recompute_bounds();
            new_ids.push(self.project.add_layer(new_layer));
        }
        self.ui_state.selection.layers = new_ids.clone();
        self.ui_state.selection.layer = new_ids.last().copied();
        log::info!("DUPLICATE SUCCESS: {} layers duplicated", new_ids.len());
    }

    fn duplicate_offset(&self) -> f64 {
        let step = if self.tools.snap_enabled && self.tools.snap_mm > 0.0 {
            self.tools.snap_mm
        } else {
            1.0
        };
        step.max(0.5)
    }
}
