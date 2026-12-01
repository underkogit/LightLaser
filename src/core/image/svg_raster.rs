use std::path::Path;
use std::sync::OnceLock;

use image::DynamicImage;
use resvg::usvg;
use tiny_skia::Pixmap;

/// Parsing options shared by every SVG in the process.
///
/// `<text>` elements are turned into outlines while parsing, and the default font database
/// is empty, so without this every text drawing would come out blank. Scanning the system
/// font directories is slow, hence the one-off initialization.
fn options() -> &'static usvg::Options<'static> {
    static OPTIONS: OnceLock<usvg::Options<'static>> = OnceLock::new();

    OPTIONS.get_or_init(|| {
        let mut options = usvg::Options::default();
        options.fontdb = crate::core::fonts::database().clone();
        options
    })
}

/// Parses an SVG file into a render tree.
fn load_tree(path: &Path) -> Result<usvg::Tree, String> {
    let svg_data = std::fs::read(path).map_err(|e| format!("svg read: {}", e))?;
    usvg::Tree::from_data(&svg_data, options()).map_err(|e| format!("svg parse: {}", e))
}

/// Size the renderer resolved for the file, in user units (CSS pixels at 96 dpi).
///
/// This is the size the drawing was built for, not the size it should occupy on the workbed:
/// use [`crate::core::image::svg_size_mm`] for that, because the authored millimetres are
/// only in the file's own attributes.
pub fn svg_user_size_px(path: &Path) -> Result<(f64, f64), String> {
    let tree = load_tree(path)?;
    let size = tree.size();
    let width = size.width() as f64;
    let height = size.height() as f64;

    if width > 0.0 && height > 0.0 {
        Ok((width, height))
    } else {
        Err("svg has zero size".to_string())
    }
}

/// Largest edge a raster box may have, which keeps very long drawings from allocating a huge
/// pixmap.
const MAX_BOX_EDGE: f64 = 8192.0;

/// Pixel box used to rasterize an SVG that belongs to a layer of the given size.
///
/// The box carries the layer's aspect ratio, so the texture can be drawn straight into the
/// layer's bounds without being stretched. Both edges shrink together when the box would be
/// too large: capping one edge alone would change the aspect ratio and stretch the drawing.
pub fn svg_raster_box(width_mm: f64, height_mm: f64, target_px_width: u32) -> (u32, u32) {
    let aspect = height_mm.max(1e-3) / width_mm.max(1e-3);
    let width_px = target_px_width.max(1) as f64;
    let height_px = (width_px * aspect).max(1.0);

    let scale = (MAX_BOX_EDGE / width_px)
        .min(MAX_BOX_EDGE / height_px)
        .min(1.0);

    (
        (width_px * scale).round().max(1.0) as u32,
        (height_px * scale).round().max(1.0) as u32,
    )
}

/// Rasterizes an SVG into an exact pixel box, scaled uniformly and centred.
///
/// One scale is used for both axes, so the drawing keeps its own aspect ratio inside whatever
/// box it is given: a file whose aspect differs from the layer's is letterboxed rather than
/// stretched.
pub fn rasterize_svg_into_box(
    path: &Path,
    target_px_width: u32,
    target_px_height: u32,
) -> Result<DynamicImage, String> {
    let tree = load_tree(path)?;
    render_into_box(&tree, target_px_width, target_px_height)
}

/// Same as [`rasterize_svg_into_box`], for a drawing that exists in memory only.
pub fn rasterize_svg_data_into_box(
    data: &[u8],
    target_px_width: u32,
    target_px_height: u32,
) -> Result<DynamicImage, String> {
    let tree = usvg::Tree::from_data(data, options()).map_err(|e| format!("svg parse: {}", e))?;
    render_into_box(&tree, target_px_width, target_px_height)
}

fn render_into_box(
    tree: &usvg::Tree,
    target_px_width: u32,
    target_px_height: u32,
) -> Result<DynamicImage, String> {
    let size = tree.size();
    let svg_width = size.width() as f64;
    let svg_height = size.height() as f64;
    if svg_width <= 0.0 || svg_height <= 0.0 {
        return Err("svg has zero size".to_string());
    }

    let px_width = target_px_width.max(1);
    let px_height = target_px_height.max(1);
    let mut pixmap =
        Pixmap::new(px_width, px_height).ok_or_else(|| "failed to create pixmap".to_string())?;

    let scale = (px_width as f64 / svg_width)
        .min(px_height as f64 / svg_height) as f32;
    let transform = tiny_skia::Transform {
        sx: scale,
        kx: 0.0,
        ky: 0.0,
        sy: scale,
        tx: ((px_width as f64 - svg_width * scale as f64) / 2.0) as f32,
        ty: ((px_height as f64 - svg_height * scale as f64) / 2.0) as f32,
    };

    resvg::render(tree, transform, &mut pixmap.as_mut());

    let rgba = image::RgbaImage::from_raw(px_width, px_height, pixmap.data().to_vec())
        .ok_or_else(|| "failed to convert pixmap to image".to_string())?;

    Ok(DynamicImage::ImageRgba8(rgba))
}

/// Millimetres a text drawing occupies: `0.6 * font_size` per character and `1.2 * font_size`
/// per line, which is what the glyph outlines of a sans-serif font need.
pub fn text_box_mm(content: &str, font_size_mm: f64) -> (f64, f64) {
    let size = font_size_mm.max(0.1);
    let columns = content
        .lines()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(1)
        .max(1) as f64;
    let rows = content.lines().count().max(1) as f64;

    (columns * size * 0.6, rows * size * 1.2)
}

/// Text as a white SVG with black glyphs, the form both the canvas texture and the engraver
/// expect. Every line becomes its own `tspan`, so a multi-line text keeps its line breaks.
pub fn text_svg(content: &str, font_size_mm: f64, font_family: &str) -> String {
    let size = font_size_mm.max(0.1);
    let (width_mm, height_mm) = text_box_mm(content, size);

    let mut spans = String::new();
    for (line, text) in content.lines().enumerate() {
        spans.push_str(&format!(
            r#"<tspan x="0" y="{:.4}">{}</tspan>"#,
            size * (1.0 + 1.2 * line as f64),
            escape_xml(text)
        ));
    }

    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}mm" height="{h}mm" viewBox="0 0 {w} {h}">
  <rect x="0" y="0" width="{w}" height="{h}" fill="white"/>
  <text font-family="{family}" font-size="{size}" fill="black">{spans}</text>
</svg>"##,
        family = escape_xml(crate::core::fonts::resolve(font_family)),
        w = width_mm,
        h = height_mm,
        size = size,
        spans = spans,
    )
}

fn escape_xml(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());

    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(c),
        }
    }

    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_svg(name: &str, svg: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join("lightlaser-svg-raster-test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(name);
        std::fs::write(&path, svg).unwrap();
        path
    }

    fn dark_pixels(image: &DynamicImage) -> usize {
        image
            .to_luma8()
            .pixels()
            .filter(|pixel| pixel.0[0] < 128)
            .count()
    }

    #[test]
    fn text_is_rasterized_with_system_fonts() {
        let path = temp_svg(
            "text.svg",
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="12mm" viewBox="0 0 20 12">
  <rect x="0" y="0" width="20" height="12" fill="white"/>
  <text x="1" y="9" font-family="sans-serif" font-size="10" fill="black">H</text>
</svg>"##,
        );

        let image = rasterize_svg_into_box(&path, 200, 120).unwrap();

        assert!(
            dark_pixels(&image) > 20,
            "no glyph outlines in the raster: {} dark pixels",
            dark_pixels(&image)
        );
    }

    #[test]
    fn cyrillic_text_is_rasterized_too() {
        let path = temp_svg(
            "cyrillic.svg",
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="12mm" viewBox="0 0 20 12">
  <rect x="0" y="0" width="20" height="12" fill="white"/>
  <text x="1" y="9" font-family="sans-serif" font-size="10" fill="black">Ы</text>
</svg>"##,
        );

        let image = rasterize_svg_into_box(&path, 200, 120).unwrap();

        assert!(dark_pixels(&image) > 20, "{}", dark_pixels(&image));
    }

    #[test]
    fn a_text_drawing_keeps_every_line_and_escapes_markup() {
        let svg = text_svg("A&B\nCD", 10.0, "");

        assert_eq!(svg.matches("<tspan").count(), 2, "{}", svg);
        assert!(svg.contains("A&amp;B"), "{}", svg);
    }

    #[test]
    fn a_text_drawing_names_the_chosen_font_family() {
        let svg = text_svg("A", 10.0, "Consolas");

        assert!(svg.contains(r#"font-family="Consolas""#), "{}", svg);
        assert!(text_svg("A", 10.0, "").contains(r#"font-family="sans-serif""#));
    }

    #[test]
    fn a_font_family_cannot_break_out_of_its_attribute() {
        let svg = text_svg("A", 10.0, r#"Bad" onload="x"#);

        assert!(
            svg.contains(r#"font-family="Bad&quot; onload=&quot;x""#),
            "{}",
            svg
        );
    }

    #[test]
    fn the_box_of_a_text_counts_characters_not_bytes() {
        assert_eq!(text_box_mm("ЫЫ", 10.0).0, 12.0);
        assert_eq!(text_box_mm("a\nb", 10.0).1, 24.0);
    }

    #[test]
    fn a_two_line_text_is_rasterized_on_both_lines() {
        let svg = text_svg("H\nH", 10.0, "sans-serif");
        let image = rasterize_svg_data_into_box(svg.as_bytes(), 120, 240).unwrap();
        let gray = image.to_luma8();

        let top = (0..120).any(|y| (0..120).any(|x| gray.get_pixel(x, y).0[0] < 128));
        let bottom = (120..240).any(|y| (0..120).any(|x| gray.get_pixel(x, y).0[0] < 128));

        assert!(top && bottom, "top={} bottom={}", top, bottom);
    }
}
