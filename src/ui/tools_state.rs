use crate::core::tools::{
    CircleTool, CurveTool, LineTool, RectTool, SelectTool, TextTool, Tool, ToolContext, ToolEvent, ToolKind,
    ToolResponse,
};
use crate::core::vector::CurvePoint;

/// Grid snapping is always on, at this fixed step.
pub const SNAP_MM: f64 = 1.0;

pub struct ToolsState {
    pub current: ToolKind,
    pub select: SelectTool,
    pub line: LineTool,
    pub curve: CurveTool,
    pub rect: RectTool,
    pub circle: CircleTool,
    pub text_tool: TextTool,
    pub snap_mm: f64,
    pub snap_enabled: bool,
}

impl Default for ToolsState {
    fn default() -> Self {
        Self {
            current: ToolKind::Select,
            select: SelectTool::new(),
            line: LineTool::new(),
            curve: CurveTool::new(),
            rect: RectTool::new(),
            circle: CircleTool::new(),
            text_tool: TextTool::new(),
            snap_mm: SNAP_MM,
            snap_enabled: true,
        }
    }
}

impl ToolsState {
    pub fn set(&mut self, kind: ToolKind) {
        if self.current == kind {
            return;
        }
        self.active_tool_mut().reset();
        self.current = kind;
    }

    pub fn active_tool(&self) -> &dyn Tool {
        match self.current {
            ToolKind::Select => &self.select,
            ToolKind::Line => &self.line,
            ToolKind::Curve => &self.curve,
            ToolKind::Rect => &self.rect,
            ToolKind::Circle => &self.circle,
            ToolKind::Text => &self.text_tool,
        }
    }

    pub fn active_tool_mut(&mut self) -> &mut dyn Tool {
        match self.current {
            ToolKind::Select => &mut self.select,
            ToolKind::Line => &mut self.line,
            ToolKind::Curve => &mut self.curve,
            ToolKind::Rect => &mut self.rect,
            ToolKind::Circle => &mut self.circle,
            ToolKind::Text => &mut self.text_tool,
        }
    }

    pub fn snap(&self, p: CurvePoint) -> CurvePoint {
        if !self.snap_enabled || self.snap_mm <= 0.0 {
            return p;
        }
        let step = self.snap_mm;
        CurvePoint::new((p.x / step).round() * step, (p.y / step).round() * step)
    }

    pub fn dispatch(&mut self, event: ToolEvent, ctx: &ToolContext) -> ToolResponse {
        self.active_tool_mut().handle(event, ctx)
    }
}
