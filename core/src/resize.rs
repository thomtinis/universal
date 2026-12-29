use crate::tool::ToolError;
use fast_image_resize::Resizer;
use image::DynamicImage;
use serde::Deserialize;

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Bounds {
    pub width: u32,
    pub height: u32,
}

pub fn shrink_to_fit(pixels: DynamicImage, bounds: Bounds) -> Result<DynamicImage, ToolError> {
    let (width, height) = fitted_size(pixels.width(), pixels.height(), bounds);
    if (width, height) == (pixels.width(), pixels.height()) {
        return Ok(pixels);
    }
    let mut resized = DynamicImage::new(width, height, pixels.color());
    Resizer::new()
        .resize(&pixels, &mut resized, None)
        .map_err(|error| ToolError::Resize(error.to_string()))?;
    Ok(resized)
}

fn fitted_size(width: u32, height: u32, bounds: Bounds) -> (u32, u32) {
    let horizontal = f64::from(bounds.width) / f64::from(width);
    let vertical = f64::from(bounds.height) / f64::from(height);
    let scale = horizontal.min(vertical).min(1.0);
    let scaled = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    (scaled(width), scaled(height))
}
