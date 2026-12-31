//! Paint DragImage::Create's rounded background and pre-shaped URL and label.
//! Source: third_party/blink/renderer/core/page/drag_image.cc:202-269.
#![allow(non_snake_case)]

use paint_canvas::{draw_drag, draw_plain_text, ReplayFonts};
use raster_contracts::{DragTarget, DragText, ILinkDragEngine};
use skia::src::core::{SkPaint::SkPaint, SkRRect::SkRRect, SkRect::SkRect};
use std::io;

pub struct LinkDragEngine {
    fonts: ReplayFonts,
}

impl LinkDragEngine {
    pub fn new(fonts: ReplayFonts) -> Self {
        Self { fonts }
    }
}

impl ILinkDragEngine for LinkDragEngine {
    fn Draw(
        &self,
        target: DragTarget<'_>,
        size: (i32, i32),
        scale: f32,
        text: &DragText,
    ) -> io::Result<()> {
        draw_drag(target, |canvas| {
            canvas.scale(scale, scale);
            let mut background = SkPaint::default();
            background.setColor(0xff8c8c8c);
            background.setAntiAlias(true);
            let rect = SkRRect::MakeRectXY(&SkRect::MakeWH(size.0 as f32, size.1 as f32), 5., 5.);
            unsafe { canvas.draw_rrect(&rect, &background) }
                .map_err(|e| io::Error::other(format!("link drag background: {e:?}")))?;
            let paint = SkPaint::default();
            for (origin, run) in text {
                draw_plain_text(canvas, &self.fonts, run, *origin, &paint)?;
            }
            Ok(())
        })
    }
}
