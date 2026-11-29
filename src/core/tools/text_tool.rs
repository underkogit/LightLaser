use egui::{Color32, Pos2};

use crate::core::tools::tool::{
    Tool, ToolCommit, ToolContext, ToolEvent, ToolKind, ToolPreview, ToolResponse,
};
use crate::core::vector::CurvePoint;

pub struct TextTool {
    pending: Option<CurvePoint>,
}

impl Default for TextTool {
    fn default() -> Self {
        Self { pending: None }
    }
}

impl TextTool {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Tool for TextTool {
    fn kind(&self) -> ToolKind {
        ToolKind::Text
    }

    fn reset(&mut self) {
        self.pending = None;
    }

    fn is_active(&self) -> bool {
        self.pending.is_some()
    }

    fn hint(&self) -> &'static str {
        "click to place text, Esc to cancel"
    }

    fn handle(&mut self, event: ToolEvent, ctx: &ToolContext) -> ToolResponse {
        match event {
            ToolEvent::PrimaryDown => {
                let p = ctx.snapped;
                self.pending = Some(p);
                ToolResponse::Commit(vec![ToolCommit::TextAt {
                    position: p,
                    content: "Text".into(),
                    font_size_mm: 10.0,
                }])
            }
            ToolEvent::Escape => {
                self.pending = None;
                ToolResponse::Cancel
            }
            _ => ToolResponse::None,
        }
    }

    fn preview(&self, to_screen: &dyn Fn(CurvePoint) -> Pos2) -> ToolPreview {
        let mut preview = ToolPreview::default();
        let color = Color32::from_rgb(100, 200, 255);
        if let Some(p) = self.pending {
            preview.points.push((to_screen(p), color));
        }
        preview
    }
}