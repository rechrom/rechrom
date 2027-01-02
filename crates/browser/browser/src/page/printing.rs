//! PrintRenderFrameHelper::PrintPageInternal (components/printing/renderer/
//! print_render_frame_helper.cc:2607-2646) and MetafileSkia::StartPage /
//! FinishPage (printing/metafile_skia.cc:132-193).

use super::Page;
use foundation::TransformMatrix;
use gfx::geometry::{Size, SizeF, ToRoundedSize};
use layout::result::PrintPageDescription;
use layout_style::style::page_orientation::PageOrientation;
use paint::artifact::{PaintRecordForCanvas, PaintRect};
use std::io;

const POINTS_PER_CSS_PIXEL: f64 = 72. / 96.;

/// A single logical page ready for a print destination, before imposition.
/// Both the physical bounds and the vector recording use points (1/72 inch).
/// The record holds its resources and is independent of the Page lifecycle.
#[derive(Clone)]
pub struct PrintedSheet {
    pub size_in_points: Size,
    pub record: cc_paint::PaintRecord,
}

impl Page {
    /// Record a zero-based page and apply its CSS `page-orientation` once.
    /// Use [Page::PrintPage] for the original CSS-pixel artifact.
    pub fn PrintSheet(&mut self, index: usize) -> io::Result<PrintedSheet> {
        // PrintPage first updates layout. A style change can replace the
        // selected page, change its size or remove it altogether.
        let artifact = self.PrintPage(index)?;
        let page = self
            .GetLayoutEngine()
            .Query()
            .Output()
            .and_then(|output| output.GetPageDescription(index))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing print page"))?;
        let (size_in_points, transform) = SheetTransform(page);
        if size_in_points.IsEmpty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "empty print surface",
            ));
        }
        let clip = PaintRect {
            x: 0.,
            y: 0.,
            width: f64::from(size_in_points.width()),
            height: f64::from(size_in_points.height()),
        };
        Ok(PrintedSheet {
            size_in_points,
            record: PaintRecordForCanvas(&artifact, clip, transform),
        })
    }
}

// Rotate around the rounded physical edge. CSS size and shrink-to-fit
// were already resolved by layout. In particular, applying target_scale
// again would shrink the page border and document content a second time.
fn SheetTransform(page: PrintPageDescription) -> (Size, TransformMatrix) {
    let scale = POINTS_PER_CSS_PIXEL;
    let mut size = ToRoundedSize(SizeF::new(
        (page.size.width.ToDouble() * scale) as f32,
        (page.size.height.ToDouble() * scale) as f32,
    ));
    let mut matrix = TransformMatrix::default();
    let m = &mut matrix.values;
    match page.orientation {
        PageOrientation::kUpright => {
            m[0] = scale;
            m[5] = scale;
        }
        PageOrientation::kRotateLeft => {
            size.Transpose();
            m[0] = 0.;
            m[1] = -scale;
            m[4] = scale;
            m[5] = 0.;
            m[13] = f64::from(size.height());
        }
        PageOrientation::kRotateRight => {
            size.Transpose();
            m[0] = 0.;
            m[1] = scale;
            m[4] = -scale;
            m[5] = 0.;
            m[12] = f64::from(size.width());
        }
    }
    (size, matrix)
}
