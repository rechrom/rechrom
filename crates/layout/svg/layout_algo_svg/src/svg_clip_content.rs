//! The clip content and mask paint record a LayoutSVGResourceClipper /
//! LayoutSVGResourceMasker builds from its own children.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/layout/svg/layout_svg_resource_clipper.cc:42-110 (ClipStrategy,
//! DetermineClipStrategy, ContributesToClip, PathFromElement), 131-176
//! (AsPath), 178-213 (CreatePaintRecord), 215-228 (CalculateLocalClipBounds);
//! core/layout/svg/layout_svg_resource_masker.cc:47-73 (CreatePaintRecord,
//! SVGObjectPainter::PaintResourceSubtree over each child LayoutObject).
//!
//! Each resource walks `Traversal<SVGElement>::ChildrenOf(*GetElement())`,
//! reads every child's `GetLayoutObject()->StyleRef()` and the live Element's
//! attributes in place, and builds the `paint_input_types` display payload
//! (`SvgClipPathGraph`, `SvgMaskGraph`) once; the resource caches it and
//! shares it with every client by `Arc` (cached_paint_record_). The payload
//! plays the role of Chromium's PaintRecord / clip Path: lengths with a
//! percentage part stay unresolved until PrePaint knows the reference
//! viewport. Ported from the document-wide builders this replaces
//! (dom layout_mapping/svg_clip_path_graph.rs, style svg_paint_server.rs
//! ResolveMaskDefinition), which round 2 deletes.
#![allow(non_snake_case)]

use layout_base::internal::layout_object::{LayoutObject, LayoutObjectFromNode};
use layout_style::style::computed_style::ComputedStyle;
use paint_input_types::layout_input::{
    Offset, PaintPathCommand, SvgShapeData, SvgShapeGeometry, TransformMatrix,
};
use paint_input_types::paint_input::{
    PaintMaskMode, SvgClipGeometry, SvgClipLength, SvgClipPathChild, SvgClipPathGraph,
    SvgClipPathUnits, SvgClipText, SvgClipTextAnchor, SvgClipTextPath, SvgClipTransform,
    SvgClipTransformStep, SvgMarkerPrimitive, SvgMaskGraph, SvgMaskUnits, SvgPatternCommand,
};

type LiveNode<'a> = layout_base::internal::layout_input::LiveNode<'a>;

// One content element as the resource reads it: the live Element for its
// attributes and the ComputedStyle its LayoutObject holds
// (`layout_object->StyleRef()`). An element the LayoutTreeBuilder left
// without a LayoutObject but with a stored ComputedStyle (a use instance
// element) reads that same owner.
#[derive(Clone, Copy)]
struct ContentElement<'a> {
    node: LiveNode<'a>,
    style: &'a ComputedStyle,
}

impl<'a> ContentElement<'a> {
    fn of(node: LiveNode<'a>) -> Option<Self> {
        if !node.IsElementNode() {
            return None;
        }
        Some(Self {
            node,
            style: StyleOf(node)?,
        })
    }
    fn tag(self) -> &'a str {
        self.node.LocalName()
    }
    fn attr(self, name: &str) -> Option<&'a str> {
        self.node.FastGetAttribute(name)
    }
}

/// `element.GetLayoutObject()->StyleRef()`, else the Element's stored
/// ComputedStyle.
fn StyleOf(node: LiveNode<'_>) -> Option<&ComputedStyle> {
    if let Some(object) = unsafe { LayoutObjectFromNode(node).as_ref() } {
        let style: &ComputedStyle = object.StyleRef();
        return Some(unsafe { &*(style as *const ComputedStyle) });
    }
    node.GetComputedStyle()
}

/// `Traversal<SVGElement>::ChildrenOf(element)`.
fn SVGElementChildren(element: LiveNode<'_>) -> impl Iterator<Item = LiveNode<'_>> {
    std::iter::successors(element.firstChild(), |node| node.nextSibling())
        .filter(|node| node.IsSVGElement())
}

// ---------------------------------------------------------------------------
// Attribute values (SVGAnimatedLength / SVGNumberList current values).

fn numbers(value: &str) -> Result<Vec<f64>, String> {
    value
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|part| !part.is_empty())
        .map(|part| {
            part.parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
                .ok_or_else(|| "invalid SVG clip number list".to_owned())
        })
        .collect()
}

fn svg_length(element: ContentElement<'_>, name: &str, default: f64) -> Result<SvgClipLength, String> {
    let Some(raw) = element.attr(name) else {
        return Ok(SvgClipLength {
            value: default,
            percentage: 0.0,
        });
    };
    let raw = raw.trim();
    let (number, percentage) = if let Some(value) = raw.strip_suffix('%') {
        (value, true)
    } else if let Some(value) = raw.strip_suffix("px") {
        (value, false)
    } else {
        (raw, false)
    };
    let value = number
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| format!("unsupported SVG clip length {name}"))?;
    Ok(if percentage {
        SvgClipLength {
            value: 0.0,
            percentage: value / 100.0,
        }
    } else {
        SvgClipLength {
            value,
            percentage: 0.0,
        }
    })
}

fn svg_length_token(raw: &str) -> Result<SvgClipLength, String> {
    let raw = raw.trim();
    let (number, percentage) = raw.strip_suffix('%').map_or((raw, false), |v| (v, true));
    let value = number
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| "invalid SVG clip points list".to_owned())?;
    Ok(if percentage {
        SvgClipLength {
            value: 0.0,
            percentage: value / 100.0,
        }
    } else {
        SvgClipLength {
            value,
            percentage: 0.0,
        }
    })
}

fn length_list(element: ContentElement<'_>, name: &str) -> Result<Vec<SvgClipLength>, String> {
    element
        .attr(name)
        .unwrap_or("")
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|token| !token.is_empty())
        .map(svg_length_token)
        .collect()
}

fn number_list(element: ContentElement<'_>, name: &str) -> Result<Vec<f64>, String> {
    numbers(element.attr(name).unwrap_or(""))
}

// SVGLengthConversionData consumes canonical computed lengths. Preserve the
// unresolved linear percentage part until Paint knows the reference viewport;
// fixed lengths carry effective zoom, while SVG user units do not.
fn clip_length(value: &foundation::Length, zoom: f32) -> Result<SvgClipLength, String> {
    if value.IsAuto() {
        return Ok(SvgClipLength::default());
    }
    let pair = if value.IsFixed() || value.IsPercent() {
        value.GetPixelsAndPercent()
    } else if value.IsCalculated() && !value.GetCalculationValue().IsExpression() {
        value.GetCalculationValue().GetPixelsAndPercent()
    } else {
        return Err("unsupported computed SVG clip geometry length".into());
    };
    let length = SvgClipLength {
        value: if pair.has_explicit_pixels {
            f64::from(pair.pixels) / f64::from(zoom)
        } else {
            0.0
        },
        percentage: if pair.has_explicit_percent {
            f64::from(pair.percent) / 100.0
        } else {
            0.0
        },
    };
    if !length.value.is_finite() || !length.percentage.is_finite() {
        return Err("non-finite computed SVG clip geometry length".into());
    }
    Ok(length)
}

/// The rect / circle / ellipse geometry properties of the ComputedStyle
/// (SVGGeometryElement::ToClipPath reads them through the LayoutObject's
/// style; SVG2 makes them CSS geometry properties).
fn computed_shape_geometry(
    tag: &str,
    style: &ComputedStyle,
) -> Result<Option<SvgClipGeometry>, String> {
    let zoom = style.EffectiveZoom().max(f32::MIN_POSITIVE);
    let length = |value: &foundation::Length| clip_length(value, zoom);
    Ok(match tag {
        "circle" => Some(SvgClipGeometry::kCircle {
            cx: length(style.Cx())?,
            cy: length(style.Cy())?,
            r: length(style.R())?,
        }),
        "ellipse" => Some(SvgClipGeometry::kEllipse {
            cx: length(style.Cx())?,
            cy: length(style.Cy())?,
            rx: length(if style.Rx().IsAuto() {
                style.Ry()
            } else {
                style.Rx()
            })?,
            ry: length(if style.Ry().IsAuto() {
                style.Rx()
            } else {
                style.Ry()
            })?,
        }),
        "rect" => Some(SvgClipGeometry::kRect {
            x: length(style.X())?,
            y: length(style.Y())?,
            width: length(style.Width())?,
            height: length(style.Height())?,
            rx: (!style.Rx().IsAuto())
                .then(|| length(style.Rx()))
                .transpose()?,
            ry: (!style.Ry().IsAuto())
                .then(|| length(style.Ry()))
                .transpose()?,
        }),
        _ => None,
    })
}

/// The polygon / polyline / line geometry of the live Element.
fn attribute_shape_geometry(element: ContentElement<'_>) -> Result<Option<SvgClipGeometry>, String> {
    Ok(match element.tag() {
        "polygon" | "polyline" => {
            let tokens = element
                .attr("points")
                .unwrap_or("")
                .split(|c: char| c.is_ascii_whitespace() || c == ',')
                .filter(|part| !part.is_empty())
                .map(svg_length_token)
                .collect::<Result<Vec<_>, _>>()?;
            if tokens.len() % 2 != 0 {
                return Err("invalid SVG clip points list".into());
            }
            Some(SvgClipGeometry::kPolygon {
                points: tokens.chunks_exact(2).map(|p| (p[0], p[1])).collect(),
                close: element.tag() == "polygon",
            })
        }
        "line" => Some(SvgClipGeometry::kLine {
            x1: svg_length(element, "x1", 0.0)?,
            y1: svg_length(element, "y1", 0.0)?,
            x2: svg_length(element, "x2", 0.0)?,
            y2: svg_length(element, "y2", 0.0)?,
        }),
        _ => None,
    })
}

/// SVGPathElement's path (the same SVGShapeData projection the
/// LayoutSVGShape is built from).
fn path_commands(element: ContentElement<'_>) -> Vec<PaintPathCommand> {
    element
        .node
        .SVGShapeData()
        .filter(|shape| shape.geometry == SvgShapeGeometry::kPath)
        .map(|shape| shape.path)
        .unwrap_or_default()
}

fn multiply(a: SvgClipTransform, b: SvgClipTransform) -> SvgClipTransform {
    let [a0, a1, a2, a3, a4, a5] = a.values;
    let [b0, b1, b2, b3, b4, b5] = b.values;
    SvgClipTransform {
        values: [
            a0 * b0 + a2 * b1,
            a1 * b0 + a3 * b1,
            a0 * b2 + a2 * b3,
            a1 * b2 + a3 * b3,
            a0 * b4 + a2 * b5 + a4,
            a1 * b4 + a3 * b5 + a5,
        ],
        percentages: [
            a0 * b.percentages[0] + a2 * b.percentages[2] + a.percentages[0],
            a0 * b.percentages[1] + a2 * b.percentages[3] + a.percentages[1],
            a1 * b.percentages[0] + a3 * b.percentages[2] + a.percentages[2],
            a1 * b.percentages[1] + a3 * b.percentages[3] + a.percentages[3],
        ],
    }
}

/// SVGElement::CalculateTransform over the ComputedStyle transform
/// (layout_svg_resource_clipper.cc:237-248): the style declaration wins over
/// the presentation attribute through the cascade. Percentage translation
/// stays a factor of the reference box.
fn computed_css_transform(style: &ComputedStyle) -> Result<SvgClipTransform, String> {
    use layout_style::style::style_transform::{
        ApplyIndependentTransformProperties, ApplyMotionPath, ApplyTransformOperations,
        ApplyTransformOrigin,
    };
    let zoom = style.EffectiveZoom().max(f32::MIN_POSITIVE);
    let apply = |width: f32, height: f32| {
        let mut matrix = gfx::Transform::default();
        let reference = gfx::RectF::new(
            gfx::PointF::new(0.0, 0.0),
            gfx::SizeF::new(width * zoom, height * zoom),
        );
        style.ApplyTransformRectF::<()>(
            &mut matrix,
            None,
            &reference,
            ApplyTransformOperations::kIncludeTransformOperations,
            ApplyTransformOrigin::kIncludeTransformOrigin,
            ApplyMotionPath::kExcludeMotionPath,
            ApplyIndependentTransformProperties::kIncludeIndependentTransformProperties,
        );
        // TransformHelper computes against the zoomed reference box, then
        // removes effective zoom to publish SVG user-space geometry.
        if zoom != 1.0 {
            matrix.Zoom(1.0 / zoom);
        }
        matrix.GetColMajor()
    };
    let zero = apply(0.0, 0.0);
    let width = apply(1.0, 0.0);
    let height = apply(0.0, 1.0);
    for index in [0, 1, 4, 5] {
        if (zero[index] - width[index]).abs() > 1e-9 || (zero[index] - height[index]).abs() > 1e-9 {
            return Err("non-affine percentage CSS transform on SVG clip content".into());
        }
    }
    let transform = SvgClipTransform {
        values: [zero[0], zero[1], zero[4], zero[5], zero[12], zero[13]],
        percentages: [
            width[12] - zero[12],
            height[12] - zero[12],
            width[13] - zero[13],
            height[13] - zero[13],
        ],
    };
    if transform
        .values
        .iter()
        .chain(&transform.percentages)
        .any(|value| !value.is_finite())
    {
        return Err("invalid SVG clip number list".into());
    }
    Ok(transform)
}

// ---------------------------------------------------------------------------
// LayoutSVGResourceClipper content.

fn normalize_svg_text(text: &str, preserve: bool) -> String {
    if preserve {
        text.to_owned()
    } else {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

/// SVGTextPathElement's referenced <path>, resolved live in the element's
/// SVGResourceScope, mapped by that path's own transform.
fn text_path(element: ContentElement<'_>) -> Result<Option<SvgClipTextPath>, String> {
    if element.tag() != "textPath" {
        return Ok(None);
    }
    let href = element
        .attr("href")
        .or_else(|| element.attr("xlink:href"))
        .ok_or_else(|| "SVG clip textPath missing href".to_owned())?;
    let id = href
        .strip_prefix('#')
        .ok_or_else(|| "external SVG clip textPath IRI".to_owned())?;
    // SVGTextPathElement::BuildPendingResource (svg_text_path_element.cc):
    // ObserveTarget for the id and AddReferenceTo the target, so a change
    // to the path or to which element has the id reaches this clipPath.
    let document = element.node.GetDocument();
    let scope = element.node.SVGResourceScope();
    document.ObserveSVGResourceTarget(element.node.Id(), scope, id);
    let target = element
        .node
        .SVGResourceTarget(scope, id)
        .ok_or_else(|| "missing SVG clip textPath target".to_owned())?;
    document.AddSVGReference(element.node.Id(), target.Id());
    if !target.IsSVGElement() || target.LocalName() != "path" {
        return Err("SVG clip textPath target is not a path".into());
    }
    let geometry = element
        .node
        .SVGTextPathLayoutPath()
        .ok_or_else(|| "invalid SVG clip textPath data".to_owned())?;
    let matrix = match StyleOf(target) {
        Some(style) => computed_css_transform(style)?,
        None => SvgClipTransform::default(),
    };
    let points = geometry
        .points
        .into_iter()
        .map(|point| Offset {
            x: matrix.values[0] * point.x + matrix.values[2] * point.y + matrix.values[4],
            y: matrix.values[1] * point.x + matrix.values[3] * point.y + matrix.values[5],
        })
        .collect::<Vec<_>>();
    if points.len() < 2 {
        return Err("empty SVG clip textPath geometry".into());
    }
    Ok(Some(SvgClipTextPath {
        points,
        start_offset: svg_length(element, "startOffset", 0.0)?,
        reverse_direction: element.attr("side") == Some("right"),
    }))
}

/// LayoutSVGText / SVGTextLayoutAlgorithm inputs of a text content element:
/// its StyleRef() FontDescription, spacing, direction, locale and
/// text-anchor. Lengths leave the effective zoom out, as SVG user units do.
fn text_semantics(element: ContentElement<'_>, text: String) -> Result<SvgClipText, String> {
    let style = element.style;
    let finite = |value: f64, default: f64| {
        Some(value)
            .filter(|value| value.is_finite())
            .unwrap_or(default)
    };
    let zoom = style.EffectiveZoom().max(f32::MIN_POSITIVE);
    let font = style.GetFontDescription();
    let mut font_families = Vec::new();
    // FontFamily is a linked list (font_family.h:39-95).
    let mut family = Some(font.Family());
    while let Some(current) = family {
        let name = current.FamilyName().Utf8();
        if !name.is_empty() {
            font_families.push(name);
        }
        family = unsafe { current.Next().as_ref() };
    }
    Ok(SvgClipText {
        text,
        x: length_list(element, "x")?,
        y: length_list(element, "y")?,
        dx: length_list(element, "dx")?,
        dy: length_list(element, "dy")?,
        rotate: number_list(element, "rotate")?,
        font_families,
        font_size: finite(f64::from(style.ComputedFontSize() / zoom), 16.0),
        font_weight: finite(f64::from(font.Weight().ToFloat()), 400.0),
        italic: font.Style().ToFloat() != 0.0,
        letter_spacing: finite(f64::from(style.LetterSpacing() / zoom), 0.0),
        word_spacing: finite(f64::from(style.WordSpacing() / zoom), 0.0),
        rtl: !style.IsLeftToRightDirection(),
        language: style.Locale().Utf8(),
        anchor: match style.TextAnchor() {
            style_values::ETextAnchor::kStart => SvgClipTextAnchor::kStart,
            style_values::ETextAnchor::kMiddle => SvgClipTextAnchor::kMiddle,
            style_values::ETextAnchor::kEnd => SvgClipTextAnchor::kEnd,
        },
        text_path: text_path(element)?,
    })
}

/// SVGUseElement::VisibleTargetGraphicsElementForClipping
/// (layout_svg_resource_clipper.cc:76-95): the instance root after the use
/// element's own href precedence and instance cascade.
fn use_instance_root(element: ContentElement<'_>) -> Result<Option<LiveNode<'_>>, String> {
    use layout_base::internal::layout_input::SVGUseInstanceStatus as Status;
    match element.node.SVGUseInstanceStatus() {
        Some(
            Status::Ready
            | Status::MissingTarget
            | Status::DisallowedTarget
            | Status::CyclicReference
            | Status::ExternalDocumentNotLoaded,
        ) => {
            let document = element.node.GetDocument();
            Ok(document
                .SVGUseInstanceRoot(element.node.Index())
                .map(|index| document.LiveNodeAt(index)))
        }
        Some(status) => Err(format!("unsupported SVG clip use instance: {status:?}")),
        None => Err("SVG clip use instance lifecycle was not updated".into()),
    }
}

/// One clip child and its descendants (DetermineClipStrategy + AsPath /
/// CreatePaintRecord, layout_svg_resource_clipper.cc:54-110,131-213).
fn collect_child(
    element: ContentElement<'_>,
    stack: &mut Vec<usize>,
    prefix: Vec<SvgClipTransformStep>,
    output: &mut Vec<SvgClipPathChild>,
) -> Result<(), String> {
    let index = element.node.Index();
    if stack.contains(&index) {
        return Err("recursive SVG clipPath use".into());
    }
    if !element.node.IsSVGElement() {
        return Err("SVG clip reference targets a non-SVG element".into());
    }
    let style = element.style;
    if style.Display() == style_values::EDisplay::kNone {
        return Ok(());
    }
    // ModifyStrategyForClipPath: clipped clip content falls back to masking,
    // which the payload does not carry yet.
    if style.ClipPath().is_some() {
        return Err("nested clip-path on clip content is unsupported".into());
    }
    stack.push(index);
    let result = (|| {
        let mut combined = prefix;
        combined.push(SvgClipTransformStep::kMatrix(computed_css_transform(style)?));
        // clip-rule and visibility are inherited properties: each element's
        // own StyleRef() already carries its ancestors' values.
        let even_odd = style.ClipRule() == foundation::WindRule::RULE_EVENODD;
        let visible = style.Visibility() == style_values::EVisibility::kVisible;
        match element.tag() {
            "use" => {
                let Some(target) = use_instance_root(element)? else {
                    return Ok(());
                };
                let Some(target) = ContentElement::of(target) else {
                    return Ok(());
                };
                if !target.node.IsSVGElement()
                    || !matches!(
                        target.tag(),
                        "path" | "rect" | "circle" | "ellipse" | "polygon" | "polyline" | "text"
                    )
                {
                    return Ok(());
                }
                // SVGUseElement x/y are CSS geometry properties.
                let zoom = style.EffectiveZoom().max(f32::MIN_POSITIVE);
                let (use_x, use_y) = (clip_length(style.X(), zoom)?, clip_length(style.Y(), zoom)?);
                let mut translated = combined;
                translated.push(SvgClipTransformStep::kMatrix(SvgClipTransform {
                    values: [1.0, 0.0, 0.0, 1.0, use_x.value, use_y.value],
                    percentages: [use_x.percentage, 0.0, 0.0, use_y.percentage],
                }));
                collect_child(target, stack, translated, output)
            }
            // DetermineClipStrategy admits only direct shapes/text and the
            // restricted <use> targets, not group descendants.
            "g" | "a" | "symbol" | "svg" => Ok(()),
            "text" | "tspan" | "textPath" => {
                let preserve = element.attr("xml:space") == Some("preserve");
                let mut child = element.node.firstChild();
                while let Some(node) = child {
                    child = node.nextSibling();
                    if node.IsTextNode() {
                        let text = normalize_svg_text(node.data(), preserve);
                        if visible && !text.is_empty() {
                            output.push(SvgClipPathChild {
                                commands: Vec::new(),
                                geometry: None,
                                text: Some(text_semantics(element, text)?),
                                even_odd: false,
                                transforms: combined.clone(),
                            });
                        }
                    } else if let Some(content) = ContentElement::of(node) {
                        collect_child(content, stack, combined.clone(), output)?;
                    }
                }
                Ok(())
            }
            tag => {
                // SVGGeometryElement::ToClipPath.
                let geometry = match tag {
                    "rect" | "circle" | "ellipse" => computed_shape_geometry(tag, style)?,
                    "polygon" | "polyline" | "line" => attribute_shape_geometry(element)?,
                    "path" => None,
                    other => return Err(format!("unsupported SVG clip child {other}")),
                };
                let commands = if geometry.is_some() {
                    Vec::new()
                } else {
                    path_commands(element)
                };
                if visible && (!commands.is_empty() || geometry.is_some()) {
                    output.push(SvgClipPathChild {
                        commands,
                        geometry,
                        text: None,
                        even_odd,
                        transforms: combined,
                    });
                }
                Ok(())
            }
        }
    })();
    stack.pop();
    result
}

/// The content of `clipper` (a LayoutSVGResourceClipper) for its
/// SVGClipPathElement: clipPathUnits, the element transform and each
/// contributing child, in child order.
pub(crate) fn BuildClipContent(clipper: &LayoutObject) -> SvgClipPathGraph {
    let _trace = browser_tracing::span("layout", "layout_algo_svg.BuildClipContent");
    let element = clipper
        .GetNode()
        .expect("LayoutSVGResourceClipper requires its SVGClipPathElement");
    let style = clipper.StyleRef();
    let (transform, transform_error) = match computed_css_transform(style) {
        Ok(value) => (value, None),
        Err(error) => (SvgClipTransform::default(), Some(error)),
    };
    let mut graph = SvgClipPathGraph {
        id: element.FastGetAttribute("id").unwrap_or("").to_owned(),
        units: if element.FastGetAttribute("clipPathUnits") == Some("objectBoundingBox") {
            SvgClipPathUnits::kObjectBoundingBox
        } else {
            SvgClipPathUnits::kUserSpaceOnUse
        },
        transform,
        children: Vec::new(),
        unsupported: transform_error.or_else(|| {
            style
                .ClipPath()
                .is_some()
                .then(|| "nested clip-path on clipPath resource is unsupported".into())
        }),
    };
    // SVGClipPathElement owns clipPathUnits and transform; unlike gradients,
    // it has no href-based content inheritance.
    for child in SVGElementChildren(element) {
        if !matches!(
            child.LocalName(),
            "circle" | "ellipse" | "rect" | "polygon" | "polyline" | "line" | "path" | "text" | "use"
        ) {
            continue;
        }
        // DetermineClipStrategy: `if (!layout_object) return kNone`.
        let Some(content) = ContentElement::of(child) else {
            continue;
        };
        if let Err(error) = collect_child(content, &mut Vec::new(), Vec::new(), &mut graph.children)
        {
            graph.unsupported.get_or_insert(error);
            break;
        }
    }
    graph
}

/// ContributesToClip (layout_svg_resource_clipper.cc:42-104) for a child
/// element of the clipPath.
fn ContributesToClip(element: LiveNode<'_>) -> bool {
    fn graphics(element: LiveNode<'_>) -> bool {
        let Some(object) = (unsafe { LayoutObjectFromNode(element).as_ref() }) else {
            return false;
        };
        let style = object.StyleRef();
        if style.Display() == style_values::EDisplay::kNone
            || style.Visibility() != style_values::EVisibility::kVisible
        {
            return false;
        }
        object.IsSVGShape() || object.IsSVGText()
    }
    if element.LocalName() == "use" {
        let Some(use_object) = (unsafe { LayoutObjectFromNode(element).as_ref() }) else {
            return false;
        };
        if use_object.StyleRef().Display() == style_values::EDisplay::kNone {
            return false;
        }
        let Some(content) = ContentElement::of(element) else {
            return false;
        };
        return use_instance_root(content).ok().flatten().is_some_and(graphics);
    }
    graphics(element)
}

/// CalculateLocalClipBounds (layout_svg_resource_clipper.cc:215-228): a
/// rough appraisal of the clip size that ignores clip on clip.
pub(crate) fn CalculateLocalClipBounds(clipper: &LayoutObject) -> gfx::RectF {
    let mut bounds = gfx::RectF::default();
    let Some(element) = clipper.GetNode() else {
        return bounds;
    };
    for child in SVGElementChildren(element) {
        if !ContributesToClip(child) {
            continue;
        }
        let Some(object) = (unsafe { LayoutObjectFromNode(child).as_ref() }) else {
            continue;
        };
        bounds.Union(
            object
                .LocalToSVGParentTransform()
                .MapRect(crate::svg_resources::DecoratedBoundingBox(object)),
        );
    }
    bounds
}

// ---------------------------------------------------------------------------
// LayoutSVGResourceMasker paint record.

fn MaskLength(value: Option<&str>, default: &str) -> Option<SvgClipLength> {
    let value = value.unwrap_or(default).trim();
    if let Some(percent) = value.strip_suffix('%') {
        return percent
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| SvgClipLength {
                value: 0.0,
                percentage: v / 100.0,
            });
    }
    let (number, scale) = [
        ("px", 1.0),
        ("in", 96.0),
        ("cm", 96.0 / 2.54),
        ("mm", 96.0 / 25.4),
        ("pt", 96.0 / 72.0),
        ("pc", 16.0),
    ]
    .into_iter()
    .find_map(|(suffix, scale)| value.strip_suffix(suffix).map(|number| (number, scale)))
    .unwrap_or((value, 1.0));
    let number = number.trim().parse::<f64>().ok()? * scale;
    Some(SvgClipLength {
        value: number,
        percentage: 0.0,
    })
}

/// The solid-shape geometry one mask child paints. SVGShapePainter paints
/// the child LayoutSVGShape's own path (layout_svg_shape.h GetPath), which
/// layout built from the ComputedStyle geometry resolved against the
/// child's nearest viewport (LayoutSVGRect / LayoutSVGEllipse
/// UpdateShapeFromElement; see LayoutSVGShape::BasicShapeFromStyle), so
/// percentage and unit geometry is already resolved here. None for a child
/// that is not a LayoutSVGShape.
fn MaskShape(
    element: ContentElement<'_>,
    object: &LayoutObject,
) -> Result<Option<SvgShapeData>, String> {
    if element.tag() == "path" && !element.style.D().is_null() {
        return Err("CSS d resource geometry".into());
    }
    if !object.IsSVGShape() {
        return Ok(None);
    }
    let shape =
        unsafe { &*(object as *const LayoutObject).cast::<crate::layout_svg_shape::LayoutSVGShape>() };
    // An empty or invalid geometry stays an attached no-op shape.
    Ok(Some(shape.RetainedShape().map(|shape| (**shape).clone()).unwrap_or_default()))
}

/// The style collaborators the recorded mask payload cannot carry for a
/// mask content element (context paint, non-scaling stroke, effects,
/// markers, unresolved stroke metrics). Reported, never painted as empty.
fn ValidateMaskContent(element: ContentElement<'_>) -> Result<(), String> {
    use layout_style::style::computed_style_constants::EPaintOrder;
    use layout_style::style::svg_paint::SVGPaintType;
    use layout_style_paint::style_paint_values as values;
    let style = element.style;
    if matches!(
        style.FillPaint().paint_type,
        SVGPaintType::kContextFill | SVGPaintType::kContextStroke
    ) || matches!(
        style.StrokePaint().paint_type,
        SVGPaintType::kContextFill | SVGPaintType::kContextStroke
    ) {
        return Err("context mask paint".into());
    }
    if values::SvgNonScalingStroke(style)
        || style.PaintOrder() != EPaintOrder::kPaintOrderNormal
        || element.node.FastHasAttribute("pathLength")
    {
        return Err("mask non-scaling stroke, paint order or pathLength".into());
    }
    if !style.StrokeWidth().length().IsFixed()
        || !style.StrokeDashOffset().IsFixed()
        || unsafe { style.StrokeDashArray().as_ref() }
            .is_some_and(|a| a.iter().any(|l| !l.IsFixed()))
    {
        return Err("mask percentage/expression stroke metrics".into());
    }
    if style.HasOffset() {
        return Err("offset mask content recording".into());
    }
    let mut filters = values::Filters(style, style.Filter());
    values::AppendBoxReflection(style, &mut filters);
    // The single reference-filter path is recorded below. CSS filter
    // lists and box reflections still require their own effect records.
    let reference_filter = matches!(filters.as_slice(), [filter]
        if filter.r#type == paint_input_types::paint_input::PaintFilterType::kReference);
    if (!filters.is_empty() && !reference_filter)
        || !values::Masks(style).is_empty()
        || !values::Filters(style, style.BackdropFilter()).is_empty()
        || !style.MarkerStartResource().is_null()
        || !style.MarkerMidResource().is_null()
        || !style.MarkerEndResource().is_null()
    {
        return Err("mask content effect/paint-server collaborator".into());
    }
    if !element.node.IsSVGElement() {
        return Err("non-SVG mask content".into());
    }
    Ok(())
}

fn BlendMode(style: &ComputedStyle) -> paint_input_types::paint_input::PaintBlendMode {
    layout_style_paint::style_paint_values::BlendValue(style.GetBlendMode())
}

fn HasBlend(style: &ComputedStyle) -> bool {
    BlendMode(style) != paint_input_types::paint_input::PaintBlendMode::kNormal
        || style.Isolation() == style_values::EIsolation::kIsolate
}

/// The paint server shader of a mask child's fill or stroke
/// (SVGObjectPainter::PreparePaint through the child's own SVGResources).
fn ChildPaintServer(
    object: &LayoutObject,
    slot: layout_base::internal::svg_resource_hooks::SvgPaintSlot,
    opacity: f32,
) -> Option<paint_input_types::paint_input::PaintShader> {
    let server = crate::svg_resources::GetPaintServer(object, slot)?;
    let reference_box = crate::svg_resources::ObjectBoundingBox(object);
    server
        .ShaderFor(object, reference_box, opacity)
        .map(|shader| (*shader).clone())
}

// cpp: svg_resources.cc:358-414, SVGElementResourceClient::UpdateFilterData.
// Use the same scoped resource client and cached FilterData as SVG foreground
// painting. The reference box and filter region are in this object's space.
fn MaskReferenceFilter(
    object: &LayoutObject,
    transform: TransformMatrix,
) -> Result<Option<SvgPatternCommand>, String> {
    use layout_style::style::filter_operation::{OperationType, ReferenceFilterOperation};
    use paint_input_types::paint_input::SvgPatternReferenceFilter;
    let operations = object.StyleRef().Filter().Operations();
    let Some(member) = operations.iter().next() else {
        return Ok(None);
    };
    let Some(operation) = (unsafe { member.Get().as_ref() }) else {
        return Ok(None);
    };
    if operation.GetType() != OperationType::kReference {
        return Err("non-reference filter on mask content".into());
    }
    let reference = unsafe { &*(operation as *const _ as *const ReferenceFilterOperation) };
    let bounds = crate::svg_resources::ObjectBoundingBox(object);
    let Some(graph) = crate::svg_resources::GetFilter(object, reference)
        .and_then(|filter| filter.FilterData(object, bounds))
    else {
        return Ok(None);
    };
    if let Some(error) = &graph.unsupported {
        return Err(error.clone());
    }
    if graph.primitives.is_empty() {
        return Ok(Some(SvgPatternCommand::SaveLayerOpacity(0.0)));
    }
    let viewport = crate::svg_viewport::ResolveViewport(object);
    let rect = crate::svg_viewport::Rect(bounds);
    Ok(Some(SvgPatternCommand::SaveLayerReferenceFilter(
        std::sync::Arc::new(SvgPatternReferenceFilter {
            graph,
            reference: Some([rect.offset.x, rect.offset.y, rect.size.width, rect.size.height]),
            viewport: Some(paint_input_types::layout_input::Size {
                width: f64::from(viewport.width()),
                height: f64::from(viewport.height()),
            }),
            transform,
        }),
    )))
}

/// SVGObjectPainter::PaintResourceSubtree for one mask content element
/// (kPaintingSVGMask), recorded as payload commands in `parent` space.
fn RecordMaskContent(
    element: ContentElement<'_>,
    parent: foundation::blink_geometry::transforms::affine_transform::AffineTransform,
    output: &mut Vec<SvgPatternCommand>,
) -> Result<(), String> {
    let style = element.style;
    if style.Display() == style_values::EDisplay::kNone {
        return Ok(());
    }
    // Only LayoutObjects paint (`if (!layout_object) continue`).
    let Some(object) = (unsafe { LayoutObjectFromNode(element.node).as_ref() }) else {
        return Ok(());
    };
    // PaintResourceSubtree dispatches to the child's Paint. A hidden
    // container (including a paint server) paints nothing here, but remains
    // available to a sibling's ChildPaintServer. core/paint/svg_object_painter.cc:93-102,
    // core/layout/svg/layout_svg_hidden_container.h:51-52.
    if object.IsSVGHiddenContainer() {
        return Ok(());
    }
    ValidateMaskContent(element)?;
    // LayoutSVGResourceMasker::CreatePaintRecord (layout_svg_resource_masker.cc:47-73)
    // records in SVG user space. The client's transform or MaskToContentTransform
    // (svg_mask_painter.cc:34-46,119-134) accounts for zoom at paint time.
    let mut transform = parent;
    transform.PreConcat(object.LocalToSVGParentTransform());
    // ScopedSVGPaintState (scoped_svg_paint_state.cc:82-168). Keep the
    // clipper's cached graph in local space. Like the draw commands, its
    // output must include the transforms of the client and its ancestors.
    let start = output.len();
    if HasBlend(style) {
        output.push(SvgPatternCommand::SaveLayerBlend(BlendMode(style)));
    }
    if style.Opacity() != 1.0 {
        output.push(SvgPatternCommand::SaveLayerOpacity(style.Opacity()));
    }
    // cpp: scoped_svg_paint_state.cc:141-169. The filter wraps the
    // clipped foreground. Record the transform once at the effect, leaving
    // all enclosed commands (including nested clips) in local coordinates.
    if style.HasFilter() {
        if let Some(command) = MaskReferenceFilter(object, crate::svg_viewport::Matrix(transform))? {
            if matches!(command, SvgPatternCommand::SaveLayerReferenceFilter(_)) {
                transform = Default::default();
            }
            output.push(command);
        }
    }
    if style.ClipPath().is_some() {
        let reference = crate::svg_resources::ReferenceClipOf(style)
            .ok_or("non-reference clip-path on mask content")?;
        if let Some(clipper) = crate::svg_resources::GetClipper(object, reference) {
            let bounds = crate::svg_resources::ObjectBoundingBox(object);
            if let Some(graph) = clipper.ClipContent(bounds) {
                let viewport = crate::svg_viewport::ResolveViewport(object);
                let space = paint_input_types::paint_input::SvgClipSpace {
                    reference_box: crate::svg_viewport::Rect(bounds),
                    viewport: paint_input_types::layout_input::Size {
                        width: f64::from(viewport.width()),
                        height: f64::from(viewport.height()),
                    },
                    to_resource: SvgClipTransform {
                        values: [
                            transform.A(), transform.B(), transform.C(),
                            transform.D(), transform.E(), transform.F(),
                        ],
                        ..Default::default()
                    },
                };
                output.push(SvgPatternCommand::SaveLayerClip(graph, Some(space)));
            }
        }
    }
    let layers = output.len() - start;
    RecordMaskForeground(element, object, transform, output)?;
    for _ in 0..layers {
        output.push(SvgPatternCommand::Restore);
    }
    Ok(())
}

fn RecordMaskForeground(
    element: ContentElement<'_>,
    object: &LayoutObject,
    transform: foundation::blink_geometry::transforms::affine_transform::AffineTransform,
    output: &mut Vec<SvgPatternCommand>,
) -> Result<(), String> {
    let style = element.style;
    if element.tag() == "g" {
        if style.Visibility() != style_values::EVisibility::kVisible {
            return Err("hidden mask group with descendant visibility overrides".into());
        }
        for child in SVGElementChildren(element.node) {
            if let Some(content) = ContentElement::of(child) {
                RecordMaskContent(content, transform, output)?;
            }
        }
        return Ok(());
    }
    if element.tag() == "use" {
        // A <use> child is a LayoutSVGTransformableContainer: SVGContainer
        // Painter paints its one child, the instance root of its UA shadow
        // tree, in the use's local space (LocalToSVGParentTransform already
        // carries the use x/y translation; svg_container_painter.cc:30-60,
        // layout_svg_transformable_container.cc:120-160).
        if style.Visibility() != style_values::EVisibility::kVisible {
            return Err("hidden mask use with descendant visibility overrides".into());
        }
        let Some(root) = use_instance_root(element)? else {
            return Ok(());
        };
        if let Some(content) = ContentElement::of(root) {
            RecordMaskContent(content, transform, output)?;
        }
        return Ok(());
    }
    if element.tag() == "text" {
        // A <text> child is a LayoutSVGText: SVGTextPainter paints its
        // fragments (svg_text_painter.cc, through SVGObjectPainter::
        // PaintResourceSubtree of the masker's children), each text run
        // with the fill and stroke of the element that holds it. The runs
        // are recorded in the same DrawText payload pattern content uses
        // (layout_svg_resource_pattern.rs AppendContent); PrePaint shapes
        // them into glyph outlines (paint_shader_resolver.rs
        // ResolvePatternCommands), as it does for pattern text.
        let mut reset_cursor = true;
        RecordMaskText(element, transform, &mut reset_cursor, output)?;
        return Ok(());
    }
    if object.IsSVGImage() {
        // SVGImagePainter::Paint / PaintForeground (svg_image_painter.cc).
        if style.Visibility() == style_values::EVisibility::kVisible {
            let image = unsafe {
                &*(object as *const LayoutObject).cast::<crate::layout_svg_image::LayoutSVGImage>()
            };
            if let Some(command) = crate::layout_svg_image::ImageCommand(
                style, image.PaintData(), crate::svg_viewport::Matrix(transform),
            ) {
                output.push(command);
            }
        }
        return Ok(());
    }
    let shape = MaskShape(element, object)?
        .ok_or_else(|| format!("unsupported mask child {}", element.tag()))?;
    if style.Visibility() != style_values::EVisibility::kVisible {
        return Ok(());
    }
    output.push(SvgPatternCommand::DrawShape(MaskPrimitive(
        style, object, shape, transform,
    )));
    Ok(())
}

/// The text runs of one text content element (<text>, <tspan>,
/// <textPath>, <a>) in document order: each direct text node is one run
/// painted with this element's style; each child text content element
/// recurses. The text cursor continues across runs of one <text> element
/// (SVGTextLayoutAlgorithm positions all of its characters in order) and
/// resets only at the first run of a new <text>.
fn RecordMaskText(
    element: ContentElement<'_>,
    transform: foundation::blink_geometry::transforms::affine_transform::AffineTransform,
    reset_cursor: &mut bool,
    output: &mut Vec<SvgPatternCommand>,
) -> Result<(), String> {
    use paint_input_types::paint_input::SvgPatternText;
    let style = element.style;
    if style.Display() == style_values::EDisplay::kNone {
        return Ok(());
    }
    // LayoutSVGText / LayoutSVGInline; an element without one does not paint.
    let Some(object) = (unsafe { LayoutObjectFromNode(element.node).as_ref() }) else {
        return Ok(());
    };
    if element.tag() != "text" {
        ValidateMaskContent(element)?;
        if style.ClipPath().is_some() {
            return Err("clip-path on inline mask text".into());
        }
    }
    let visible = style.Visibility() == style_values::EVisibility::kVisible;
    let preserve = element.attr("xml:space") == Some("preserve");
    let mut child = element.node.firstChild();
    while let Some(node) = child {
        child = node.nextSibling();
        if node.IsTextNode() {
            let text = normalize_svg_text(node.data(), preserve);
            if text.is_empty() {
                continue;
            }
            let run = text_semantics(element, text)?;
            if visible {
                output.push(SvgPatternCommand::DrawText(SvgPatternText {
                    text: run,
                    paint: MaskPrimitive(style, object, SvgShapeData::default(), transform),
                    reset_cursor: std::mem::take(reset_cursor),
                }));
            }
        } else if let Some(content) = ContentElement::of(node) {
            if matches!(content.tag(), "tspan" | "textPath" | "a") {
                RecordMaskText(content, transform, reset_cursor, output)?;
            }
        }
    }
    Ok(())
}

/// The fill and stroke one mask content object paints with
/// (SVGObjectPainter::PreparePaint over its StyleRef() and SVGResources).
fn MaskPrimitive(
    style: &ComputedStyle,
    object: &LayoutObject,
    shape: SvgShapeData,
    transform: foundation::blink_geometry::transforms::affine_transform::AffineTransform,
) -> SvgMarkerPrimitive {
    use crate::svg_length_functions::{ValueForLengthWithStyle, ValueForUnzoomedLength};
    use layout_base::internal::svg_resource_hooks::SvgPaintSlot;
    use layout_style_paint::style_paint_values as values;
    let fill_opacity = style.FillOpacity();
    let stroke_opacity = style.StrokeOpacity();
    // SVGLayoutSupport::ApplyStrokeStyleToStrokeData (svg_layout_support.cc:281-321).
    // StrokeWidth is an UnzoomedLength, while dash lengths include style zoom.
    // ValidateMaskContent admits only fixed lengths, so the viewport dimension
    // is zero (svg_length_functions.cc:109-143).
    let dash = |length: &foundation::Length| {
        f64::from(ValueForLengthWithStyle(length, style, 0.0))
    };
    let stroke_dash_array = unsafe { style.StrokeDashArray().as_ref() }
        .map(|array| array.iter().map(dash).collect())
        .unwrap_or_default();
    SvgMarkerPrimitive {
        shape,
        fill: values::SvgFill(style),
        stroke: values::SvgStroke(style),
        fill_server: style
            .FillPaint()
            .HasUrl()
            .then(|| ChildPaintServer(object, SvgPaintSlot::kFill, fill_opacity))
            .flatten(),
        stroke_server: style
            .StrokePaint()
            .HasUrl()
            .then(|| ChildPaintServer(object, SvgPaintSlot::kStroke, stroke_opacity))
            .flatten(),
        fill_server_reference_box: None,
        stroke_server_reference_box: None,
        stroke_width: f64::from(ValueForUnzoomedLength(
            style.StrokeWidth(),
            style.EffectiveZoom(),
            0.0,
        )),
        stroke_dash_array,
        stroke_dash_offset: dash(style.StrokeDashOffset()),
        stroke_line_cap: values::SvgStrokeLineCapValue(style),
        stroke_line_join: values::SvgStrokeLineJoinValue(style),
        stroke_miter_limit: values::SvgStrokeMiterLimit(style),
        fill_even_odd: values::SvgFillEvenOdd(style),
        non_scaling_stroke: values::SvgNonScalingStroke(style),
        antialias: values::SvgShapeAntialias(style),
        // SVGObjectPainter applies the sRGB -> linearRGB color filter while
        // painting an SVG mask (kPaintingSVGMask) for linearRGB content.
        apply_srgb_to_linear_color_filter: style.ColorInterpolation()
            == style_values::EColorInterpolation::kLinearrgb,
        transform: Some(crate::svg_viewport::Matrix(transform)),
    }
}

/// LayoutSVGResourceMasker::CreatePaintRecord
/// (layout_svg_resource_masker.cc:47-73) with the SVGMaskElement's
/// maskUnits, maskContentUnits, x/y/width/height and the masker's
/// `mask-type` (SVGMaskPainter reads StyleRef().MaskType()).
pub(crate) fn BuildMaskContent(masker: &LayoutObject) -> SvgMaskGraph {
    let _trace = browser_tracing::span("layout", "layout_algo_svg.BuildMaskContent");
    let element = masker
        .GetNode()
        .expect("LayoutSVGResourceMasker requires its SVGMaskElement");
    let attr = |name: &str| element.FastGetAttribute(name);
    let mut graph = SvgMaskGraph {
        id: attr("id").unwrap_or("").to_owned(),
        mask_units: if attr("maskUnits") == Some("userSpaceOnUse") {
            SvgMaskUnits::kUserSpaceOnUse
        } else {
            SvgMaskUnits::kObjectBoundingBox
        },
        content_units: if attr("maskContentUnits") == Some("objectBoundingBox") {
            SvgMaskUnits::kObjectBoundingBox
        } else {
            SvgMaskUnits::kUserSpaceOnUse
        },
        x: SvgClipLength::default(),
        y: SvgClipLength::default(),
        width: SvgClipLength::default(),
        height: SvgClipLength::default(),
        mode: if masker.StyleRef().MaskType() == style_values::EMaskType::kAlpha {
            PaintMaskMode::kAlpha
        } else {
            PaintMaskMode::kLuminance
        },
        commands: Vec::new(),
        content_transform: TransformMatrix::default(),
        resolved_clip: None,
        unsupported: None,
    };
    let result = (|| -> Result<Vec<SvgPatternCommand>, String> {
        for name in ["maskUnits", "maskContentUnits"] {
            if attr(name).is_some_and(|s| s != "userSpaceOnUse" && s != "objectBoundingBox") {
                return Err(format!("invalid {name}"));
            }
        }
        graph.x = MaskLength(attr("x"), "-10%").ok_or("mask x")?;
        graph.y = MaskLength(attr("y"), "-10%").ok_or("mask y")?;
        graph.width = MaskLength(attr("width"), "120%").ok_or("mask width")?;
        graph.height = MaskLength(attr("height"), "120%").ok_or("mask height")?;
        let mut commands = Vec::new();
        for child in SVGElementChildren(element) {
            if let Some(content) = ContentElement::of(child) {
                RecordMaskContent(content, Default::default(), &mut commands)?;
            }
        }
        Ok(commands)
    })();
    match result {
        Ok(commands) => graph.commands = commands,
        Err(error) => graph.unsupported = Some(error),
    }
    graph
}
