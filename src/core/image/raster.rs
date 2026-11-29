use image::{DynamicImage, GrayImage};

#[derive(Debug, Clone, Copy)]
pub struct RasterizeOptions {
    pub pixels_per_mm: f64,
    pub threshold: u8,
    pub invert: bool,
    pub dither: bool,
}

#[derive(Debug, Clone)]
pub struct RasterImage {
    pub px_width: u32,
    pub px_height: u32,
    pub width_mm: f64,
    pub height_mm: f64,
    pub pixels: GrayImage,
    pub threshold: u8,
    pub invert: bool,
    pub dither: bool,
}

const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

fn dither_threshold(x: u32, y: u32, threshold: u8) -> u8 {
    let cell = BAYER[(y % 4) as usize][(x % 4) as usize] as f64;
    let offset = (cell / 16.0 - 0.5) * 128.0;
    (threshold as f64 + offset).clamp(0.0, 255.0) as u8
}

impl RasterImage {
    pub fn width_px(&self) -> u32 {
        self.px_width
    }

    pub fn height_px(&self) -> u32 {
        self.px_height
    }

    pub fn is_dark(&self, x: u32, y: u32) -> bool {
        if x >= self.px_width || y >= self.px_height {
            return false;
        }
        let luma = self.pixels.get_pixel(x, y).0[0];
        let effective = if self.invert { 255 - luma } else { luma };
        let limit = if self.dither {
            dither_threshold(x, y, self.threshold)
        } else {
            self.threshold
        };
        effective < limit
    }
}

pub fn rasterize(
    image: &DynamicImage,
    options: RasterizeOptions,
    target_width_mm: Option<f64>,
) -> RasterImage {
    let ppm = options.pixels_per_mm.max(0.01);
    let aspect = if image.height() == 0 {
        1.0
    } else {
        image.width() as f64 / image.height() as f64
    };

    let width_mm = target_width_mm.unwrap_or(image.width() as f64 / ppm);
    let height_mm = width_mm / aspect.max(1e-9);

    let px_width = (width_mm * ppm).round().max(1.0) as u32;
    let px_height = (height_mm * ppm).round().max(1.0) as u32;

    let resized = image.resize_exact(px_width, px_height, image::imageops::FilterType::Lanczos3);

    let mut gray: GrayImage = resized.to_luma8();
    image::imageops::flip_vertical_in_place(&mut gray);

    RasterImage {
        px_width,
        px_height,
        width_mm,
        height_mm,
        pixels: gray,
        threshold: options.threshold,
        invert: options.invert,
        dither: options.dither,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_raster(luma: u8, dither: bool) -> RasterImage {
        let mut pixels = GrayImage::new(4, 4);
        for pixel in pixels.pixels_mut() {
            *pixel = image::Luma([luma]);
        }

        RasterImage {
            px_width: 4,
            px_height: 4,
            width_mm: 1.0,
            height_mm: 1.0,
            pixels,
            threshold: 128,
            invert: false,
            dither,
        }
    }

    fn dark_count(raster: &RasterImage) -> usize {
        (0..raster.px_height)
            .flat_map(|y| (0..raster.px_width).map(move |x| (x, y)))
            .filter(|(x, y)| raster.is_dark(*x, *y))
            .count()
    }

    #[test]
    fn dither_breaks_up_a_flat_gray_field() {
        let plain = flat_raster(120, false);
        let dithered = flat_raster(120, true);

        assert_eq!(dark_count(&plain), 16);
        assert!(dark_count(&dithered) > 0, "dither must keep some pixels");
        assert!(dark_count(&dithered) < 16, "dither must drop some pixels");
    }

    #[test]
    fn dither_keeps_solid_black_and_white() {
        assert_eq!(dark_count(&flat_raster(0, true)), 16);
        assert_eq!(dark_count(&flat_raster(255, true)), 0);
    }
}
