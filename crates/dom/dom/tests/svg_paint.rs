#![allow(non_snake_case)]
// The SVG gradient checks that read the document-resolved paint servers
// moved to crates/browser/browser/tests/svg_gradient_resources.rs, which reads the
// LayoutSVGResourceGradient shaders through a client's SVGResources.

extern crate layout as _;

fn media() -> style::media_queries::media_values_cached::MediaValuesCachedData {
    style::media_queries::media_values_cached::MediaValuesCachedData {
        viewport_width: 800.0,
        viewport_height: 600.0,
        small_viewport_width: 800.0,
        small_viewport_height: 600.0,
        large_viewport_width: 800.0,
        large_viewport_height: 600.0,
        dynamic_viewport_width: 800.0,
        dynamic_viewport_height: 600.0,
        device_width: 800,
        device_height: 600,
        device_pixel_ratio: 1.0,
        em_size: 16.0,
        ..Default::default()
    }
}

fn update(engine: &mut style::StyleEngine, owner: &mut dom::DOM) {
    engine.UpdateWith(owner, &media(), &[]).expect("style update");
}

#[test]
fn generated_properties_report_unsupported_without_losing_valid_declarations() {
    use style::css_property_names::{
        kCSSPropertyAliasList, kIntFirstCSSProperty, kIntLastCSSProperty, ConvertToCSSPropertyID,
        GetPropertyName,
    };
    let names = (kIntFirstCSSProperty..=kIntLastCSSProperty)
        .map(ConvertToCSSPropertyID)
        .chain(kCSSPropertyAliasList)
        .map(GetPropertyName);
    for property in names {
        for value in ["unimplemented-web-value", "initial", "none", "0"] {
            let _heap = foundation::LayoutHeapScope::new();
            let markup = format!("<html><body><div style='{property}:{value};width:30px;color:red'></div></body></html>");
            let mut owner = html_parser::html_parser::ParseHTML(&markup);
            let mut engine = style::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
            update(&mut engine, &mut owner);
            let div = (0..owner.GetDocument().NodeCount())
                .find(|&index| owner.GetDocument().Node(index).IsHTMLElement("div"))
                .unwrap();
            engine
                .EnsureComputedStyle(&mut owner, &media(), &[], div)
                .unwrap();
            assert!(
                owner
                    .GetDocument()
                    .ResolvedStyleFor(div)
                    .unwrap_or_else(|| panic!("missing queried style for {property}:{value}"))
                    .ComputedStyle()
                    .is_some(),
                "{property}:{value}"
            );
        }
    }
}

use style::testing::StyleEngineTesting as _;
