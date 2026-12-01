mod cache;
mod draw;
mod input;
pub(crate) mod state;

pub use state::CanvasState;

use rust_i18n::t;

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

        // Text input field, opened by the text tool and by double-clicking a text layer.
        let mut text_entered: Option<(usize, String)> = None;
        let mut text_dropped: Option<usize> = None;
        let mut text_aborted = false;

        if let Some(edit) = self.canvas.editing_text.as_mut() {
            let idx = edit.layer;
            let bounds = self.project.layers.get(idx).and_then(|l| l.bounds());
            let anchor = edit.anchor.or(bounds.map(|b| (b.0, b.3)));

            if let Some((ax, ay)) = anchor {
                let corner = transform.to_screen(ax, ay);
                let height = 26.0;
                let width = bounds
                    .map(|b| transform.scale * (b.2 - b.0) as f32)
                    .unwrap_or(0.0)
                    .max(160.0);

                egui::Area::new(egui::Id::new("canvas_text_edit"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(corner - egui::vec2(0.0, height + 4.0))
                    .show(ui.ctx(), |ui| {
                        ui.style_mut().spacing.item_spacing = egui::vec2(0.0, 0.0);

                        let resp = ui.add_sized(
                            egui::vec2(width, height),
                            egui::TextEdit::singleline(&mut edit.content)
                                .hint_text(t!("ui.hint.text_input").to_string())
                                .font(egui::TextStyle::Body),
                        );

                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                        let clicked_away = edit.armed
                            && ui.input(|i| i.pointer.primary_pressed())
                            && ui.input(|i| {
                                i.pointer
                                    .interact_pos()
                                    .is_some_and(|pos| !resp.rect.contains(pos))
                            });

                        edit.armed = true;

                        if escape {
                            text_dropped = Some(idx);
                        } else if enter || clicked_away {
                            text_entered = Some((idx, edit.content.clone()));
                        } else if !resp.has_focus() {
                            resp.request_focus();
                        }
                    });
            } else {
                // The layer is gone or has no box to sit on; leaving text mode is better than
                // keeping the canvas locked in it.
                text_aborted = true;
            }
        }

        if let Some((idx, content)) = text_entered {
            self.canvas.editing_text = None;
            self.commit_text(idx, content);
        } else if let Some(idx) = text_dropped {
            self.canvas.editing_text = None;
            self.commit_text(idx, String::new());
        } else if text_aborted {
            self.canvas.editing_text = None;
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

    /// Stores what was typed for a text layer. A text that came out empty would engrave
    /// nothing, so its layer is dropped instead of being kept around.
    pub(crate) fn commit_text(&mut self, index: usize, content: String) {
        let Some((replaces_older_text, font_size, font_family)) =
            self.project.layers.get(index).map(|layer| {
                (
                    layer.text_content().is_some_and(|text| !text.is_empty()),
                    layer
                        .text_font_size()
                        .unwrap_or(crate::core::tools::DEFAULT_FONT_SIZE_MM),
                    layer
                        .text_font_family()
                        .unwrap_or(crate::core::fonts::DEFAULT_FONT_FAMILY)
                        .to_string(),
                )
            })
        else {
            return;
        };

        // A text that was just placed is covered by the undo step of its placement, so only
        // replacing a text that was already there needs an undo step of its own.
        if replaces_older_text {
            self.push_history();
        }

        if content.trim().is_empty() {
            self.project.remove_layer(index);
            self.ui_state.selection.clear();
            return;
        }

        let name = text_layer_name(&content);

        if let Some(layer) = self.project.layers.get_mut(index) {
            layer.set_text(content, font_size, font_family);
            layer.name = name;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tools::ToolKind;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};

    struct Harness {
        ctx: egui::Context,
        app: LaserApp,
    }

    impl Harness {
        fn new() -> Self {
            let mut app = LaserApp::for_test();
            app.tools.set(ToolKind::Text);

            let mut harness = Self {
                ctx: egui::Context::default(),
                app,
            };
            harness.frame(Vec::new());
            harness
        }

        fn frame(&mut self, events: Vec<Event>) {
            let input = RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 700.0))),
                ..Default::default()
            };
            let app = &mut self.app;

            let mut output = self.ctx.run_ui(input, |ui| app.ui_canvas(ui));
            output.textures_delta.clear();
        }

        fn click_pos(&self) -> Pos2 {
            self.app.canvas.rect.center()
        }

        fn press_at(&mut self, pos: Pos2) {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }

        fn release_at(&mut self, pos: Pos2) {
            self.frame(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }]);
        }

        fn press(&mut self) {
            let pos = self.click_pos();
            self.press_at(pos);
        }

        fn release(&mut self) {
            let pos = self.click_pos();
            self.release_at(pos);
        }

        fn click(&mut self) {
            self.press();
            self.release();
        }

        fn type_text(&mut self, text: &str) {
            self.frame(vec![Event::Text(text.to_string())]);
        }

        fn press_key(&mut self, key: egui::Key) {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
        }

        fn editing(&self) -> Option<&str> {
            self.app.canvas.editing_text.as_ref().map(|e| e.content.as_str())
        }

        fn layer_text(&self, index: usize) -> Option<&str> {
            self.app.project.layers[index].text_content()
        }
    }

    #[test]
    fn the_text_field_outlives_the_click_that_opened_it() {
        let mut harness = Harness::new();

        harness.press();
        assert!(
            harness.app.canvas.editing_text.is_some(),
            "the press has to open the field"
        );

        harness.frame(Vec::new());
        harness.release();
        harness.frame(Vec::new());

        assert!(
            harness.app.canvas.editing_text.is_some(),
            "the field has to stay open after the button is released (layers={})",
            harness.app.project.layers.len()
        );
        assert_eq!(harness.app.project.layers.len(), 1);
    }

    #[test]
    fn the_field_keeps_typing_after_the_button_is_released() {
        let mut harness = Harness::new();

        harness.click();
        harness.type_text("Laser");

        assert_eq!(harness.editing(), Some("Laser"));
        assert_eq!(harness.app.project.layers.len(), 1);
    }

    #[test]
    fn enter_writes_what_was_typed_into_the_layer() {
        let mut harness = Harness::new();

        harness.click();
        harness.type_text("Laser");
        harness.press_key(egui::Key::Enter);

        assert!(harness.app.canvas.editing_text.is_none());
        assert_eq!(harness.layer_text(0), Some("Laser"));
        assert_eq!(harness.app.project.layers[0].name, "Laser");
    }

    #[test]
    fn escape_drops_a_fresh_text_without_leaving_its_layer() {
        let mut harness = Harness::new();

        harness.click();
        harness.type_text("Laser");
        harness.press_key(egui::Key::Escape);

        assert!(harness.app.canvas.editing_text.is_none());
        assert!(harness.app.project.layers.is_empty());
    }

    #[test]
    fn pressing_outside_the_field_commits_what_was_typed() {
        let mut harness = Harness::new();

        harness.click();
        harness.type_text("Laser");
        harness.press_at(harness.click_pos() + vec2(240.0, 170.0));

        assert!(harness.app.canvas.editing_text.is_none());
        assert_eq!(harness.app.project.layers.len(), 1);
        assert_eq!(harness.layer_text(0), Some("Laser"));
    }

    #[test]
    fn a_click_on_the_field_itself_keeps_it_open() {
        let mut harness = Harness::new();

        harness.click();
        harness.type_text("Laser");

        let box_of_layer = harness.app.project.layers[0].bounds().unwrap();
        let transform = crate::ui::CanvasTransform::new(
            harness.app.canvas.rect,
            harness.app.canvas.zoom,
            harness.app.canvas.offset,
        );
        let field = transform.to_screen(box_of_layer.0, box_of_layer.3) + vec2(20.0, -15.0);

        harness.press_at(field);
        harness.release_at(field);

        assert_eq!(harness.editing(), Some("Laser"));
        assert_eq!(harness.app.project.layers.len(), 1);
    }
}

/// Layer name of a text: its first line, short enough to fit the layer list.
fn text_layer_name(content: &str) -> String {
    const MAX_CHARS: usize = 24;

    let first_line = content.lines().next().unwrap_or("").trim();
    let mut name: String = first_line.chars().take(MAX_CHARS).collect();

    if first_line.chars().count() > MAX_CHARS {
        name.push('…');
    }
    if name.is_empty() {
        name = "Text".to_string();
    }

    name
}
