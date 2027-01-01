//! An owned RGBA readback can be compressed after releasing the display lock.
/// The Web adapter uses the same codec before copying data across the WASI boundary.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub preserve_alpha: bool,
}

impl Frame {
    pub fn into_png(self) -> Result<Vec<u8>, String> {
        let Self {
            width,
            height,
            mut pixels,
            preserve_alpha,
        } = self;
        // Page.captureScreenshot returns the composited page against its default
        // canvas background. Keep the protocol image opaque like Chromium during
        // ordinary use. Raster parity diagnostics can preserve the completed
        // surface alpha so coverage can be compared before the final white blend.
        if !preserve_alpha {
            for pixel in pixels.chunks_exact_mut(4) {
                pixel[3] = 255;
            }
        }
        let mut encoded = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut encoded, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
            writer
                .write_image_data(&pixels)
                .map_err(|error| error.to_string())?;
        }
        Ok(encoded)
    }
}
