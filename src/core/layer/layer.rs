use serde::{Deserialize, Serialize};

use crate::core::vector::{PathNode, StrokeStyle};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LayerUnit {
    #[default]
    Millimeter,
    Inch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EngraveMode {
    #[default]
    Raster,
    Lines,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum LayerSource {
    Image { path: String },
    Svg { path: String },
    Gcode { path: String },
    Gerber { path: String },
    Vector,
    Text { content: String, font_size_mm: f64 },
}

impl LayerSource {
    pub fn kind_label(&self) -> &'static str {
        match self {
            LayerSource::Image { .. } => "image",
            LayerSource::Svg { .. } => "svg",
            LayerSource::Gcode { .. } => "gcode",
            LayerSource::Gerber { .. } => "gerber",
            LayerSource::Vector => "vector",
            LayerSource::Text { .. } => "text",
        }
    }

    /// Human readable name of the source kind, used by the canvas label.
    pub fn display_label(&self) -> &'static str {
        match self {
            LayerSource::Image { .. } => "Image",
            LayerSource::Svg { .. } => "SVG",
            LayerSource::Gcode { .. } => "GCode",
            LayerSource::Gerber { .. } => "Gerber",
            LayerSource::Vector => "Vector",
            LayerSource::Text { .. } => "Text",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerParams {
    #[serde(default = "default_power")]
    pub power_percent: f64,

    #[serde(default = "default_feed")]
    pub feed_rate: f64,

    #[serde(default = "default_passes")]
    pub passes: u32,

    #[serde(default = "default_true")]
    pub dynamic_power: bool,

    #[serde(default = "default_px_mm")]
    pub pixels_per_mm: f64,

    #[serde(default = "default_threshold")]
    pub threshold: u8,

    #[serde(default)]
    pub dither: bool,

    #[serde(default)]
    pub invert: bool,

    #[serde(default)]
    pub engrave_mode: EngraveMode,
}

impl Default for LayerParams {
    fn default() -> Self {
        Self {
            power_percent: default_power(),
            feed_rate: default_feed(),
            passes: default_passes(),
            dynamic_power: true,
            pixels_per_mm: default_px_mm(),
            threshold: default_threshold(),
            dither: false,
            invert: false,
            engrave_mode: EngraveMode::Raster,
        }
    }
}

impl LayerParams {
    pub fn spindle_value(&self, spindle_max: f64) -> f64 {
        let scale = if spindle_max > 0.0 { spindle_max } else { 1000.0 };
        ((self.power_percent.clamp(0.0, 100.0) / 100.0) * scale).round()
    }
}

fn default_power() -> f64 {
    50.0
}

fn default_feed() -> f64 {
    1000.0
}

fn default_passes() -> u32 {
    1
}

fn default_px_mm() -> f64 {
    10.0
}

fn default_threshold() -> u8 {
    128
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorShape {
    #[serde(default)]
    pub nodes: Vec<PathNode>,

    #[serde(default)]
    pub stroke: StrokeStyle,

    #[serde(default)]
    pub closed: bool,
}

impl Default for VectorShape {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            stroke: StrokeStyle::default(),
            closed: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Layer {
    #[serde(default)]
    pub id: u64,

    #[serde(default)]
    pub group: crate::core::layer::GroupId,

    pub name: String,
    pub source: LayerSource,

    #[serde(default = "default_true")]
    pub is_visible: bool,

    #[serde(default = "default_true")]
    pub is_enabled: bool,

    #[serde(default)]
    pub params: LayerParams,

    #[serde(default)]
    pub bounds: Option<[f64; 4]>,

    #[serde(default)]
    pub shapes: Vec<VectorShape>,

    #[serde(default)]
    pub mirror_x: bool,

    #[serde(default)]
    pub mirror_y: bool,
}

impl Layer {
    pub fn new(name: String, source: LayerSource) -> Self {
        Self {
            id: 0,
            group: 0,
            name,
            source,
            is_visible: true,
            is_enabled: true,
            params: LayerParams::default(),
            bounds: None,
            shapes: Vec::new(),
            mirror_x: false,
            mirror_y: false,
        }
    }

    pub fn set_bounds(&mut self, min_x: f64, min_y: f64, max_x: f64, max_y: f64) {
        self.bounds = Some([min_x, min_y, max_x, max_y]);
    }

    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        self.bounds.map(|b| (b[0], b[1], b[2], b[3]))
    }

    pub fn is_vector(&self) -> bool {
        matches!(self.source, LayerSource::Vector)
    }

    pub fn is_raster(&self) -> bool {
        matches!(
            self.source,
            LayerSource::Image { .. } | LayerSource::Svg { .. } | LayerSource::Text { .. }
        )
    }

    pub fn text_content(&self) -> Option<&str> {
        if let LayerSource::Text { content, .. } = &self.source {
            Some(content.as_str())
        } else {
            None
        }
    }

    pub fn text_font_size(&self) -> Option<f64> {
        if let LayerSource::Text { font_size_mm, .. } = &self.source {
            Some(*font_size_mm)
        } else {
            None
        }
    }

    pub fn set_text(&mut self, content: String, font_size_mm: f64) {
        let mut old_content = String::new();
        let mut old_size = font_size_mm;
        if let LayerSource::Text { content: c, font_size_mm: s } = &self.source {
            old_content = c.clone();
            old_size = *s;
        }
        let font_w = font_size_mm * content.len() as f64 * 0.6;
        let font_h = font_size_mm * 1.2;
        if let Some(b) = self.bounds.as_mut() {
            let w = b[2] - b[0];
            let h = b[3] - b[1];
            let (old_w, old_h) = (old_size * old_content.len() as f64 * 0.6, old_size * 1.2);
            let dx = if old_w > 0.0 { (w - old_w) * 0.5 } else { 0.0 };
            let dy = if old_h > 0.0 { (h - old_h) * 0.5 } else { 0.0 };
            b[0] -= dx;
            b[1] -= dy;
            b[2] = b[0] + font_w;
            b[3] = b[1] + font_h;
        }
        self.source = LayerSource::Text { content, font_size_mm };
    }

    pub fn recompute_bounds(&mut self) {
        if self.shapes.is_empty() {
            if self.is_vector() {
                self.bounds = None;
            }
            return;
        }

        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut any = false;

        for shape in &self.shapes {
            let mut path = crate::core::vector::VectorPath::new();
            path.nodes = shape.nodes.clone();
            path.stroke = shape.stroke.clone();
            path.closed = shape.closed;

            if let Some((a, b, c, d)) = path.bounds(0.1) {
                min_x = min_x.min(a);
                min_y = min_y.min(b);
                max_x = max_x.max(c);
                max_y = max_y.max(d);
                any = true;
            }
        }

        if any {
            self.set_bounds(min_x, min_y, max_x, max_y);
        }
    }

    pub fn translate(&mut self, dx: f64, dy: f64) {
        for shape in &mut self.shapes {
            for node in &mut shape.nodes {
                node.point.x += dx;
                node.point.y += dy;
                node.handle_in.x += dx;
                node.handle_in.y += dy;
                node.handle_out.x += dx;
                node.handle_out.y += dy;
            }
        }

        if let Some(b) = self.bounds.as_mut() {
            b[0] += dx;
            b[1] += dy;
            b[2] += dx;
            b[3] += dy;
        }
    }

    /// Mirrors the layer about `center`.
    ///
    /// Raster and segment layers only flip their content inside their own box and move the
    /// box, because their geometry is rebuilt from the source file on demand. Vector layers
    /// carry absolute coordinates, so their nodes are mirrored directly.
    pub fn mirror(&mut self, mirror_x: bool, center: [f64; 2]) {
        if self.is_vector() {
            for shape in &mut self.shapes {
                for node in &mut shape.nodes {
                    if mirror_x {
                        node.point.x = 2.0 * center[0] - node.point.x;
                        node.handle_in.x = 2.0 * center[0] - node.handle_in.x;
                        node.handle_out.x = 2.0 * center[0] - node.handle_out.x;
                    } else {
                        node.point.y = 2.0 * center[1] - node.point.y;
                        node.handle_in.y = 2.0 * center[1] - node.handle_in.y;
                        node.handle_out.y = 2.0 * center[1] - node.handle_out.y;
                    }
                }
                shape.nodes.reverse();
            }
            self.recompute_bounds();
            return;
        }

        if mirror_x {
            self.mirror_x = !self.mirror_x;
        } else {
            self.mirror_y = !self.mirror_y;
        }

        if let Some(b) = self.bounds.as_mut() {
            let previous = *b;
            if mirror_x {
                b[0] = 2.0 * center[0] - previous[2];
                b[2] = 2.0 * center[0] - previous[0];
            } else {
                b[1] = 2.0 * center[1] - previous[3];
                b[3] = 2.0 * center[1] - previous[1];
            }
        }
    }
}
