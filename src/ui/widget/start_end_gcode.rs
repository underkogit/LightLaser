use rust_i18n::t;

use crate::ui::LaserApp;

impl LaserApp {
    pub(crate) fn ui_start_end_gcode(&mut self, ctx: &egui::Context) {
        if !self.start_end_gcode_open {
            return;
        }

        let mut open = self.start_end_gcode_open;
        let mut changed = false;
        let mut close = false;

        egui::Window::new(t!("ui.label.start_end_gcode.title").to_string())
            .id(egui::Id::new("start_end_gcode"))
            .open(&mut open)
            .resizable(true)
            .default_size([520.0, 420.0])
            .min_size([360.0, 260.0])
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label(t!("ui.label.start_end_gcode.description").to_string());
                ui.add_space(6.0);

                ui.label(t!("ui.label.start_end_gcode.start").to_string());
                changed |= ui
                    .add(
                        egui::TextEdit::multiline(&mut self.project.machine.start_gcode)
                            .code_editor()
                            .desired_rows(6)
                            .desired_width(f32::INFINITY),
                    )
                    .changed();

                ui.add_space(8.0);

                ui.label(t!("ui.label.start_end_gcode.end").to_string());
                changed |= ui
                    .add(
                        egui::TextEdit::multiline(&mut self.project.machine.end_gcode)
                            .code_editor()
                            .desired_rows(6)
                            .desired_width(f32::INFINITY),
                    )
                    .changed();

                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new(t!("ui.button.close").to_string()))
                        .clicked()
                    {
                        close = true;
                    }
                });
            });

        if close {
            open = false;
        }
        if changed {
            self.canvas.gcode_window.pending = true;
            self.canvas.preview_window.pending = true;
        }
        self.start_end_gcode_open = open;
    }
}
