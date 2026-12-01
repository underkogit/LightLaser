use egui::{CursorIcon, Response, Vec2};

use crate::core::image::text_box_mm;
use crate::core::layer::{Layer, LayerSource, Project, VectorShape};
use crate::core::tools::{
    ToolCommit, ToolContext, ToolEvent, ToolKind, ToolModifiers, ToolResponse,
};
use crate::core::vector::{CurvePoint, VectorPath};
use crate::ui::{
    CanvasTransform, LaserApp,
    selection::{self, HandleKind},
};

use super::state::{DragMode, LayerDragState, TextEdit};

pub fn handle_interaction(
    app: &mut LaserApp,
    ui: &mut egui::Ui,
    response: &Response,
    transform: &CanvasTransform,
) {
    let Some(pos) = response.hover_pos() else {
        app.status_bar.set_mouse_world(f64::NAN, f64::NAN);
        return;
    };
    let (wx, wy) = transform.to_world(pos);
    let world = CurvePoint::new(wx, wy);

    app.status_bar.set_mouse_world(wx, wy);
    app.canvas.hovered_layer = hit_test_layers(&app.project, world);

    let scroll = ui.input(|i| i.smooth_scroll_delta.y);
    if scroll != 0.0 {
        let zoom_factor = 1.0 + scroll * 0.001;
        let cursor_rel = pos - transform.rect.center();
        app.zoom_on_position(zoom_factor, cursor_rel);
    }

    if app.canvas.editing_text.is_some() {
        if ui.input(|i| i.pointer.middle_down())
            && response.dragged_by(egui::PointerButton::Middle)
        {
            app.canvas.offset += response.drag_delta();
        }
        ui.ctx().set_cursor_icon(CursorIcon::Text);
        return;
    }

    let modifiers = ui.input(|i| ToolModifiers {
        shift: i.modifiers.shift,
        ctrl: i.modifiers.ctrl,
        alt: i.modifiers.alt,
    });

    if app.tools.current != ToolKind::Select {
        handle_tool_input(app, ui, response, transform, &modifiers);
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    } else {
        handle_select_input(app, ui, response, transform, &world, &modifiers);
    }
}

fn handle_select_input(
    app: &mut LaserApp,
    ui: &mut egui::Ui,
    response: &Response,
    transform: &CanvasTransform,
    world: &CurvePoint,
    modifiers: &ToolModifiers,
) {
    let world = *world;
    let tol_mm = (8.0 / transform.scale.max(0.0001) as f64).max(0.2);

    if ui.input(|i| i.pointer.middle_down()) {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        if response.dragged_by(egui::PointerButton::Middle) {
            app.canvas.offset += response.drag_delta();
        }
        return;
    }

    update_cursor(app, ui, response, world, tol_mm);

    if ui.input(|i| i.pointer.primary_pressed()) {
        handle_primary_down(app, world, tol_mm, modifiers);
    }

    if ui.input(|i| i.pointer.primary_released()) {
        if let DragMode::RubberBand {
            start_world,
            current_world,
        } = app.canvas.drag
        {
            apply_rubber_band_selection(app, start_world, current_world, modifiers);
        }
        app.canvas.drag = DragMode::None;

        // Shift starts an additive selection, but it is also the "move without snapping"
        // modifier. The toggle only applies to a click that never became a drag, so
        // Shift-dragging keeps the object selected and moves it.
        if let Some(li) = app.canvas.pending_toggle.take() {
            if response.clicked() {
                app.ui_state.selection.toggle_layer(li);
            }
        }
    }

    if let DragMode::RubberBand { current_world, .. } = &mut app.canvas.drag {
        *current_world = world;
    }

    if response.dragged_by(egui::PointerButton::Primary) {
        handle_drag(app, response, transform, world, modifiers);
    }

    if ui.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)) {
        delete_selected(app);
    }

    // Double-click on a text layer to start editing
    if response.double_clicked_by(egui::PointerButton::Primary) {
        if let Some(li) = app.canvas.hovered_layer {
            if let Some(content) = app
                .project
                .layers
                .get(li)
                .and_then(|layer| layer.text_content())
            {
                app.canvas.editing_text = Some(TextEdit {
                    layer: li,
                    content: content.to_string(),
                    anchor: None,
                    armed: false,
                });
            }
        }
    }
}

fn update_cursor(
    app: &LaserApp,
    ui: &mut egui::Ui,
    response: &Response,
    world: CurvePoint,
    tol_mm: f64,
) {
    if response.dragged_by(egui::PointerButton::Primary) || ui.input(|i| i.pointer.primary_down()) {
        match app.canvas.drag {
            DragMode::MoveLayer { .. } | DragMode::Pan => {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing)
            }
            DragMode::MoveNode { .. } => ui.ctx().set_cursor_icon(CursorIcon::Move),
            DragMode::MoveHandle { .. } => ui.ctx().set_cursor_icon(CursorIcon::PointingHand),
            DragMode::RubberBand { .. } => ui.ctx().set_cursor_icon(CursorIcon::Crosshair),
            DragMode::None => {}
        }
        return;
    }

    let mut hover_icon = CursorIcon::Default;

    if let Some(li) = app.ui_state.selection.layer {
        if let Some(layer) = app.project.layers.get(li) {
            if let Some(si) = app.ui_state.selection.shape {
                if let Some(shape) = layer.shapes.get(si) {
                    if let Some(ni) = app.ui_state.selection.node {
                        if let Some(node) = shape.nodes.get(ni) {
                            let t2 = tol_mm * tol_mm;
                            if node.has_handles() {
                                if selection::dist2(node.handle_out, world) <= t2
                                    || selection::dist2(node.handle_in, world) <= t2
                                {
                                    hover_icon = CursorIcon::PointingHand;
                                }
                            }
                        }
                    }

                    if hover_icon == CursorIcon::Default {
                        let mut path = VectorPath::new();
                        path.nodes = shape.nodes.clone();
                        for node in &path.nodes {
                            if selection::dist2(node.point, world) <= tol_mm * tol_mm {
                                hover_icon = CursorIcon::Move;
                                break;
                            }
                        }
                    }

                    if hover_icon == CursorIcon::Default {
                        let mut path = VectorPath::new();
                        path.nodes = shape.nodes.clone();
                        path.stroke = shape.stroke.clone();
                        path.closed = shape.closed;
                        if selection::hit_path(&path, world, tol_mm) {
                            hover_icon = CursorIcon::Move;
                        }
                    }
                }
            }

            if hover_icon == CursorIcon::Default && layer.is_vector() {
                'shapes: for shape in &layer.shapes {
                    let mut path = VectorPath::new();
                    path.nodes = shape.nodes.clone();
                    for node in &path.nodes {
                        if selection::dist2(node.point, world) <= tol_mm * tol_mm {
                            hover_icon = CursorIcon::Move;
                            break 'shapes;
                        }
                    }
                }
            }
        }
    }

    if hover_icon == CursorIcon::Default && hit_test_layers(&app.project, world).is_some() {
        hover_icon = CursorIcon::Move;
    }

    ui.ctx().set_cursor_icon(hover_icon);
}

fn handle_primary_down(
    app: &mut LaserApp,
    world: CurvePoint,
    tol_mm: f64,
    modifiers: &ToolModifiers,
) {
    // A new press starts a new gesture, so any toggle left over from the previous one is stale.
    app.canvas.pending_toggle = None;

    let mut picked = false;
    let mut changed = false;

    if let Some(li) = app.ui_state.selection.layer {
        if let Some(layer) = app.project.layers.get(li) {
            if let Some(si) = app.ui_state.selection.shape {
                if let Some(shape) = layer.shapes.get(si) {
                    if let Some(ni) = app.ui_state.selection.node {
                        if let Some(node) = shape.nodes.get(ni) {
                            let t2 = tol_mm * tol_mm;
                            if node.has_handles() {
                                if selection::dist2(node.handle_out, world) <= t2 {
                                    app.canvas.drag = DragMode::MoveHandle {
                                        layer: li,
                                        shape: si,
                                        node: ni,
                                        handle: HandleKind::Out,
                                    };
                                    picked = true;
                                } else if selection::dist2(node.handle_in, world) <= t2 {
                                    app.canvas.drag = DragMode::MoveHandle {
                                        layer: li,
                                        shape: si,
                                        node: ni,
                                        handle: HandleKind::In,
                                    };
                                    picked = true;
                                }
                            }
                        }
                    }

                    if !picked {
                        let mut path = VectorPath::new();
                        path.nodes = shape.nodes.clone();
                        for (ni, node) in path.nodes.iter().enumerate() {
                            if selection::dist2(node.point, world) <= tol_mm * tol_mm {
                                app.ui_state.selection.node = Some(ni);
                                app.ui_state.selection.handle = None;
                                app.canvas.drag = DragMode::MoveNode {
                                    layer: li,
                                    shape: si,
                                    node: ni,
                                };
                                picked = true;
                                changed = true;
                                break;
                            }
                        }
                    }
                }
            }

            if !picked && layer.is_vector() {
                'outer: for (si, shape) in layer.shapes.iter().enumerate() {
                    let mut path = VectorPath::new();
                    path.nodes = shape.nodes.clone();
                    for (ni, node) in path.nodes.iter().enumerate() {
                        if selection::dist2(node.point, world) <= tol_mm * tol_mm {
                            app.ui_state.selection.shape = Some(si);
                            app.ui_state.selection.node = Some(ni);
                            app.ui_state.selection.handle = None;
                            app.canvas.drag = DragMode::MoveNode {
                                layer: li,
                                shape: si,
                                node: ni,
                            };
                            picked = true;
                            changed = true;
                            break 'outer;
                        }
                    }
                }
            }

            if !picked && layer.is_vector() {
                for (si, shape) in layer.shapes.iter().enumerate() {
                    let mut path = VectorPath::new();
                    path.nodes = shape.nodes.clone();
                    path.stroke = shape.stroke.clone();
                    path.closed = shape.closed;
                    if selection::hit_path(&path, world, tol_mm) {
                        app.ui_state.selection.shape = Some(si);
                        app.ui_state.selection.node = None;
                        app.ui_state.selection.handle = None;
                        let states = collect_drag_states(app);
                        app.canvas.drag = DragMode::MoveLayer {
                            start_world: world,
                            start_states: states,
                        };
                        picked = true;
                        changed = true;
                        break;
                    }
                }
            }
        }
    }

    if !picked {
        if let Some(li) = hit_test_layers(&app.project, world) {
            if modifiers.shift {
                if app.ui_state.selection.is_layer_selected(li) {
                    // Hold the toggle back until the press is known to be a click. Shift is
                    // also the modifier that moves without grid snapping, and deselecting the
                    // object mid-press would leave the drag with nothing to move.
                    app.canvas.pending_toggle = Some(li);
                } else {
                    app.ui_state.selection.toggle_layer(li);
                }
            } else if !app.ui_state.selection.is_layer_selected(li) {
                app.ui_state.selection.set_single_layer(li);
            }
            let states = collect_drag_states(app);
            app.canvas.drag = DragMode::MoveLayer {
                start_world: world,
                start_states: states,
            };
            changed = true;
        } else {
            if !modifiers.shift {
                app.ui_state.selection.clear();
            }
            app.canvas.drag = DragMode::RubberBand {
                start_world: world,
                current_world: world,
            };
        }
    }

    if changed {
        app.push_history();
    }
}

fn collect_drag_states(app: &LaserApp) -> Vec<LayerDragState> {
    let mut ids = app.ui_state.selection.layers.clone();
    if let Some(id) = app.ui_state.selection.layer {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return Vec::new();
    }

    let mut states = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(layer) = app.project.layers.get(id) {
            let start_shape_nodes = layer
                .shapes
                .iter()
                .map(|s| s.nodes.clone())
                .collect::<Vec<_>>();
            states.push(LayerDragState {
                id,
                start_bounds: layer.bounds,
                start_shape_nodes,
            });
        }
    }
    states
}

fn apply_rubber_band_selection(
    app: &mut LaserApp,
    start_world: CurvePoint,
    current_world: CurvePoint,
    modifiers: &ToolModifiers,
) {
    let min_x = start_world.x.min(current_world.x);
    let max_x = start_world.x.max(current_world.x);
    let min_y = start_world.y.min(current_world.y);
    let max_y = start_world.y.max(current_world.y);

    let mut found_indices = Vec::new();
    for (i, layer) in app.project.layers.iter().enumerate() {
        if !app.project.layer_visible(layer) {
            continue;
        }
        if let Some((lmin_x, lmin_y, lmax_x, lmax_y)) = layer.bounds() {
            if lmin_x >= min_x && lmax_x <= max_x && lmin_y >= min_y && lmax_y <= max_y {
                found_indices.push(i);
            }
        }
    }

    if modifiers.shift {
        for idx in found_indices {
            if !app.ui_state.selection.layers.contains(&idx) {
                app.ui_state.selection.layers.push(idx);
            }
        }
        app.ui_state.selection.layer = app.ui_state.selection.layers.last().copied();
    } else {
        app.ui_state.selection.layers = found_indices;
        app.ui_state.selection.layer = app.ui_state.selection.layers.last().copied();
    }
    app.ui_state.selection.shape = None;
    app.ui_state.selection.node = None;
    app.ui_state.selection.handle = None;
}

fn handle_drag(
    app: &mut LaserApp,
    response: &Response,
    transform: &CanvasTransform,
    world: CurvePoint,
    modifiers: &ToolModifiers,
) {
    let delta = response.drag_delta();
    let raw_dx = delta.x as f64 / transform.scale as f64;
    let raw_dy = -(delta.y as f64) / transform.scale as f64;

    // Holding Shift while dragging turns grid snapping off, so an object can be placed
    // freely. The modifier is read every frame, so this works whether Shift was pressed
    // before or during the drag. A step of zero means "do not snap".
    let snap_step = if modifiers.shift {
        0.0
    } else if app.tools.snap_enabled && app.tools.snap_mm > 0.0 {
        app.tools.snap_mm
    } else {
        0.0
    };

    match &app.canvas.drag {
        DragMode::Pan => {
            app.canvas.offset += delta;
        }
        DragMode::MoveLayer {
            start_world,
            start_states,
        } => {
            let mut target_x = world.x - start_world.x;
            let mut target_y = world.y - start_world.y;
            if snap_step > 0.0 {
                target_x = (target_x / snap_step).round() * snap_step;
                target_y = (target_y / snap_step).round() * snap_step;
            }

            let states = start_states.clone();
            for st in &states {
                if let Some(layer) = app.project.layers.get_mut(st.id) {
                    for (si, shape) in layer.shapes.iter_mut().enumerate() {
                        if let Some(start_nodes) = st.start_shape_nodes.get(si) {
                            for (ni, node) in shape.nodes.iter_mut().enumerate() {
                                if let Some(start_node) = start_nodes.get(ni) {
                                    node.point.x = start_node.point.x + target_x;
                                    node.point.y = start_node.point.y + target_y;
                                    node.handle_in.x = start_node.handle_in.x + target_x;
                                    node.handle_in.y = start_node.handle_in.y + target_y;
                                    node.handle_out.x = start_node.handle_out.x + target_x;
                                    node.handle_out.y = start_node.handle_out.y + target_y;
                                }
                            }
                        }
                    }

                    if let (Some(sb), Some(cb)) = (st.start_bounds, layer.bounds.as_mut()) {
                        cb[0] = sb[0] + target_x;
                        cb[1] = sb[1] + target_y;
                        cb[2] = sb[2] + target_x;
                        cb[3] = sb[3] + target_y;
                    }
                }
            }
        }
        DragMode::MoveNode { layer, shape, node } => {
            let mut tx = world.x;
            let mut ty = world.y;
            if snap_step > 0.0 {
                tx = (tx / snap_step).round() * snap_step;
                ty = (ty / snap_step).round() * snap_step;
            }
            if let Some(l) = app.project.layers.get_mut(*layer) {
                if let Some(s) = l.shapes.get_mut(*shape) {
                    if let Some(n) = s.nodes.get_mut(*node) {
                        let dx = tx - n.point.x;
                        let dy = ty - n.point.y;
                        if dx != 0.0 || dy != 0.0 {
                            n.translate(dx, dy);
                        }
                    }
                    l.recompute_bounds();
                }
            }
        }
        DragMode::MoveHandle {
            layer,
            shape,
            node,
            handle,
        } => {
            let mut tx = world.x;
            let mut ty = world.y;
            if snap_step > 0.0 {
                tx = (tx / snap_step).round() * snap_step;
                ty = (ty / snap_step).round() * snap_step;
            }
            if let Some(l) = app.project.layers.get_mut(*layer) {
                if let Some(s) = l.shapes.get_mut(*shape) {
                    if let Some(n) = s.nodes.get_mut(*node) {
                        match handle {
                            HandleKind::Out => n.set_handle_out(tx, ty),
                            HandleKind::In => {
                                let hx = n.point.x - tx;
                                let hy = n.point.y - ty;
                                n.handle_out.x = n.point.x + hx;
                                n.handle_out.y = n.point.y + hy;
                                n.handle_in.x = tx;
                                n.handle_in.y = ty;
                            }
                        }
                    }
                    l.recompute_bounds();
                }
            }
        }
        DragMode::RubberBand { .. } => {
            let _ = (raw_dx, raw_dy);
        }
        DragMode::None => {}
    }
}

fn delete_selected(app: &mut LaserApp) {
    let sel = app.ui_state.selection.clone();
    if let (Some(li), Some(si)) = (sel.layer, sel.shape) {
        app.push_history();
        if let Some(layer) = app.project.layers.get_mut(li) {
            if si < layer.shapes.len() {
                layer.shapes.remove(si);
                layer.recompute_bounds();
            }
        }
        app.ui_state.selection.shape = None;
        app.ui_state.selection.node = None;
        app.ui_state.selection.handle = None;
    } else if !sel.layers.is_empty() {
        app.push_history();
        let mut to_remove = sel.layers.clone();
        to_remove.sort_unstable_by(|a, b| b.cmp(a));
        for idx in to_remove {
            app.project.remove_layer(idx);
        }
        app.ui_state.selection.clear();
    }
}

fn handle_tool_input(
    app: &mut LaserApp,
    ui: &mut egui::Ui,
    response: &Response,
    transform: &CanvasTransform,
    modifiers: &ToolModifiers,
) {
    let Some(pos) = response.hover_pos() else {
        return;
    };
    if !transform.rect.contains(pos) {
        return;
    }

    if ui.input(|i| i.pointer.middle_down()) {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        if response.dragged_by(egui::PointerButton::Middle) {
            app.canvas.offset += response.drag_delta();
        }
        return;
    }

    let (wx, wy) = transform.to_world(pos);
    let raw = CurvePoint::new(wx, wy);
    let snapped = app.tools.snap(raw);

    let ctx = ToolContext {
        world: raw,
        snapped,
        modifiers: *modifiers,
        tolerance_mm: 8.0 / transform.scale.max(0.0001) as f64,
    };

    let mut events: Vec<ToolEvent> = Vec::new();

    if ui.input(|i| i.pointer.primary_pressed()) {
        events.push(ToolEvent::PrimaryDown);
    }
    if ui.input(|i| i.pointer.primary_released()) {
        events.push(ToolEvent::PrimaryUp);
    }
    if ui.input(|i| i.pointer.secondary_pressed()) {
        events.push(ToolEvent::SecondaryDown);
    }
    if ui.input(|i| i.pointer.secondary_released()) {
        events.push(ToolEvent::SecondaryUp);
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        events.push(ToolEvent::Escape);
    }
    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        events.push(ToolEvent::Enter);
    }

    let double_click = ui.input(|i| {
        i.pointer
            .button_double_clicked(egui::PointerButton::Primary)
    });
    if double_click {
        events.push(ToolEvent::Finish);
    }

    if events.is_empty() {
        if ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
            events.push(ToolEvent::Move);
        }
    } else {
        events.push(ToolEvent::Move);
    }

    for ev in events {
        let resp = app.tools.dispatch(ev, &ctx);
        if let ToolResponse::Commit(commits) = resp {
            apply_commits(app, commits);
        }
    }
}

fn apply_commits(app: &mut LaserApp, commits: Vec<ToolCommit>) {
    let mut shapes: Vec<VectorShape> = Vec::new();
    let mut text_layer: Option<(CurvePoint, f64, String)> = None;

    for c in commits {
        match c {
            ToolCommit::Path(p) => {
                if p.nodes.len() < 2 {
                    continue;
                }
                shapes.push(VectorShape {
                    nodes: p.nodes,
                    stroke: p.stroke,
                    closed: p.closed,
                });
            }
            ToolCommit::TextAt {
                position,
                font_size_mm,
                font_family,
            } => {
                text_layer = Some((position, font_size_mm, font_family));
            }
        }
    }

    if let Some((pos, font_size, font_family)) = text_layer {
        app.push_history();

        let mut layer = Layer::new(
            "Text".into(),
            LayerSource::Text {
                content: String::new(),
                font_size_mm: font_size,
                font_family,
            },
        );
        let (width_mm, height_mm) = text_box_mm("", font_size);
        layer.set_bounds(pos.x, pos.y, pos.x + width_mm, pos.y + height_mm);

        let new_idx = app.project.add_layer(layer);
        app.ui_state.selection.set_single_layer(new_idx);
        app.ui_state.selection.shape = None;
        app.ui_state.selection.node = None;
        app.ui_state.selection.handle = None;

        app.canvas.editing_text = Some(TextEdit {
            layer: new_idx,
            content: String::new(),
            anchor: Some((pos.x, pos.y)),
            armed: false,
        });
        return;
    }

    if shapes.is_empty() {
        return;
    }

    app.push_history();

    let insert_at = app
        .ui_state
        .selection
        .layer
        .filter(|&i| i < app.project.layers.len() && app.project.layers[i].is_vector());

    if let Some(idx) = insert_at {
        for s in shapes {
            app.project.layers[idx].shapes.push(s);
        }
        app.project.layers[idx].recompute_bounds();
        let si = app.project.layers[idx].shapes.len() - 1;
        app.ui_state.selection.shape = Some(si);
        app.ui_state.selection.node = None;
        app.ui_state.selection.handle = None;
        return;
    }

    let mut layer = Layer::new("Vector".to_string(), LayerSource::Vector);
    for s in shapes {
        layer.shapes.push(s);
    }
    layer.recompute_bounds();

    let new_idx = app.project.add_layer(layer);
    let new_si = app.project.layers[new_idx].shapes.len().saturating_sub(1);
    app.ui_state.selection.set_single_layer(new_idx);
    app.ui_state.selection.shape = Some(new_si);
    app.ui_state.selection.node = None;
    app.ui_state.selection.handle = None;
}

fn hit_test_layers(project: &Project, p: CurvePoint) -> Option<usize> {
    for (i, layer) in project.layers.iter().enumerate().rev() {
        if !project.layer_visible(layer) {
            continue;
        }
        if let Some((min_x, min_y, max_x, max_y)) = layer.bounds() {
            if p.x >= min_x && p.x <= max_x && p.y >= min_y && p.y <= max_y {
                return Some(i);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tools::DEFAULT_FONT_SIZE_MM;

    fn place_text(app: &mut LaserApp) -> usize {
        apply_commits(
            app,
            vec![ToolCommit::TextAt {
                position: CurvePoint::new(12.0, 34.0),
                font_size_mm: DEFAULT_FONT_SIZE_MM,
                font_family: crate::core::fonts::DEFAULT_FONT_FAMILY.to_string(),
            }],
        );

        app.canvas.editing_text.as_ref().unwrap().layer
    }

    #[test]
    fn placing_a_text_opens_its_input_field() {
        let mut app = LaserApp::for_test();

        let index = place_text(&mut app);
        let layer = &app.project.layers[index];

        assert!(layer.text_content().is_some_and(|text| text.is_empty()));
        assert_eq!(app.ui_state.selection.layer, Some(index));
        assert_eq!(app.canvas.editing_text.as_ref().unwrap().anchor, Some((12.0, 34.0)));
    }

    #[test]
    fn what_was_typed_becomes_the_text_and_the_layer_name() {
        let mut app = LaserApp::for_test();
        let index = place_text(&mut app);

        app.commit_text(index, "Laser".to_string());
        app.canvas.editing_text = None;

        let layer = &app.project.layers[index];
        assert_eq!(layer.text_content(), Some("Laser"));
        assert_eq!(layer.name, "Laser");

        let (min_x, min_y, max_x, max_y) = layer.bounds().unwrap();
        assert_eq!((min_x, min_y), (12.0, 34.0));
        assert!(max_x > min_x && max_y > min_y);
        assert!(!crate::core::layer::layer_segments(layer).unwrap().is_empty());
    }

    #[test]
    fn a_text_left_empty_takes_its_layer_with_it() {
        let mut app = LaserApp::for_test();
        let index = place_text(&mut app);

        app.commit_text(index, "   ".to_string());

        assert!(app.project.layers.is_empty());
    }

    #[test]
    fn undoing_a_fresh_text_leaves_no_empty_layer_behind() {
        let mut app = LaserApp::for_test();
        let index = place_text(&mut app);
        app.commit_text(index, "Laser".to_string());

        app.undo();

        assert!(app.project.layers.is_empty());
    }

    #[test]
    fn undoing_a_retyped_text_brings_the_old_one_back() {
        let mut app = LaserApp::for_test();
        let index = place_text(&mut app);
        app.commit_text(index, "one".to_string());

        app.commit_text(index, "two".to_string());
        app.undo();

        assert_eq!(app.project.layers[0].text_content(), Some("one"));
    }
}
