use foundation::{String, TextDirection, WritingDirectionMode, WritingMode};
use style_values::{CSSPropertyID};
use layout_style::style::{
    basic_shapes::{BasicShapePolygon, ShapeType},
    computed_style::ComputedStyle,
    computed_style_constants::GeometryBox,
    style_border_shape::StyleBorderShape,
};
use style::{
    media_queries::MediaValuesCachedData,
    parser::{
        css_parser_mode::CSSParserMode,
        property_parser::{ParseProperty, PropertyParseErrorKind},
    },
    properties::longhand_dispatch::ResolvePhysical,
    StyleEngine,
};

fn computed_style<'a>(owner: &'a dom::DOM, id: &str) -> &'a ComputedStyle {
    let document = owner.GetDocument();
    let node = (0..document.NodeCount())
        .find(|&i| {
            document
                .Node(i)
                .FindAttribute("id")
                .is_some_and(|a| a.value == id)
        })
        .unwrap();
    unsafe {
        &*document
            .ResolvedStyleFor(node)
            .unwrap()
            .computed_style_owner
            .Get()
    }
}
fn update(owner: &mut dom::DOM) {
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), owner, Default::default(), Default::default());
    engine
        .UpdateWith(owner, &MediaValuesCachedData::default(), &[])
        .unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
}
fn border_shape(style: &ComputedStyle) -> &StyleBorderShape {
    unsafe { &*style.BorderShape().Get() }
}

#[test]
fn corner_shapes_reach_computed_style_fields_with_wide_keywords_and_unclamped_math() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<div id=p style='corner-shape:bevel notch squircle scoop'><div id=c style='corner-shape:inherit'></div><div id=i style='corner-shape:initial'></div><div id=u style='corner-shape:unset'></div></div><div id=m style='corner-shape:superellipse(infinity) superellipse(-infinity) superellipse(calc(3 / 2)) superellipse(calc(infinity))'></div>");
    update(&mut owner);
    for id in ["p", "c"] {
        let style = computed_style(&owner, id);
        assert_eq!(style.CornerTopLeftShape().Parameter(), 0.0);
        assert_eq!(style.CornerTopRightShape().Parameter(), f64::NEG_INFINITY);
        assert_eq!(style.CornerBottomRightShape().Parameter(), 2.0);
        assert_eq!(style.CornerBottomLeftShape().Parameter(), -1.0);
    }
    for id in ["i", "u"] {
        let style = computed_style(&owner, id);
        assert_eq!(style.CornerTopLeftShape().Parameter(), 1.0);
        assert_eq!(style.CornerTopRightShape().Parameter(), 1.0);
        assert_eq!(style.CornerBottomRightShape().Parameter(), 1.0);
        assert_eq!(style.CornerBottomLeftShape().Parameter(), 1.0);
    }
    let math = computed_style(&owner, "m");
    assert_eq!(math.CornerTopLeftShape().Parameter(), f64::INFINITY);
    assert_eq!(math.CornerTopRightShape().Parameter(), f64::NEG_INFINITY);
    assert_eq!(math.CornerBottomRightShape().Parameter(), 1.5);
    assert_eq!(math.CornerBottomLeftShape().Parameter(), f64::INFINITY);
}

#[test]
fn logical_corner_shapes_follow_writing_direction_and_cascade_order() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<div id=x style='corner-shape:round;corner-block-start-shape:bevel squircle;corner-inline-end-shape:scoop square;writing-mode:vertical-rl;direction:rtl'></div>");
    update(&mut owner);
    let style = computed_style(&owner, "x");
    assert_eq!(style.CornerBottomRightShape().Parameter(), 0.0);
    assert_eq!(style.CornerTopRightShape().Parameter(), -1.0);
    assert_eq!(style.CornerTopLeftShape().Parameter(), f64::INFINITY);
    assert_eq!(style.CornerBottomLeftShape().Parameter(), 1.0);
    for mode in [
        WritingMode::kHorizontalTb,
        WritingMode::kVerticalRl,
        WritingMode::kVerticalLr,
        WritingMode::kSidewaysRl,
        WritingMode::kSidewaysLr,
    ] {
        for direction in [TextDirection::kLtr, TextDirection::kRtl] {
            let direction = WritingDirectionMode::new(mode, direction);
            for (shape, radius) in [
                (
                    CSSPropertyID::kCornerStartStartShape,
                    CSSPropertyID::kBorderStartStartRadius,
                ),
                (
                    CSSPropertyID::kCornerStartEndShape,
                    CSSPropertyID::kBorderStartEndRadius,
                ),
                (
                    CSSPropertyID::kCornerEndStartShape,
                    CSSPropertyID::kBorderEndStartRadius,
                ),
                (
                    CSSPropertyID::kCornerEndEndShape,
                    CSSPropertyID::kBorderEndEndRadius,
                ),
            ] {
                let expected = match ResolvePhysical(radius, direction) {
                    CSSPropertyID::kBorderTopLeftRadius => CSSPropertyID::kCornerTopLeftShape,
                    CSSPropertyID::kBorderTopRightRadius => CSSPropertyID::kCornerTopRightShape,
                    CSSPropertyID::kBorderBottomRightRadius => {
                        CSSPropertyID::kCornerBottomRightShape
                    }
                    CSSPropertyID::kBorderBottomLeftRadius => CSSPropertyID::kCornerBottomLeftShape,
                    _ => unreachable!(),
                };
                assert_eq!(ResolvePhysical(shape, direction), expected);
            }
        }
    }
}

#[test]
fn border_shape_preserves_default_boxes_pair_equality_and_computed_style_ownership() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<div id=p style='border-shape:polygon(0 0,10px 0,10px 20px)'><div id=c style='border-shape:inherit'></div><div id=i style='border-shape:initial'></div></div><div id=two style='border-shape:polygon(0 0,10px 0,10px 20px) polygon(0 0,10px 0,10px 20px)'></div><div id=equal style='border-shape:polygon(0 0,10px 0,10px 20px) content-box polygon(0 0,10px 0,10px 20px) content-box'></div><div id=boxes style='border-shape:polygon(0 0,10px 0,10px 20px) border-box polygon(0 0,10px 0,10px 20px) half-border-box'></div>");
    update(&mut owner);
    let single = border_shape(computed_style(&owner, "p"));
    assert_eq!(single.OuterBox(), GeometryBox::kHalfBorderBox);
    assert_eq!(single.InnerBox(), GeometryBox::kHalfBorderBox);
    assert!(!single.HasSeparateInnerShape());
    assert!(single == border_shape(computed_style(&owner, "c")));
    assert!(computed_style(&owner, "i")
        .BorderShape()
        .GetNonNull()
        .is_none());
    assert_eq!(
        single.OuterShape().GetType(),
        ShapeType::kBasicShapePolygonType
    );
    let polygon = unsafe {
        &*(single.OuterShape() as *const dyn layout_style::style::basic_shapes::BasicShape
            as *const BasicShapePolygon)
    };
    assert_eq!(polygon.Values()[2].Pixels(), 10.0);
    assert_eq!(polygon.Values()[5].Pixels(), 20.0);
    let two = border_shape(computed_style(&owner, "two"));
    assert_eq!(
        (two.OuterBox(), two.InnerBox()),
        (GeometryBox::kBorderBox, GeometryBox::kPaddingBox)
    );
    assert!(two.HasSeparateInnerShape());
    let equal = border_shape(computed_style(&owner, "equal"));
    assert_eq!(
        (equal.OuterBox(), equal.InnerBox()),
        (GeometryBox::kContentBox, GeometryBox::kContentBox)
    );
    assert!(!equal.HasSeparateInnerShape());
    let boxes = border_shape(computed_style(&owner, "boxes"));
    assert_eq!(
        (boxes.OuterBox(), boxes.InnerBox()),
        (GeometryBox::kBorderBox, GeometryBox::kHalfBorderBox)
    );
    assert!(boxes.HasSeparateInnerShape());
}

#[test]
fn corner_and_border_shape_reject_invalid_syntax_and_keep_runtime_gaps_explicit() {
    for (id, text) in [
        (CSSPropertyID::kCornerTopLeftShape, "normal"),
        (CSSPropertyID::kCornerTopLeftShape, "superellipse()"),
        (CSSPropertyID::kCornerTopLeftShape, "superellipse(1px)"),
        (CSSPropertyID::kCornerTopLeftShape, "superellipse(1 2)"),
        (
            CSSPropertyID::kCornerShape,
            "round scoop square bevel notch",
        ),
        (CSSPropertyID::kCornerTopShape, "round scoop square"),
        (
            CSSPropertyID::kBorderShape,
            "border-box polygon(0 0,1px 0,0 1px)",
        ),
        (CSSPropertyID::kBorderShape, "none polygon(0 0,1px 0,0 1px)"),
    ] {
        assert!(
            ParseProperty(
                id,
                &String::from(text),
                false,
                CSSParserMode::kHTMLStandardMode
            )
            .is_err(),
            "{id:?}: {text}"
        );
    }
    for (id, text) in [
        (CSSPropertyID::kCorner, "10px bevel"),
        (CSSPropertyID::kCornerTopLeft, "normal"),
        (CSSPropertyID::kBorderShape, "circle()"),
    ] {
        assert_eq!(
            ParseProperty(
                id,
                &String::from(text),
                false,
                CSSParserMode::kHTMLStandardMode
            )
            .err()
            .unwrap()
            .kind,
            PropertyParseErrorKind::Unsupported
        );
    }
}

use style::testing::StyleEngineTesting as _;
