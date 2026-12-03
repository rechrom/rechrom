#![allow(non_snake_case)]

//! TextDecorationPainter's pass protocol
//! (core/paint/text_decoration_painter.h:24-80,
//! core/paint/text_decoration_painter.cc:19-41,104-135,256-285).
//!
//! The text painter (BoxFragmentPainter::PaintText and PaintTextCombine, the
//! box family here) owns the glyph order and drives the protocol:
//! `Begin`, `PaintExceptLineThrough`, its glyphs, `PaintOnlyLineThrough`.
//! The decoration lines themselves belong to the inline painter family
//! (text_decoration_painter.rs there); the two line passes reach it through
//! the [`PainterRegistry`] (`paint_text_decoration_lines`), one fn-pointer
//! call per pass. The painter's state stays this one value on the caller's
//! stack, borrowed by the line pass.

use std::cell::RefCell;

use foundation::gfx;
use layout::result::line_relative_rect::LineRelativeRect;
use paint_artifact::{PaintPhase, PaintRect};

use crate::paint_context::PaintContext;
use crate::paint_object::{FragmentPaintOffset, PaintObject};
use crate::painter_registry::PainterRegistry;
use crate::svg_context_paints::SvgContextPaints;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Originating,
    Selection,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Step {
    Begin,
    Except,
    Only,
}

/// Paint-owned counterpart of Chromium's TextDecorationPainter. The caller
/// still owns text/glyph ordering; this object owns decoration pass selection
/// and hands the geometry and display-item recording of each pass to the
/// inline family's line painter.
pub struct TextDecorationPainter<'n, 'f, 'c, 'o> {
    pub node: PaintObject<'n, 'f>,
    pub context: &'c RefCell<PaintContext<'o>>,
    pub paint_phase: PaintPhase,
    pub phase: Phase,
    step: Step,
    pub selection_rect: Option<PaintRect>,
    pub clip_rect: Option<PaintRect>,
    pub privacy_preserving: bool,
    pub svg_context_paints: Option<&'c SvgContextPaints<'c>>,
    painters: &'o PainterRegistry,
}

impl<'n, 'f, 'c, 'o> TextDecorationPainter<'n, 'f, 'c, 'o> {
    // Source: third_party/blink/renderer/core/paint/text_decoration_painter.cc:19-37.
    pub fn new(
        node: PaintObject<'n, 'f>,
        context: &'c RefCell<PaintContext<'o>>,
        paint_phase: PaintPhase,
        selection_rect: Option<PaintRect>,
        privacy_preserving: bool,
    ) -> Self {
        let painters = context.borrow().Painters();
        Self {
            node,
            context,
            paint_phase,
            phase: Phase::Originating,
            step: Step::Begin,
            selection_rect,
            clip_rect: None,
            privacy_preserving,
            svg_context_paints: None,
            painters,
        }
    }

    pub fn SetSvgContextPaints(&mut self, paints: Option<&'c SvgContextPaints<'c>>) {
        self.svg_context_paints = paints;
    }

    // Source: text_decoration_painter.cc:104-110.
    pub fn ExpandRectForSVGDecorations(rect: &LineRelativeRect) -> gfx::RectF {
        let clip_rect = rect.ToRectF();
        gfx::RectF::new(
            gfx::PointF::new(clip_rect.x(), clip_rect.y() - clip_rect.height()),
            gfx::SizeF::new(clip_rect.width(), 3.0 * clip_rect.height()),
        )
    }

    // Source: text_decoration_painter.cc:113-135.
    pub fn Begin(&mut self, phase: Phase) {
        debug_assert_eq!(self.step, Step::Begin);
        self.phase = phase;
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        self.clip_rect = self.selection_rect.map(|rect| {
            if fragment.ViewSvgText().is_some() {
                let relative = LineRelativeRect::EnclosingRect(&gfx::RectF::new(
                    gfx::PointF::new(rect.x as f32, rect.y as f32),
                    gfx::SizeF::new(rect.width as f32, rect.height as f32),
                ));
                let expanded = Self::ExpandRectForSVGDecorations(&relative);
                PaintRect {
                    x: f64::from(expanded.x()),
                    y: f64::from(expanded.y()),
                    width: f64::from(expanded.width()),
                    height: f64::from(expanded.height()),
                }
            } else {
                // The text item's InkOverflowRect() (text_decoration_painter.cc
                // ClipIfNeeded), read live from the cursor; a detached fixture
                // keeps its stored rect.
                let (ink_top, ink_height) = match self.node.SourceCursor() {
                    Some(cursor) => {
                        let ink = cursor
                            .InkOverflowRect()
                            .expect("text fragment has source ink overflow");
                        (ink.offset.top.ToDouble(), ink.size.height.ToDouble())
                    }
                    None => {
                        let ink = fragment
                            .ViewInkOverflow()
                            .expect("text fragment has source ink overflow");
                        (ink.offset.y, ink.size.height)
                    }
                };
                PaintRect {
                    x: rect.x,
                    y: FragmentPaintOffset(self.node).y + ink_top,
                    width: rect.width,
                    height: ink_height,
                }
            }
        });
        self.step = Step::Except;
    }

    // Source: text_decoration_painter.cc:256-270. The caller deliberately
    // paints glyphs between this method and PaintOnlyLineThrough.
    pub fn PaintExceptLineThrough(&mut self) {
        debug_assert_eq!(self.step, Step::Except);
        (self.painters.paint_text_decoration_lines)(&*self, false);
        self.step = Step::Only;
    }

    // Source: text_decoration_painter.cc:273-285.
    pub fn PaintOnlyLineThrough(&mut self) {
        debug_assert_eq!(self.step, Step::Only);
        (self.painters.paint_text_decoration_lines)(&*self, true);
        self.step = Step::Begin;
    }
}

// Source: text_decoration_painter.cc:39-41. A painter may not be dropped
// halfway through the decoration/glyph/line-through protocol.
impl Drop for TextDecorationPainter<'_, '_, '_, '_> {
    fn drop(&mut self) {
        debug_assert_eq!(self.step, Step::Begin);
    }
}
