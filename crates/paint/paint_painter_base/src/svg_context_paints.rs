// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Source paint_info.h:45-74; svg_object_painter.cc:104-138,141-202.
//! Context paints borrow the original object's live ComputedStyle and its
//! painted fragment, whose SVG resources supply the paint servers
//! (SVGContextPaints::ContextPaint holds the LayoutObject).
use std::ops::Deref;
use std::sync::Arc;

use crate::{paint_info::PaintInfo, PaintRect};
use layout::result::FragmentPaintData;
use paint_input_types::layout_input::TransformMatrix;
use paint_input_types::paint_input::SvgPaintServer;
use layout_style::style::{
    computed_style::ComputedStyle,
    svg_paint::{SVGPaint, SVGPaintType},
};

/// One `fill: url()` / `stroke: url()` paint server a painted object uses.
///
/// `Live` is the LayoutSVGResourcePaintServer's own shader for this client
/// (LayoutSVGResourcePaintServer::ApplyShader, reached through
/// `FragmentPaintData::SvgResources()`), shared by `Arc`. `Resolved` borrows
/// the document-resolved copy (`DocumentStyleResources()`), the fallback
/// while a resource class does not build its shader yet; LD round 2 removes
/// it.
#[derive(Clone)]
pub enum SvgPaintServerRef<'a> {
    Live(Arc<SvgPaintServer>),
    Resolved(&'a SvgPaintServer),
}
impl Deref for SvgPaintServerRef<'_> {
    type Target = SvgPaintServer;
    fn deref(&self) -> &SvgPaintServer {
        match self {
            Self::Live(server) => server,
            Self::Resolved(server) => server,
        }
    }
}
impl SvgPaintServerRef<'_> {
    /// The server as a shared owner: the live `Arc` itself, or one copy of
    /// the resolved fallback (the copy the fallback path always made).
    pub fn IntoShared(self) -> Arc<SvgPaintServer> {
        match self {
            Self::Live(server) => server,
            Self::Resolved(server) => Arc::new(server.clone()),
        }
    }
}

/// SVGObjectPainter::PreparePaint's paint-server lookup
/// (svg_object_painter.cc:141-202): `GetSVGResourceAsType<
/// LayoutSVGResourcePaintServer>(client, paint.Resource())` and its
/// `ApplyShader(client, object_bounding_box, ..., opacity)`. `fragment` is
/// the painted occurrence of the resource client, `style` its live style and
/// `reference_box` its object bounding box in local SVG coordinates. Falls
/// back to the document-resolved server while the resource class returns
/// None (phase LD round 1).
pub fn SvgPaintServerFor<'a>(
    fragment: &'a FragmentPaintData,
    style: &ComputedStyle,
    stroke: bool,
    reference_box: PaintRect,
) -> Option<SvgPaintServerRef<'a>> {
    let paint = if stroke {
        style.StrokePaint()
    } else {
        style.FillPaint()
    };
    // Only a `url()` paint names a resource (SVGObjectPainter::ResolvePaint).
    if !paint.HasUrl() {
        return None;
    }
    if let Some(resources) = fragment.SvgResources() {
        let rect = foundation::gfx::RectF::new(
            foundation::gfx::PointF::new(reference_box.x as f32, reference_box.y as f32),
            foundation::gfx::SizeF::new(reference_box.width as f32, reference_box.height as f32),
        );
        let live = if stroke {
            resources.StrokeShader(rect, style.StrokeOpacity())
        } else {
            resources.FillShader(rect, style.FillOpacity())
        };
        if let Some(live) = live {
            return Some(SvgPaintServerRef::Live(live));
        }
    }
    let servers = fragment.DocumentStyleResources();
    if stroke {
        servers.stroke_server
    } else {
        servers.fill_server
    }
    .map(SvgPaintServerRef::Resolved)
}

/// SVGContextPaints::ContextPaint (paint_info.h:45-74): the context object
/// and the paint (fill or stroke) it supplies.
#[derive(Clone, Copy)]
pub struct ContextPaint<'a> {
    pub style: &'a ComputedStyle,
    /// The context object's painted fragment (ContextPaint::object).
    pub fragment: &'a FragmentPaintData,
    pub stroke: bool,
    pub reference_box: PaintRect,
}
impl<'a> ContextPaint<'a> {
    pub fn paint(self) -> Option<&'a SVGPaint> {
        Some(if self.stroke {
            self.style.StrokePaint()
        } else {
            self.style.FillPaint()
        })
    }
    pub fn canonical(self) -> &'a ComputedStyle {
        self.style
    }
    /// The context object's `url()` paint server for this paint.
    pub fn server(self) -> Option<SvgPaintServerRef<'a>> {
        SvgPaintServerFor(self.fragment, self.style, self.stroke, self.reference_box)
    }
}
#[derive(Clone, Copy)]
pub struct SvgContextPaints<'a> {
    pub fill: ContextPaint<'a>,
    pub stroke: ContextPaint<'a>,
    pub transform: TransformMatrix,
}
impl<'a> SvgContextPaints<'a> {
    pub fn Resolve(
        style: &'a ComputedStyle,
        fragment: &'a FragmentPaintData,
        stroke: bool,
        reference_box: PaintRect,
        inherited: Option<&Self>,
    ) -> ContextPaint<'a> {
        let paint = if stroke {
            style.StrokePaint()
        } else {
            style.FillPaint()
        };
        match (paint.paint_type, inherited) {
            (SVGPaintType::kContextFill, Some(parent)) => parent.fill,
            (SVGPaintType::kContextStroke, Some(parent)) => parent.stroke,
            _ => ContextPaint {
                style,
                fragment,
                stroke,
                reference_box,
            },
        }
    }
    pub fn New(
        style: &'a ComputedStyle,
        fragment: &'a FragmentPaintData,
        reference_box: PaintRect,
        inherited: Option<&Self>,
        transform: TransformMatrix,
    ) -> Self {
        Self {
            fill: Self::Resolve(style, fragment, false, reference_box, inherited),
            stroke: Self::Resolve(style, fragment, true, reference_box, inherited),
            transform,
        }
    }
}

pub fn ContextFor<'a>(
    source: &ComputedStyle,
    stroke: bool,
    info: &PaintInfo<'a, '_>,
) -> Option<ContextPaint<'a>> {
    match (if stroke {
        source.StrokePaint()
    } else {
        source.FillPaint()
    })
    .paint_type
    {
        SVGPaintType::kContextFill => info.GetSvgContextPaints().map(|paints| paints.fill),
        SVGPaintType::kContextStroke => info.GetSvgContextPaints().map(|paints| paints.stroke),
        _ => None,
    }
}

#[derive(Default)]
pub struct ResolvedContextPaint {
    pub color: Option<paint_input_types::layout_input_types::Color>,
    pub server: Option<paint_input_types::paint_input::SvgPaintServer>,
    pub reference_box: PaintRect,
    pub transform: TransformMatrix,
}
// PreparePaint retains the child's opacity/currentColor/visited behavior while
// applying the original context object's paint and paint-server coordinates.
pub fn ResolveFor(
    child: &ComputedStyle,
    stroke: bool,
    info: &PaintInfo<'_, '_>,
) -> Option<ResolvedContextPaint> {
    let initial = if stroke {
        child.StrokePaint()
    } else {
        child.FillPaint()
    };
    if !matches!(
        initial.paint_type,
        SVGPaintType::kContextFill | SVGPaintType::kContextStroke
    ) {
        return None;
    }
    let Some(context) = ContextFor(child, stroke, info) else {
        return Some(Default::default());
    };
    let Some(paint) = context.paint() else {
        return Some(Default::default());
    };
    let alpha = if stroke {
        child.StrokeOpacity()
    } else {
        child.FillOpacity()
    };
    let color = paint.HasColor().then(|| {
        let resolved = if initial.paint_type == SVGPaintType::kContextFill {
            child.VisitedDependentContextFill(paint, context.canonical())
        } else {
            child.VisitedDependentContextStroke(paint, context.canonical())
        };
        let (red, green, blue) = resolved.ToSRGB();
        paint_input_types::layout_input_types::Color {
            red,
            green,
            blue,
            alpha: resolved.Alpha() * alpha,
        }
    });
    // The context object's server, cloned to carry the child's paint
    // opacity (PreparePaint).
    let mut server = context.server().map(|server| (*server).clone());
    if let Some(server) = &mut server {
        let shader_alpha = (alpha * 255.).round() / 255.;
        if let Some(stops) = &server.svg_context_stops {
            server.stops = stops.as_ref().clone();
            for stop in &mut server.stops {
                stop.color.alpha *= shader_alpha;
                stop.source_components[3] *= shader_alpha;
            }
        } else if server.pattern.is_none() {
            std::panic::panic_any(foundation::UnsupportedLayout::new(
                "SVG context gradient requires its original raw stop owner",
            ));
        }
        if let Some(pattern) = &mut server.pattern {
            std::sync::Arc::make_mut(pattern).opacity = shader_alpha;
        }
    }
    Some(ResolvedContextPaint {
        color,
        server,
        reference_box: context.reference_box,
        transform: info.GetSvgContextPaints().expect("context owner").transform,
    })
}

pub fn ResolveShader(
    paint: &ResolvedContextPaint,
    resources: Option<&paint_input_types::PaintResources>,
    privacy_preserving: bool,
) -> Option<paint_input_types::paint_input::SvgPaintServer> {
    let server = paint.server.as_ref()?;
    let rect = paint.reference_box;
    let mut shader = crate::paint_shader_resolver::ResolvePaintShaderForBounds(
        server,
        resources,
        Default::default(),
        paint_input_types::layout_input::Offset {
            x: rect.x,
            y: rect.y,
        },
        Some(paint_input_types::layout_input::Size {
            width: rect.width,
            height: rect.height,
        }),
    );
    let inverse = crate::geometry_mapper::InvertTransform(&paint.transform).unwrap_or_default();
    shader.transform = crate::geometry_mapper::MultiplyTransforms(&inverse, &shader.transform);
    crate::paint_shader_resolver::PrivacyPreservingPaintServer(&shader, privacy_preserving)
}
