//! Whole-document N-up conversion after page layout and orientation.
//! printing/nup_parameters.cc:16-62 and pdf/pdfium/pdfium_print.cc:229-255,334-345.

use super::printing::POINTS_PER_CSS_PIXEL;
use foundation::TransformMatrix;
use gfx::geometry::{size_conversions::ToFlooredSize, Size, SizeF, ToEnclosedRect};
use layout::values::PrintParams;
use paint::artifact::PaintRect;
use std::io;

pub(super) struct NupParameters {
    pub paper: Size,
    columns: usize,
    rows: usize,
    fit: f32,
}

impl NupParameters {
    // Use the same grid and point conversion for admission and output.
    // chrome/browser/ui/webui/print_preview/print_preview_ui.cc:890-924.
    pub fn new(params: PrintParams) -> io::Result<Self> {
        let (columns, rows) = match params.pages_per_sheet {
            1 => (1, 1),
            2 => (2, 1),
            4 => (2, 2),
            6 => (3, 2),
            9 => (3, 3),
            16 => (4, 4),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "unsupported pages per sheet",
                ))
            }
        };

        // PrintPreviewUI floors the paper and encloses the printable
        // rectangle inwards in points. PageSetup::GetSymmetricalPrintableArea
        // (printing/page_setup.cc:108-125) keeps the larger opposing inset.
        let points = POINTS_PER_CSS_PIXEL as f32;
        let size = params.default_page_size;
        let paper = ToFlooredSize(SizeF::new(
            size.width as f32 * points,
            size.height as f32 * points,
        ));
        if params.pages_per_sheet == 1 {
            return Ok(Self {
                paper,
                columns,
                rows,
                fit: 1.,
            });
        }
        let mut area = params.printable_area;
        area.Scale(points, points);
        let rect = ToEnclosedRect(area);
        let w = paper.width();
        let h = paper.height();
        let usable_width = w - 2 * rect.x().max(w - rect.right());
        let usable_height = h - 2 * rect.y().max(h - rect.bottom());
        if usable_width <= 0 || usable_height <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "empty centered printable area",
            ));
        }
        // Both paper and printable rect transpose together. The whole
        // sheet fit is invariant under that transposition.
        let fit = (usable_width as f32 / w as f32).min(usable_height as f32 / h as f32);
        Ok(Self {
            paper,
            columns,
            rows,
            fit,
        })
    }

    /// One-up keeps the selected page's own size. For a whole-document
    /// conversion the first oriented source sets the grid on every sheet.
    pub fn WithSourceSize(mut self, first: Size) -> Self {
        if self.columns == 1 {
            self.paper = first;
            return self;
        }
        let landscape = first.width() > first.height();
        if landscape {
            std::mem::swap(&mut self.columns, &mut self.rows);
        }
        // Two and six pages require the opposite paper orientation.
        let paper_landscape = if self.columns == self.rows {
            landscape
        } else {
            !landscape
        };
        if paper_landscape != (self.paper.width() > self.paper.height()) {
            self.paper.Transpose();
        }
        self
    }

    /// PDFium core/fpdfapi/edit/cpdf_npagetooneexporter.cpp:88-128.
    /// In our top-left coordinates row zero already starts at the top.
    /// Compose the slot and printable-area fits outside the page turn.
    pub fn Place(&self, slot: usize, page: Size, transform: &mut TransformMatrix) -> PaintRect {
        let w = self.paper.width() as f32;
        let h = self.paper.height() as f32;
        let cell_width = w / self.columns as f32;
        let cell_height = h / self.rows as f32;
        let column = (slot % self.columns) as f32;
        let row = (slot / self.columns) as f32;
        let scale = (cell_width / page.width() as f32).min(cell_height / page.height() as f32);
        let width = page.width() as f32 * scale;
        let height = page.height() as f32 * scale;
        let x = column * cell_width + (cell_width - width) / 2.;
        let y = row * cell_height + (cell_height - height) / 2.;
        let clip = PaintRect {
            x: f64::from((w - w * self.fit) / 2. + x * self.fit),
            y: f64::from((h - h * self.fit) / 2. + y * self.fit),
            width: f64::from(width * self.fit),
            height: f64::from(height * self.fit),
        };
        let m = &mut transform.values;
        for i in [0, 1, 4, 5, 12, 13] {
            m[i] *= f64::from(scale) * f64::from(self.fit);
        }
        m[12] += clip.x;
        m[13] += clip.y;
        clip
    }
}
