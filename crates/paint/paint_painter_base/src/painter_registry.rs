#![allow(non_snake_case)]

//! Each recording borrows its engine's painter instances through PaintContext.
//! Cross-family calls use one virtual dispatch. Within a family the translated
//! Blink painters call each other directly.
pub use crate::box_decoration_data::BoxDecorationData;
pub use crate::paint_context::PaintContext;
pub use crate::paint_info::PaintInfo;
pub use crate::paint_object::PaintObject;
pub use layout::values::{BackgroundBleedAvoidance, NodeKind};
pub use paint_artifact::display_item_id::DisplayItemIdType;
pub use paint_artifact::{PaintPhase, PaintRect};
use std::cell::RefCell;

// Kept: Blink Box paint family, supplied by paint_painter_box.
pub trait IBoxPainter: Send + Sync {
    /// BoxFragmentPainter::Paint through ScopedPaintState and ShouldPaint.
    fn PaintBoxFragment(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
    /// paint_box_fragment for an object whose ShouldPaint already passed.
    fn PaintBoxFragmentAdmitted(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
    /// BoxFragmentPainter::ShouldPaint of the object in the phase.
    fn ShouldPaintBoxFragment(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) -> bool;
    /// The object's own phase work before its children (PaintObject).
    fn PaintBoxFragmentBeforeChildren(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
    /// The object's own phase work after its children.
    fn PaintBoxFragmentAfterChildren(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
    /// Whether the object's FragmentItem children are not painted
    /// (MathML operators paint their own glyphs).
    fn SuppressesFragmentItemChildren(&self, node: PaintObject<'_, '_>) -> bool;
    /// The FragmentItem child cull test of PaintLineBoxes / PaintInlineItems.
    fn ChildIntersectsCullRect(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) -> bool;
    /// BoxFragmentPainter::PaintSVGOutline (svg_model_object_painter.cc:55-71).
    fn PaintSVGOutline(&self, node: PaintObject<'_, '_>, context: &RefCell<PaintContext<'_>>);
    /// ScrollableAreaPainter::PaintOverflowControls
    /// (scrollable_area_painter.cc).
    fn PaintOverflowControls(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
    /// BoxFragmentPainter::PaintBoxDecorationBackgroundWithRectImpl's CSS
    /// decoration sequence (box_fragment_painter.cc:1645-1743), as
    /// InlineBoxFragmentPainter::PaintBoxDecorationBackground
    /// (inline_box_fragment_painter.cc:152-214) delegates it.
    fn PaintBoxCSSDecoration(
        &self,
        node: PaintObject<'_, '_>,
        info: &PaintInfo<'_, '_>,
        decoration_data: &BoxDecorationData,
    );
    /// BoxPainter::RecordRegionCaptureData / RecordTrackedElementData
    /// (box_painter.cc:18-35, box_fragment_painter.cc:3032-3048), which
    /// BoxFragmentPainter::PaintLineBox publishes before LineBoxFragmentPainter
    /// tests for a ::first-line decoration (inline_box_fragment_painter.cc:223-275).
    fn RecordRegionCaptureAndTrackedElementData(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
    );
    /// BoxPainterBase::PaintNormalBoxShadow / PaintInsetBoxShadowWithBorderRect
    /// (box_painter_base.cc:168-568); the flag selects the inset pass.
    fn PaintBoxShadows(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
        phase: PaintPhase,
        inset: bool,
    );
    /// BoxPainterBase::PaintFillLayers (box_painter_base.cc:58-84,579-692,
    /// 1152-1561; box_fragment_painter.cc:1771-1803).
    fn PaintBoxBackground(
        &self,
        node: PaintObject<'_, '_>,
        info: &PaintInfo<'_, '_>,
        bleed_avoidance: BackgroundBleedAvoidance,
    );
    /// BoxPainterBase::PaintBorder (box_painter_base.cc:1745-1775;
    /// box_fragment_painter.cc:1721-1737).
    fn PaintBoxBorder(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
        phase: PaintPhase,
        bleed_avoidance: BackgroundBleedAvoidance,
    );
    /// BoxPainterBase::PaintMaskImages (box_painter_base.cc:1777-1795) with an
    /// optional mask reference rect (fieldset_painter.cc:153-166).
    fn PaintBoxMaskImages(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
        item_type: DisplayItemIdType,
        reference_rect: Option<PaintRect>,
    );
}

// Kept: Blink Inline paint family, supplied by paint_painter_inline.
pub trait IInlinePainter: Send + Sync {
    /// InlineBoxFragmentPainter::Paint (inline_box_fragment_painter.cc:61-94,
    /// 152-214), called by BoxFragmentPainter::PaintBoxItem
    /// (box_fragment_painter.cc) for an inline box item.
    fn PaintInlineBoxFragment(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
    /// LineBoxFragmentPainter::Paint (inline_box_fragment_painter.cc:223-275),
    /// called by BoxFragmentPainter::PaintLineBox (box_fragment_painter.cc).
    fn PaintLineBoxFragment(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
}

// Kept: Blink TextFragmentPainter and TextCombinePainter, supplied by paint_painter_text.
pub trait ITextPainter: Send + Sync {
    /// Text and generated text in foreground, mask, selection drag and text clip phases.
    fn PaintText(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
    /// Decorations and emphasis after the combined text's transform is restored.
    fn PaintTextCombine(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
    /// Paragraph backplates for an inline formatting context in forced colors.
    fn PaintBackplate(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
}

// Kept: Blink Table paint family, supplied by paint_painter_table.
pub trait ITablePainter: Send + Sync {
    /// TablePainter::PaintColumnBackgrounds.
    fn PaintTableColumnBackgrounds(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
    /// TablePainter::PaintCollapsedBorders.
    fn PaintTableCollapsedBorders(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
    /// TablePainter's decoration rect.
    fn TableDecorationRect(&self, node: PaintObject<'_, '_>) -> PaintRect;
}

// Kept: Blink SVG paint family, supplied by paint_painter_svg.
pub trait ISVGPainter: Send + Sync {
    /// ScopedSVGPaintState owns the SVG object's paint scope.
    fn OwnsPaintScopeForKind(&self, node: PaintObject<'_, '_>, kind: NodeKind) -> bool;
    /// ScopedSVGPaintState::ApplyEffects admits painting.
    fn ShouldPaintForKind(
        &self,
        node: PaintObject<'_, '_>,
        kind: NodeKind,
        info: &PaintInfo<'_, '_>,
    ) -> bool;
    /// The SVG object needs a property-bearing chunk for its reference filter.
    fn NeedsReferenceFilterChunkForKind(
        &self,
        node: PaintObject<'_, '_>,
        kind: NodeKind,
        info: &PaintInfo<'_, '_>,
    ) -> bool;
    /// ScopedSVGPaintState's mask/effect exit after the object's contents.
    fn FinishEffectsAfterContents(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
    );
    /// SVGContainerPainter's object kinds.
    fn IsContainerKind(&self, kind: NodeKind) -> bool;
    /// SVGContainerPainter::Paint's subtree admission.
    fn ShouldPaintContainerSubtree(&self, node: PaintObject<'_, '_>) -> bool;
    /// SVGContainerPainter's reference-filter chunk.
    fn ContainerNeedsReferenceFilterChunk(&self, node: PaintObject<'_, '_>) -> bool;
    /// SVGContainerPainter's outline after its effects.
    fn PaintContainerOutlineAfterEffects(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
    );
    /// SVGModelObjectPainter::PaintOutline.
    fn PaintModelObjectOutline(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
    );
    /// SVGRootPainter's subtree admission (svg_root_painter.cc:28-33).
    fn ShouldPaintRootSubtree(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) -> bool;
    /// SVGShapePainter::Paint.
    fn PaintShape(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
    /// SVGImagePainter::Paint (svg_image_painter.cc:40-92).
    fn PaintImage(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
}

// Kept: Blink Forms paint family, supplied by paint_painter_forms.
pub trait IFormsPainter: Send + Sync {
    /// ThemePainter::Paint (theme_painter.cc:94-207); true when the box
    /// still needs CSS background painting (and PaintBorderOnly), false when
    /// the theme painted the control.
    fn PaintTheme(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) -> bool;
    /// ThemePainter::PaintBorderOnly (theme_painter.cc:209-265); true when
    /// the box still needs CSS border painting.
    fn PaintThemeBorderOnly(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) -> bool;
    /// ThemePainter::PaintDecorations (theme_painter.cc:267-300), painted
    /// after the CSS background of a control the theme did not paint.
    fn PaintThemeDecorations(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) -> bool;
    /// FieldsetPainter's decoration rect.
    fn FieldsetDecorationRect(&self, node: PaintObject<'_, '_>) -> PaintRect;
    /// FieldsetPainter::PaintBoxDecorationBackground
    /// (fieldset_painter.cc:75-151), called by BoxFragmentPainter
    /// (box_fragment_painter.cc:1645-1743) for a fieldset.
    fn PaintFieldsetBoxDecorationBackground(
        &self,
        node: PaintObject<'_, '_>,
        info: &PaintInfo<'_, '_>,
        decoration_data: &BoxDecorationData,
    );
    /// FieldsetPainter::PaintMask (fieldset_painter.cc:153-166), called by
    /// BoxFragmentPainter::PaintMask (box_fragment_painter.cc:1343-1369).
    fn PaintFieldsetMask(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
        item_type: DisplayItemIdType,
    );
}

// Kept: Blink Replaced paint family, supplied by paint_painter_replaced.
pub trait IReplacedPainter: Send + Sync {
    /// HTMLCanvasPainter::PaintReplaced.
    fn PaintCanvasReplaced(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
    /// VideoPainter::PaintReplaced.
    fn PaintVideoReplaced(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
    /// FrameSetPainter::PaintBorders.
    fn PaintFrameSetBorders(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
}

// Kept: Blink MathML paint family, supplied by paint_painter_mathml.
pub trait IMathMLPainter: Send + Sync {
    /// MathMLPainter::Paint.
    fn PaintMathML(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>);
}

/// Construct once per engine. Default painters are zero-sized, so boxing one
/// requires no heap allocation. A custom painter can own state across documents.
#[derive(Default)]
pub struct PainterRegistry {
    pub box_painter: Option<Box<dyn IBoxPainter>>,
    pub inline: Option<Box<dyn IInlinePainter>>,
    pub text: Option<Box<dyn ITextPainter>>,
    pub table: Option<Box<dyn ITablePainter>>,
    pub svg: Option<Box<dyn ISVGPainter>>,
    pub forms: Option<Box<dyn IFormsPainter>>,
    pub replaced: Option<Box<dyn IReplacedPainter>>,
    pub mathml: Option<Box<dyn IMathMLPainter>>,
}

impl PainterRegistry {
    pub const UNREGISTERED: Self = Self {
        box_painter: None,
        inline: None,
        text: None,
        table: None,
        svg: None,
        forms: None,
        replaced: None,
        mathml: None,
    };
    #[inline]
    pub fn Box(&self) -> &dyn IBoxPainter {
        self.box_painter
            .as_deref()
            .expect("Box painter is not registered")
    }
    #[inline]
    pub fn Inline(&self) -> &dyn IInlinePainter {
        self.inline
            .as_deref()
            .expect("Inline painter is not registered")
    }
    #[inline]
    pub fn Text(&self) -> &dyn ITextPainter {
        self.text.as_deref().expect("Text painter is not registered")
    }
    #[inline]
    pub fn Table(&self) -> &dyn ITablePainter {
        self.table
            .as_deref()
            .expect("Table painter is not registered")
    }
    #[inline]
    pub fn SVG(&self) -> Option<&dyn ISVGPainter> {
        self.svg.as_deref()
    }
    #[inline]
    pub fn Forms(&self) -> &dyn IFormsPainter {
        self.forms
            .as_deref()
            .expect("Forms painter is not registered")
    }
    #[inline]
    pub fn Replaced(&self) -> &dyn IReplacedPainter {
        self.replaced
            .as_deref()
            .expect("Replaced painter is not registered")
    }
    #[inline]
    pub fn MathML(&self) -> &dyn IMathMLPainter {
        self.mathml
            .as_deref()
            .expect("MathML painter is not registered")
    }

    #[inline]
    pub fn OwnsSVGPaintScope(&self, object: PaintObject<'_, '_>, kind: NodeKind) -> bool {
        self.SVG()
            .is_some_and(|svg| svg.OwnsPaintScopeForKind(object, kind))
    }
}
/// A recording stays unbound until the facade supplies its registry.
pub static UNREGISTERED_PAINTERS: PainterRegistry = PainterRegistry::UNREGISTERED;
