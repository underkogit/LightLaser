mod cache;
mod draw;
mod input;
pub(crate) mod state;

pub use state::CanvasState;

use crate::ui::LaserApp;

impl LaserApp {
    pub(crate) fn ui_canvas(&mut self, ui: &mut egui::Ui) {
        let (response, painter) =
            ui.allocate_painter(ui.available_size(), egui::Sense::click_and_drag());

        let rect = response.rect;
        self.canvas.rect = rect;

        if self.canvas.pending_center {
            self.center_view();
        }

        let transform = crate::ui::CanvasTransform::new(rect, self.canvas.zoom, self.canvas.offset);

        draw::render_background(&painter, &transform, self);
        draw::render_layers(ui, &painter, &transform, self);

        if let Some(status) = &self.grbl_status {
            if let Some((x, y, _z)) = status.mpos {
                let pos = transform.to_screen(x, y);
                painter.circle_filled(pos, 4.0, crate::ui::colors::LASER_POSITION);
                painter.circle_stroke(
                    pos,
                    8.0,
                    egui::Stroke::new(1.0, crate::ui::colors::LASER_POSITION),
                );
            }
        }

        input::handle_interaction(self, ui, &response, &transform);

        draw::render_overlays(&painter, &transform, self);

        egui::Area::new(egui::Id::new("canvas_controls"))
            .fixed_pos(egui::pos2(rect.max.x - 120.0, rect.max.y - 40.0))
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    if ui.button("−").clicked() {
                        self.zoom_out();
                    }
                    if ui.button("+").clicked() {
                        self.zoom_in();
                    }
                    if ui.button("⊡").clicked() {
                        self.center_view();
                    }
                });
            });

        let painter_clone = painter.clone();
        let mouse_x = self.status_bar.mouse_x();
        let mouse_y = self.status_bar.mouse_y();
        let color = if mouse_x.is_finite() && mouse_y.is_finite() {
            egui::Color32::LIGHT_GRAY
        } else {
            egui::Color32::DARK_GRAY
        };
        let grid = self.app_config.grid_step_mm;
        let snapped = if mouse_x.is_finite()
            && mouse_y.is_finite()
            && grid > 0.0
            && !ui.input(|i| i.modifiers.shift)
        {
            format!(
                " ({:.3}, {:.3})",
                (mouse_x / grid).round() * grid,
                (mouse_y / grid).round() * grid,
            )
        } else {
            String::new()
        };
        let text = format!("X: {:.3} mm, Y: {:.3} mm{}", mouse_x, mouse_y, snapped);

        painter_clone.text(
            egui::pos2(rect.min.x + 10.0, rect.max.y - 20.0),
            egui::Align2::LEFT_TOP,
            text,
            egui::FontId::monospace(14.0),
            color,
        );

        let mut has_selection = !self.ui_state.selection.layers.is_empty();
        if self.ui_state.selection.layer.is_some() {
            has_selection = true;
        }

        // Text editing overlay for text layers
        if self.canvas.editing_text.is_some() {
            let (edit_idx, new_content_owned, finish) = {
                let (idx, content) = self.canvas.editing_text.as_mut().unwrap();
                let layer = self.project.layers.get(*idx);
                let mut finish = false;
                if let Some(layer) = layer {
                    if let Some(b) = layer.bounds {
                        let pos = transform.to_screen(b[0], b[3]);
                        let w = transform.scale * (b[2] - b[0]) as f32;
                        let h = transform.scale * (b[3] - b[1]) as f32;

                        egui::Area::new(egui::Id::new("canvas_text_edit"))
                            .fixed_pos(pos - egui::vec2(0.0, h))
                            .show(ui.ctx(), |ui| {
                                ui.style_mut().spacing.item_spacing = egui::vec2(0.0, 0.0);
                                let resp = ui.add_sized(
                                    egui::vec2(w.max(80.0), h.max(30.0)),
                                    egui::TextEdit::multiline(content)
                                        .desired_rows(2)
                                        .font(egui::TextStyle::Body),
                                );
                                if resp.lost_focus() {
                                    finish = true;
                                }
                            });
                    }
                }
                (*idx, content.clone(), finish)
            };

            if finish {
                self.push_history();
                if let Some(l) = self.project.layers.get_mut(edit_idx) {
                    let font_size = l.text_font_size().unwrap_or(10.0);
                    l.set_text(new_content_owned, font_size);
                    if l.name == "Text" || l.name.starts_with("Text ") {
                        let base = if l.text_content().map_or(true, |c| c.is_empty()) { "Text".into() } else { l.text_content().unwrap().to_string() };
                        l.name = base;
                    }
                }
                self.canvas.editing_text = None;
            }
        }

        response.context_menu(|ui| {
            if ui.button("Preview").clicked() {
                self.open_preview();
                ui.close();
            }
            if ui.button("G-code").clicked() {
                self.open_gcode_viewer();
                ui.close();
            }
            ui.separator();
            if ui
                .add_enabled(has_selection, egui::Button::new("Copy"))
                .clicked()
            {
                self.copy_selection();
                ui.close();
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Delete"))
                .clicked()
            {
                self.delete_selection_public();
                ui.close();
            }
            ui.separator();
            if ui
                .add_enabled(has_selection, egui::Button::new("Mirror X"))
                .clicked()
            {
                self.mirror_selection_x();
                ui.close();
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Mirror Y"))
                .clicked()
            {
                self.mirror_selection_y();
                ui.close();
            }
            ui.separator();
            if ui
                .add_enabled(has_selection, egui::Button::new("Round X to 0.1"))
                .clicked()
            {
                self.align_selection(0.1);
                ui.close();
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Round X to 1.0"))
                .clicked()
            {
                self.align_selection(1.0);
                ui.close();
            }
        });
    }

    pub(crate) fn align_selection(&mut self, step: f64) {
        let sel = self.ui_state.selection.clone();
        let mut ids = sel.layers.clone();
        if let Some(id) = sel.layer {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        if ids.is_empty() {
            return;
        }
        self.push_history();
        for id in ids {
            if let Some(layer) = self.project.layers.get_mut(id) {
                if let Some(b) = layer.bounds.as_mut() {
                    b[0] = (b[0] / step).round() * step;
                    b[1] = (b[1] / step).round() * step;
                    b[2] = (b[2] / step).round() * step;
                    b[3] = (b[3] / step).round() * step;
                }
                for shape in &mut layer.shapes {
                    for node in &mut shape.nodes {
                        node.point.x = (node.point.x / step).round() * step;
                        node.point.y = (node.point.y / step).round() * step;
                    }
                }
            }
        }
    }

    pub(crate) fn mirror_selection_x(&mut self) {
        self.mirror_selection(true);
    }

    pub(crate) fn mirror_selection_y(&mut self) {
        self.mirror_selection(false);
    }

    fn mirror_selection(&mut self, mirror_x: bool) {
        let sel = self.ui_state.selection.clone();
        let mut indices = sel.layers.clone();
        if let Some(index) = sel.layer
            && !indices.contains(&index)
        {
            indices.push(index);
        }

        let ids: Vec<u64> = indices
            .iter()
            .filter_map(|index| self.project.layers.get(*index).map(|layer| layer.id))
            .collect();

        if ids.is_empty() || self.project.layers_bounds(&ids).is_none() {
            return;
        }

        self.push_history();
        self.project.mirror_layers(&ids, mirror_x);
        self.canvas.segment_cache.clear();
    }

    pub(crate) fn zoom_in(&mut self) {
        self.zoom_on_position(1.15, egui::Vec2::ZERO);
    }

    pub(crate) fn zoom_out(&mut self) {
        self.zoom_on_position(0.85, egui::Vec2::ZERO);
    }

    pub(crate) fn zoom_on_position(&mut self, factor: f32, position: egui::Vec2) {
        let old_zoom = self.canvas.zoom;
        let new_zoom = (old_zoom * factor).clamp(state::MIN_ZOOM, state::MAX_ZOOM);
        self.canvas.zoom = new_zoom;
        self.canvas.offset = position + (self.canvas.offset - position) * (new_zoom / old_zoom);
    }

    pub(crate) fn center_view(&mut self) {
        if self.canvas.rect.width() <= 0.0 || self.canvas.rect.height() <= 0.0 {
            self.canvas.pending_center = true;
            return;
        }

        let bb = self.get_scene_bounding_box();
        if bb.is_infinite() {
            self.canvas.zoom = 1.0;
            self.canvas.offset = egui::Vec2::ZERO;
        } else {
            let (min_x, min_y, max_x, max_y) = bb.to_tuples();
            let w = (max_x - min_x) as f32;
            let h = (max_y - min_y) as f32;

            if w > 0.0 && h > 0.0 {
                let sx = self.canvas.rect.width() * 0.9 / w;
                let sy = self.canvas.rect.height() * 0.9 / h;
                self.canvas.zoom = sx.min(sy).clamp(state::MIN_ZOOM, state::MAX_ZOOM);
            } else {
                self.canvas.zoom = 1.0;
            }

            let cx = ((min_x + max_x) / 2.0) as f32;
            let cy = ((min_y + max_y) / 2.0) as f32;
            self.canvas.offset.x = -cx * self.canvas.zoom;
            self.canvas.offset.y = cy * self.canvas.zoom;
        }

        self.canvas.pending_center = false;
    }

    pub(crate) fn get_scene_bounding_box(&self) -> crate::core::bounding_box::BoundingBox {
        let mut bb = crate::core::bounding_box::BoundingBox::new();

        for layer in &self.project.layers {
            if let Some((min_x, min_y, max_x, max_y)) = layer.bounds() {
                bb.update_from_rect(min_x, min_y, max_x, max_y);
            }
        }

        if self.app_config.show_work_area {
            let (w, h) = self.project.machine.work_area_mm;
            bb.update_from_rect(0.0, 0.0, w, h);
        }

        bb
    }
}
