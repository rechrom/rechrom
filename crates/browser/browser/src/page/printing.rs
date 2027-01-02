//! PrintRenderFrameHelper::PrintPageInternal (components/printing/renderer/
//! print_render_frame_helper.cc:2607-2646) and MetafileSkia::StartPage /
//! FinishPage (printing/metafile_skia.cc:132-193).

use super::{local_frame::LocalFramePaint, nup::NupParameters, Page};
use foundation::TransformMatrix;
use gfx::geometry::{Size, SizeF, ToRoundedSize};
use layout::result::PrintPageDescription;
use layout::{lifecycle::LayoutUpdateKind, values::PrintParams};
use layout_style::style::page_orientation::PageOrientation;
use paint::artifact::{CanvasRecordBuilder, PaintArtifact};
use std::io;
use std::sync::Arc;

pub(super) const POINTS_PER_CSS_PIXEL: f64 = 72. / 96.;

/// One physical output sheet, including all of its logical pages.
/// Both the physical bounds and the vector recording use points (1/72 inch).
/// The record holds its resources and is independent of the Page lifecycle.
#[derive(Clone)]
pub struct PrintedSheet {
    pub size_in_points: Size,
    pub record: cc_paint::PaintRecord,
}

impl Page {
    fn UpdatePrintLayout(&mut self) -> io::Result<PrintParams> {
        let params = self
            .state
            .MainFrame()
            .View()
            .print_params
            .get()
            .filter(|_| self.HasPaint())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::Unsupported,
                    "printing requires a paginated Page with Paint",
                )
            })?;
        self.UpdateLayout(LayoutUpdateKind::Paint)?;
        Ok(params)
    }

    fn RecordPrintPage(
        &self,
        frames: &[LocalFramePaint],
        index: usize,
    ) -> io::Result<Arc<PaintArtifact>> {
        self.state
            .UpdatePaintWithChildFrames(frames, paint::Until::PrintPage(index))
            .printed_page
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "print page outside document")
            })
    }

    /// Record a zero-based logical page in CSS pixels before orientation
    /// and imposition. Blink core/frame/local_frame_view.cc:4303-4325.
    pub fn PrintPage(&mut self, index: usize) -> io::Result<Arc<PaintArtifact>> {
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        self.UpdatePrintLayout()?;
        let frames = self.state.PrepareFramesForPaint()?;
        self.RecordPrintPage(&frames, index)
    }

    fn PrintPageCount(&self) -> usize {
        self.GetLayoutEngine()
            .Query()
            .Output()
            .map_or(0, |output| output.PageCount())
    }

    /// Number of physical sheets for the current document, including a
    /// partially filled final sheet. Update dirty layout without recording.
    pub fn PrintSheetCount(&mut self) -> io::Result<usize> {
        let params = self.UpdatePrintLayout()?;
        Ok(self
            .PrintPageCount()
            .div_ceil(params.pages_per_sheet as usize))
    }

    fn PrintPageTransform(&self, index: usize) -> io::Result<(Size, TransformMatrix)> {
        self.GetLayoutEngine()
            .Query()
            .Output()
            .and_then(|output| output.GetPageDescription(index))
            .map(SheetTransform)
            .filter(|(size, _)| !size.IsEmpty())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "missing or empty print page")
            })
    }

    /// Record a zero-based physical sheet. As in Chromium's whole-document
    /// conversion, the first oriented page determines the grid for all sheets.
    /// Only logical pages on the requested sheet are painted.
    pub fn PrintSheet(&mut self, index: usize) -> io::Result<PrintedSheet> {
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        let params = self.UpdatePrintLayout()?;
        let count = self.PrintPageCount();
        let per_sheet = params.pages_per_sheet as usize;
        if index >= count.div_ceil(per_sheet) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "print sheet outside document",
            ));
        }
        let start = index * per_sheet;
        let (size, mut transform) = self.PrintPageTransform(start)?;
        let first = if per_sheet == 1 || start == 0 {
            size
        } else {
            self.PrintPageTransform(0)?.0
        };
        let grid = NupParameters::new(params)?.WithSourceSize(first);
        let frames = self.state.PrepareFramesForPaint()?;
        let clip = grid.Place(0, size, &mut transform);
        let mut canvas =
            CanvasRecordBuilder::new(&self.RecordPrintPage(&frames, start)?, clip, transform);
        for slot in 1..per_sheet.min(count - start) {
            let (size, mut transform) = self.PrintPageTransform(start + slot)?;
            let clip = grid.Place(slot, size, &mut transform);
            let artifact = self.RecordPrintPage(&frames, start + slot)?;
            if !canvas.Draw(artifact, clip, transform) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "print resources changed between pages",
                ));
            }
        }
        Ok(PrintedSheet {
            size_in_points: grid.paper,
            record: canvas.Finish(),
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
