use rust_i18n::t;

use crate::core::fonts::{GENERIC_FAMILIES, system_families};
use crate::core::layer::{EngraveMode, Layer, LayerParams, LayerSource};
use crate::ui::LaserApp;

impl LaserApp {
    pub(crate) fn delete_selection_public(&mut self) {
        let sel = self.ui_state.selection.clone();
        if let (Some(li), Some(si)) = (sel.layer, sel.shape) {
            self.push_history();
            if let Some(layer) = self.project.layers.get_mut(li) {
                if si < layer.shapes.len() {
                    layer.shapes.remove(si);
                    layer.recompute_bounds();
                }
            }
            self.ui_state.selection.shape = None;
            self.ui_state.selection.node = None;
            self.ui_state.selection.handle = None;
        } else if let Some(li) = sel.layer {
            self.push_history();
            self.project.remove_layer(li);
            self.ui_state.selection.clear();
        }
    }

    pub(crate) fn ui_layer_params(&mut self, ui: &mut egui::Ui, idx: usize) {
        let (name, source_label, params) = {
            let l = &self.project.layers[idx];
            (l.name.clone(), l.source.kind_label(), l.params.clone())
        };

        let mut new_name = name;
        let mut new_params: LayerParams = params;

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.heading(format!("{} #{}", t!("ui.label.layer"), idx + 1));
            ui.label(format!("{}: {}", t!("ui.label.source"), source_label));
        });
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            ui.label(t!("ui.label.layer_name").to_string());
            ui.text_edit_singleline(&mut new_name)
                .on_hover_text(t!("ui.tip.layer_name").to_string());
        });

        // Position of the whole layer on the workbed. Editing it translates the layer the
        // same way dragging does, so X and Y both move it as a whole.
        let (mut pos_x, mut pos_y) = layer_position(&self.project.layers[idx]);
        let mut x_resp = None;
        let mut y_resp = None;
        ui.horizontal(|ui| {
            ui.label(t!("ui.label.position").to_string());
            x_resp = Some(
                ui.add(
                    egui::DragValue::new(&mut pos_x)
                        .speed(0.1)
                        .prefix("X: ")
                        .suffix(" mm"),
                )
                .on_hover_text(t!("ui.tip.position").to_string()),
            );
            y_resp = Some(
                ui.add(
                    egui::DragValue::new(&mut pos_y)
                        .speed(0.1)
                        .prefix("Y: ")
                        .suffix(" mm"),
                )
                .on_hover_text(t!("ui.tip.position").to_string()),
            );
        });

        if x_resp.as_ref().is_some_and(|r| r.changed())
            || y_resp.as_ref().is_some_and(|r| r.changed())
        {
            let (old_x, old_y) = layer_position(&self.project.layers[idx]);
            let (dx, dy) = (pos_x - old_x, pos_y - old_y);
            if dx != 0.0 || dy != 0.0 {
                if self.right_panel_state.position_edit_layer != Some(idx) {
                    self.push_history();
                    self.right_panel_state.position_edit_layer = Some(idx);
                }
                self.project.layers[idx].translate(dx, dy);
            }
        }

        // Dragging a value or typing in it stays one gesture, so it stays one undo step.
        let position_editing = |r: &Option<egui::Response>| {
            r.as_ref()
                .is_some_and(|r| r.dragged() || r.has_focus() || r.is_pointer_button_down_on())
        };
        if !position_editing(&x_resp) && !position_editing(&y_resp) {
            self.right_panel_state.position_edit_layer = None;
        }

        // Text content editing for text layers
        if matches!(self.project.layers[idx].source, LayerSource::Text { .. }) {
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Text").strong());
            ui.add_space(4.0);

            let mut text_content = self.project.layers[idx]
                .text_content()
                .unwrap_or("")
                .to_string();
            let mut font_size = self.project.layers[idx]
                .text_font_size()
                .unwrap_or(crate::core::tools::DEFAULT_FONT_SIZE_MM);
            let mut font_family = self.project.layers[idx]
                .text_font_family()
                .unwrap_or(crate::core::fonts::DEFAULT_FONT_FAMILY)
                .to_string();
            let mut apply = false;

            let text_resp = ui.add_sized(
                egui::vec2(ui.available_width(), 80.0),
                egui::TextEdit::multiline(&mut text_content)
                    .desired_rows(4)
                    .hint_text("Enter text here..."),
            );
            apply |= text_resp.changed();

            ui.horizontal(|ui| {
                ui.label("Font:");
                egui::ComboBox::from_id_salt("text_font_family")
                    .width(180.0)
                    .height(320.0)
                    .selected_text(font_family.clone())
                    .show_ui(ui, |ui| {
                        for generic in GENERIC_FAMILIES {
                            apply |= ui
                                .selectable_value(&mut font_family, generic.to_string(), generic)
                                .clicked();
                        }

                        ui.separator();

                        for family in system_families() {
                            apply |= ui
                                .selectable_value(&mut font_family, family.clone(), family)
                                .clicked();
                        }
                    })
                    .response
                    .on_hover_text(&font_family);
            });

            ui.horizontal(|ui| {
                ui.label("Font size (mm):");
                apply |= ui
                    .add(
                        egui::DragValue::new(&mut font_size)
                            .speed(0.1)
                            .range(1.0..=100.0)
                            .suffix(" mm"),
                    )
                    .changed();
            });

            if ui.button("Apply").clicked() {
                apply = true;
            }

            if text_resp.gained_focus() || text_resp.has_focus() {
                self.right_panel_state.text_edit_layer = Some(idx);
            }

            if apply {
                self.project.layers[idx].set_text(text_content, font_size, font_family);
            }
        }

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(4.0);
        ui.label(egui::RichText::new(t!("ui.label.params").to_string()).strong());
        ui.add_space(4.0);

        ui.add(
            egui::Slider::new(&mut new_params.power_percent, 0.0..=100.0)
                .text(format!("{} (%)", t!("ui.label.power")))
                .suffix("%"),
        )
        .on_hover_text(t!("ui.tip.power").to_string());

        ui.horizontal(|ui| {
            ui.label(t!("ui.label.feed_rate").to_string());
            ui.add(
                egui::DragValue::new(&mut new_params.feed_rate)
                    .speed(10.0)
                    .range(1.0..=20000.0)
                    .suffix(" mm/min"),
            )
            .on_hover_text(t!("ui.tip.feed_rate").to_string());
        });

        ui.horizontal(|ui| {
            ui.label(t!("ui.label.passes").to_string());
            ui.add(
                egui::DragValue::new(&mut new_params.passes)
                    .speed(0.1)
                    .range(1..=100),
            )
            .on_hover_text(t!("ui.tip.passes").to_string());
        });

        ui.checkbox(&mut new_params.dynamic_power, t!("ui.label.dynamic_power"))
            .on_hover_text(t!("ui.tip.dynamic_power").to_string());

        let is_svg = matches!(self.project.layers[idx].source, LayerSource::Svg { .. });
        if is_svg {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Mode:");
                ui.selectable_value(&mut new_params.engrave_mode, EngraveMode::Raster, "Raster")
                    .on_hover_text(t!("ui.tip.engrave_raster").to_string());
                ui.selectable_value(&mut new_params.engrave_mode, EngraveMode::Lines, "Lines")
                    .on_hover_text(t!("ui.tip.engrave_lines").to_string());
            });
        }

        let is_raster = matches!(
            self.project.layers[idx].source,
            LayerSource::Image { .. } | LayerSource::Svg { .. } | LayerSource::Text { .. }
        );
        if is_raster && (is_svg && new_params.engrave_mode == EngraveMode::Raster || !is_svg) {
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(4.0);
            ui.label(egui::RichText::new(t!("ui.label.image_params").to_string()).strong());
            ui.add_space(4.0);

            ui.add(egui::Slider::new(&mut new_params.pixels_per_mm, 1.0..=50.0).text("px/mm"))
                .on_hover_text(t!("ui.tip.pixels_per_mm").to_string());

            ui.add(
                egui::Slider::new(&mut new_params.threshold, 0..=255)
                    .text(t!("ui.label.threshold").to_string()),
            )
            .on_hover_text(t!("ui.tip.threshold").to_string());

            ui.checkbox(&mut new_params.dither, t!("ui.label.dither"))
                .on_hover_text(t!("ui.tip.dither").to_string());
            ui.checkbox(&mut new_params.invert, t!("ui.label.invert"))
                .on_hover_text(t!("ui.tip.invert").to_string());
        }

        let layer = &mut self.project.layers[idx];
        if layer.name != new_name {
            layer.name = new_name;
        }
        if layer.params.power_percent != new_params.power_percent
            || layer.params.feed_rate != new_params.feed_rate
            || layer.params.passes != new_params.passes
            || layer.params.dynamic_power != new_params.dynamic_power
            || layer.params.pixels_per_mm != new_params.pixels_per_mm
            || layer.params.threshold != new_params.threshold
            || layer.params.dither != new_params.dither
            || layer.params.invert != new_params.invert
            || layer.params.engrave_mode != new_params.engrave_mode
        {
            layer.params = new_params;
        }

        if let Some(si) = self.ui_state.selection.shape {
            if si < self.project.layers[idx].shapes.len() {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Shape").strong());
                ui.add_space(4.0);

                let mut width = self.project.layers[idx].shapes[si].stroke.width_mm;
                if ui
                    .add(egui::Slider::new(&mut width, 0.05..=5.0).text("Line width (mm)"))
                    .on_hover_text(t!("ui.tip.line_width").to_string())
                    .changed()
                {
                    self.project.layers[idx].shapes[si].stroke.width_mm = width;
                }

                let mut closed = self.project.layers[idx].shapes[si].closed;
                if ui
                    .checkbox(&mut closed, "Closed path")
                    .on_hover_text(t!("ui.tip.closed_path").to_string())
                    .changed()
                {
                    self.project.layers[idx].shapes[si].closed = closed;
                }
            }
        }
    }
}

/// Where the object sits on the workbed: the lower-left corner of its bounds, which is what
/// the canvas draws, measures and hit-tests.
fn layer_position(layer: &Layer) -> (f64, f64) {
    layer.bounds().map(|b| (b.0, b.1)).unwrap_or((0.0, 0.0))
}

#[cfg(test)]
mod tests {
    use egui::{Pos2, RawInput, Rect, vec2};

    use crate::core::fonts::DEFAULT_FONT_FAMILY;
    use crate::core::layer::{Layer, LayerSource};
    use crate::ui::LaserApp;

    fn app_with_text(font_family: &str) -> LaserApp {
        let mut app = LaserApp::for_test();
        app.project.add_layer(Layer::new(
            "Text".to_string(),
            LayerSource::Text {
                content: "Laser".to_string(),
                font_size_mm: 10.0,
                font_family: font_family.to_string(),
            },
        ));
        app
    }

    fn render(app: &mut LaserApp, ctx: &egui::Context, frames: usize) {
        for _ in 0..frames {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480.0, 900.0))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| app.ui_layer_params(ui, 0));
            output.textures_delta.clear();
        }
    }

    #[test]
    fn the_font_selector_keeps_the_font_the_layer_was_saved_with() {
        let mut app = app_with_text("Consolas");
        let ctx = egui::Context::default();

        render(&mut app, &ctx, 3);

        assert_eq!(app.project.layers[0].text_content(), Some("Laser"));
        assert_eq!(app.project.layers[0].text_font_family(), Some("Consolas"));
    }

    #[test]
    fn the_font_selector_shows_the_default_family_for_a_layer_without_one() {
        let mut app = app_with_text(DEFAULT_FONT_FAMILY);
        let ctx = egui::Context::default();

        render(&mut app, &ctx, 2);

        assert_eq!(
            app.project.layers[0].text_font_family(),
            Some(DEFAULT_FONT_FAMILY)
        );
    }
}
