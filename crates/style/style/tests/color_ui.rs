use foundation::{String};
use style_values::{CSSPropertyID as P};
use layout_style::style::computed_style::ComputedStyle;
use style::{
    media_queries::{MediaValuesCachedData, PreferredColorScheme},
    parser::{
        css_parser_mode::CSSParserMode as Mode,
        property_parser::{ParseProperty, PropertyParseErrorKind},
    },
    resolver::style_builder::ColorSchemeSettings,
    StyleEngine,
};
fn computed_style<'a>(owner: &'a dom::DOM, id: &str) -> &'a ComputedStyle {
    let document = owner.GetDocument();
    let index = (0..document.NodeCount())
        .find(|&n| {
            document
                .Node(n)
                .FindAttribute("id")
                .is_some_and(|a| a.value == id)
        })
        .unwrap();
    unsafe {
        &*document
            .ResolvedStyleFor(index)
            .unwrap()
            .computed_style_owner
            .Get()
    }
}
fn color(r: i32, g: i32, b: i32, a: i32) -> foundation::Color {
    foundation::Color::FromRGBA(r, g, b, a)
}
fn schemes(style: &ComputedStyle) -> Vec<std::string::String> {
    style
        .ColorScheme()
        .iter()
        .map(|s| String::from_utf16(s.utf16_units().unwrap_or_default()).Utf8())
        .collect()
}
#[test]
fn ordinary_auto_current_and_literal_colors_reach_computed_style_and_css_wide() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<div id=p style='accent-color:currentColor;caret-color:rgba(10,20,30,.5)'><div id=c style='accent-color:inherit;caret-color:unset'></div><div id=i style='accent-color:initial;caret-color:initial'></div><div id=v style='accent-color:#1234;caret-color:currentColor'></div><div id=a style='accent-color:auto;caret-color:auto'></div></div>");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine
        .UpdateWith(&mut owner, &MediaValuesCachedData::default(), &[])
        .unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let p = computed_style(&owner, "p");
    assert!(p.AccentColor().IsCurrentColor());
    assert_eq!(p.CaretColor().ToStyleColor().GetColor(), {
        let mut rgba = color(10, 20, 30, 255);
        rgba.SetAlpha(0.5);
        rgba
    });
    assert!(p.CaretColor().TextColor().IsAutoColor());
    let c = computed_style(&owner, "c");
    assert!(c.AccentColor() == p.AccentColor());
    assert!(c.CaretColor() == p.CaretColor());
    assert!(c.HasExplicitInheritance());
    let i = computed_style(&owner, "i");
    assert!(i.AccentColor().IsAutoColor() && i.CaretColor().IsAutoColor());
    let v = computed_style(&owner, "v");
    assert_eq!(
        v.AccentColor().ToStyleColor().GetColor(),
        color(17, 34, 51, 68)
    );
    assert!(v.CaretColor().IsCurrentColor());
    let a = computed_style(&owner, "a");
    assert!(a.AccentColor().IsAutoColor() && a.CaretColor().IsAutoColor());
}
#[test]
fn visited_computed_style_slots_are_separate_and_inherit_parent_unvisited_colors() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<div id=p><div id=c></div><div id=i></div><div id=v></div><div id=l></div></div>",
    );
    // Internal properties are UA-only in Chromium. This exercises the real UA
    // declaration/cascade/builder path without inventing a visited-history owner.
    let parsed = style::parsed_style_sheet::ParseStyleSheet(&String::from("#p{caret-color:red;outline-color:#00ff00;border-top-color:red;border-right-color:green;border-bottom-color:blue;border-left-color:yellow;-internal-visited-caret-color:blue;-internal-visited-outline-color:red;-internal-visited-border-top-color:blue;-internal-visited-border-right-color:blue;-internal-visited-border-bottom-color:red;-internal-visited-border-left-color:blue}#c{caret-color:inherit;outline-color:inherit;-internal-visited-caret-color:inherit;-internal-visited-outline-color:inherit;-internal-visited-border-top-color:inherit;-internal-visited-border-right-color:inherit;-internal-visited-border-bottom-color:inherit;-internal-visited-border-left-color:inherit}#i{-internal-visited-caret-color:initial;-internal-visited-outline-color:unset;-internal-visited-border-top-color:initial}#v{-internal-visited-caret-color:currentColor;-internal-visited-outline-color:currentColor;-internal-visited-border-top-color:currentColor}#l{direction:rtl;-internal-visited-border-inline-start-color:#010203}"), Mode::kUASheetMode);
    assert!(parsed.diagnostics.is_empty());
    let ua = style::style_sheet_projection::ProjectStyleSheet(&parsed);
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine
        .UpdateWith(&mut owner, &MediaValuesCachedData::default(), &[ua])
        .unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let p = computed_style(&owner, "p");
    assert_eq!(
        p.CaretColor().ToStyleColor().GetColor(),
        color(255, 0, 0, 255)
    );
    assert_eq!(
        p.InternalVisitedCaretColor().ToStyleColor().GetColor(),
        color(0, 0, 255, 255)
    );
    assert_eq!(p.OutlineColor().GetColor(), color(0, 255, 0, 255));
    assert_eq!(
        p.InternalVisitedOutlineColor().GetColor(),
        color(255, 0, 0, 255)
    );
    let c = computed_style(&owner, "c");
    assert!(c.InternalVisitedCaretColor() == p.CaretColor());
    assert!(c.InternalVisitedOutlineColor() == p.OutlineColor());
    assert!(c.InternalVisitedBorderTopColor() == p.BorderTopColor());
    assert!(c.InternalVisitedBorderRightColor() == p.BorderRightColor());
    assert!(c.InternalVisitedBorderBottomColor() == p.BorderBottomColor());
    assert!(c.InternalVisitedBorderLeftColor() == p.BorderLeftColor());
    let i = computed_style(&owner, "i");
    assert!(i.InternalVisitedCaretColor().IsAutoColor());
    assert!(i.InternalVisitedOutlineColor().IsCurrentColor());
    assert!(i.InternalVisitedBorderTopColor().IsCurrentColor());
    let v = computed_style(&owner, "v");
    assert!(v.InternalVisitedCaretColor().IsCurrentColor());
    assert!(v.InternalVisitedOutlineColor().IsCurrentColor());
    assert!(v.InternalVisitedBorderTopColor().IsCurrentColor());
    assert_eq!(
        computed_style(&owner, "l")
            .InternalVisitedBorderRightColor()
            .GetColor(),
        color(1, 2, 3, 255)
    );
}
#[test]
fn color_scheme_computed_style_flags_follow_preference_only_page_settings_and_force_dark() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<div id=p style='color-scheme:only light'><div id=c style='color-scheme:inherit'></div></div><div id=d style='color-scheme:dark'></div><div id=b style='color-scheme:light dark'></div><div id=n style='color-scheme:normal'></div><div id=i style='color-scheme:initial'></div><div id=u style='color-scheme:MyTheme LIGHT dark light only'></div>");
    let mut media = MediaValuesCachedData::default();
    media.preferred_color_scheme = PreferredColorScheme::kDark;
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media, &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    assert_eq!(schemes(computed_style(&owner, "p")), vec!["light", "only"]);
    assert!(!computed_style(&owner, "p").DarkColorScheme());
    assert!(
        computed_style(&owner, "d").DarkColorScheme()
            && computed_style(&owner, "b").DarkColorScheme()
    );
    assert!(computed_style(&owner, "n").ColorSchemeFlagsIsNormal());
    assert_eq!(
        schemes(computed_style(&owner, "u")),
        vec!["MyTheme", "light", "dark", "light", "only"]
    );
    assert!(!computed_style(&owner, "u").ColorSchemeFlagsIsNormal());
    assert_eq!(
        schemes(computed_style(&owner, "c")),
        schemes(computed_style(&owner, "p"))
    );
    engine
        .SetColorSchemeSettings(
            &mut owner,
            ColorSchemeSettings {
                page_color_schemes: 1,
                force_dark: true,
            },
        )
        .unwrap();
    engine.UpdateWith(&mut owner, &media, &[]).unwrap();
    assert!(!computed_style(&owner, "p").DarkColorScheme());
    assert!(
        computed_style(&owner, "n").DarkColorScheme()
            && computed_style(&owner, "i").DarkColorScheme()
    );
    assert!(!computed_style(&owner, "n").ColorSchemeForced());
    assert!(!computed_style(&owner, "n").ColorSchemeFlagsIsNormal());
    assert!(schemes(computed_style(&owner, "n")).is_empty());
    media.preferred_color_scheme = PreferredColorScheme::kLight;
    engine.UpdateWith(&mut owner, &media, &[]).unwrap();
    assert!(
        computed_style(&owner, "p").DarkColorScheme()
            && computed_style(&owner, "p").ColorSchemeForced()
    );
    assert!(computed_style(&owner, "d").ColorSchemeForced());
    assert_eq!(
        computed_style(&owner, "c").DarkColorScheme(),
        computed_style(&owner, "p").DarkColorScheme()
    );
    assert_eq!(
        computed_style(&owner, "c").ColorSchemeForced(),
        computed_style(&owner, "p").ColorSchemeForced()
    );
    engine
        .SetColorSchemeSettings(&mut owner, ColorSchemeSettings::default())
        .unwrap();
    engine.UpdateWith(&mut owner, &media, &[]).unwrap();
    assert!(!computed_style(&owner, "b").DarkColorScheme());
    assert!(computed_style(&owner, "d").DarkColorScheme());
    assert!(!computed_style(&owner, "p").ColorSchemeForced());
    assert!(engine.Diagnostics().is_empty());
}
#[test]
fn invalid_stable_ui_grammar_and_unavailable_color_contexts_remain_typed() {
    for (id, text) in [
        (P::kAccentColor, "none"),
        (P::kAccentColor, "-internal-active-list-box-selection"),
        (P::kCaretColor, "red blue"),
        (P::kInternalVisitedCaretColor, "auto red"),
        (P::kColorScheme, "only"),
        (P::kColorScheme, "only only light"),
        (P::kColorScheme, "light only dark"),
        (P::kColorScheme, "normal dark"),
        (P::kColorScheme, "light normal"),
        (P::kColorScheme, "light initial"),
        (P::kColorScheme, "default"),
        (P::kColorScheme, "ident('dark')"),
    ] {
        assert_eq!(
            ParseProperty(id, &String::from(text), false, Mode::kHTMLStandardMode)
                .err()
                .unwrap()
                .kind,
            PropertyParseErrorKind::Invalid,
            "{text}"
        );
    }
    let _heap = foundation::LayoutHeapScope::new();
    let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
    for id in [
        P::kAccentColor,
        P::kCaretColor,
        P::kInternalVisitedCaretColor,
        P::kInternalVisitedOutlineColor,
        P::kInternalVisitedBorderTopColor,
    ] {
        let wide = ParseProperty(
            id,
            &String::from("color(display-p3 1 0 0)"),
            false,
            Mode::kHTMLStandardMode,
        )
        .unwrap();
        let mut wide_builder =
            layout_style::style::computed_style::ComputedStyleBuilder::from_style(initial);
        style::resolver::style_builder::Apply(
            id,
            &mut wide_builder,
            None,
            wide[0].Value(),
            16.0,
            &MediaValuesCachedData::default(),
        )
        .unwrap();
        let value = ParseProperty(
            id,
            &String::from("CanvasText"),
            false,
            Mode::kHTMLStandardMode,
        )
        .unwrap();
        let mut builder =
            layout_style::style::computed_style::ComputedStyleBuilder::from_style(initial);
        assert!(
            matches!(style::resolver::style_builder::Apply(id,&mut builder,None,value[0].Value(),16.0,&MediaValuesCachedData::default()),Err(style::properties::longhand_dispatch::LonghandApplicationError::Unsupported(p)) if p==id)
        );
    }
    let parsed = ParseProperty(
        P::kColorScheme,
        &String::from("only MyTheme LIGHT"),
        false,
        Mode::kHTMLStandardMode,
    )
    .unwrap();
    assert_eq!(parsed[0].Value().CssText().Utf8(), "MyTheme light only");
}

#[test]
fn document_element_initial_color_follows_final_scheme_and_author_overrides() {
    let _heap = foundation::LayoutHeapScope::new();
    for (declaration, expected) in [
        ("color-scheme:dark", foundation::Color::kWhite),
        ("color-scheme:dark;color:red", color(255, 0, 0, 255)),
        ("color-scheme:dark;color:revert", foundation::Color::kWhite),
        ("color-scheme:light", foundation::Color::kBlack),
    ] {
        let mut owner = html_parser::html_parser::ParseHTML(&format!(
            "<html id=root style='{declaration}'><body id=body><span id=child></span><span id=local style='color-scheme:light'></span></body></html>"
        ));
        let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
        engine
            .UpdateWith(&mut owner, &MediaValuesCachedData::default(), &[])
            .unwrap();
        assert!(
            engine.Diagnostics().is_empty(),
            "{:?}",
            engine.Diagnostics()
        );
        assert_eq!(
            computed_style(&owner, "root").GetCurrentColor(None),
            expected,
            "{declaration}"
        );
        assert_eq!(
            computed_style(&owner, "body").GetCurrentColor(None),
            expected,
            "{declaration}"
        );
        assert_eq!(
            computed_style(&owner, "child").GetCurrentColor(None),
            expected,
            "{declaration}"
        );
        // A descendant's local scheme does not reset an inherited color.
        assert_eq!(
            computed_style(&owner, "local").GetCurrentColor(None),
            expected,
            "{declaration}"
        );
        assert_eq!(
            computed_style(&owner, "root")
                .GetFontDescription()
                .ComputedSize(),
            16.0
        );
    }
}

use style::testing::StyleEngineTesting as _;
