use dom::style_document::IStyleDocument as _;
use font_contracts::description::{
    EastAsianForm, EastAsianWidth, FontSizeAdjustMetric, FontVariantCaps, FontVariantPosition, LigaturesState,
    NumericFigure, NumericFraction, NumericSpacing, Ordinal, SlashedZero, VariantLigatures,
};
use foundation::{String};
use style_values::{CSSPropertyID};
use layout_style::style::computed_style::ComputedStyle;
use style::{
    media_queries::MediaValuesCachedData,
    parser::{
        css_parser_mode::CSSParserMode,
        property_parser::{ParseProperty, PropertyParseErrorKind},
    },
    StyleEngine,
};
fn computed_style<'a>(owner: &'a dom::DOM, id: &str) -> &'a ComputedStyle {
    let document = owner.GetDocument();
    let index = (0..document.NodeCount())
        .find(|&i| {
            document
                .Node(i)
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

#[test]
fn canonical_styles_share_descriptions_without_selecting_layout_fonts() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        concat!(
            "<div id=p style='font-size:20px;line-height:150%'>",
            "<span id=c style='color:red'>child</span>",
            "<span id=d style='font-size:30px;line-height:17px'>other</span></div>",
        ),
    );
    update(&mut owner);
    let parent = computed_style(&owner, "p");
    let child = computed_style(&owner, "c");
    let other = computed_style(&owner, "d");
    for style in [parent, child, other] {
        assert!(style.BoundFont().is_none());
        assert!(style.GetFontSizeStyle().XHeight().is_none());
    }
    assert!(std::ptr::eq(parent.GetFontDescription(), child.GetFontDescription()));
    assert_eq!(parent.ComputedFontSize(), 20.);
    assert_eq!(parent.ComputedLineHeight(), 30.);
    assert_eq!(parent.ComputedLineHeightAsFixed().ToFloat(), 30.);
    assert_eq!(other.ComputedFontSize(), 30.);
    assert_eq!(other.ComputedLineHeight(), 17.);
    assert_eq!(other.ComputedLineHeightAsFixed().ToFloat(), 17.);
}

#[test]
fn layout_binding_supplies_style_metrics_and_reselects_adjusted_fonts() {
    use font_contracts::description::{FontDescription, FontMetrics};
    use font_contracts::IStyleFont;
    use foundation::{MakeGarbageCollected, Member, Persistent, Traceable, Visitor};
    use layout_style::style::computed_style::ComputedStyleBuilder;

    struct Binding(FontDescription, FontMetrics);
    impl Traceable for Binding {
        fn Trace(&self, visitor: &mut Visitor<'_>) {
            visitor.Trace(&self.0);
        }
    }
    impl IStyleFont for Binding {
        fn GetFontDescription(&self) -> &FontDescription { &self.0 }
        fn PrimaryMetrics(&self) -> Option<&FontMetrics> { Some(&self.1) }
        fn ZeroWidth(&self) -> Option<f32> { Some(7.) }
        fn IdeographicInlineSize(&self) -> Option<f32> { Some(21.) }
        fn HasGlyph(&self, character: u32) -> bool { character == 0x2010 }
        fn WithDescription(&self, description: FontDescription) -> Member<dyn IStyleFont> {
            let next = MakeGarbageCollected(Binding(description, self.1.clone()));
            Member::from_ptr(next)
        }
    }

    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<div id=a style='font-size:16px'>abc</div>");
    update(&mut owner);
    let source = computed_style(&owner, "a");
    let mut metrics = FontMetrics::default();
    metrics.SetCapHeight(11.);
    metrics.SetLineSpacing(24.);
    let face = MakeGarbageCollected(Binding(source.GetFontDescription().clone(), metrics));
    let mut builder = ComputedStyleBuilder::from_style(source);
    builder.SetFont(Member::from_ptr(face));
    let bound = Persistent::from_ptr(builder.TakeStyle().cast_mut());
    let style = unsafe { &*bound.Get() };
    assert!(source.BoundFont().is_none());
    assert_eq!(style.GetFontSizeStyle().CapHeight(), Some(11.));
    assert_eq!(style.GetFontSizeStyle().ZeroWidth(), Some(7.));
    assert_eq!(style.GetFontSizeStyle().IdeographicInlineSize(), Some(21.));
    assert_eq!(style.HyphenString().Utf8(), "‐");
    assert_eq!(style.ComputedLineHeightAsFixed().ToFloat(), 24.);

    let mut adjusted = ComputedStyleBuilder::from_style(style);
    let mut description = style.GetFontDescription().clone();
    description.SetComputedSize(19.);
    adjusted.SetFontDescription(description);
    assert_eq!(adjusted.BoundFont().unwrap().GetFontDescription().ComputedSize(), 19.);
    assert_eq!(style.ComputedFontSize(), 16.);
}

#[test]
fn font_metric_completion_invalidates_only_metric_dependent_styles() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<html><body><div id=ordinary>ordinary</div><div id=metric>metric</div><div id=pseudo></div><div id=retained>retained</div></body></html>",
    );
    owner.GetDocumentMut().AppendStyleSheet(style::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "body{font-family:MetricFixture}#ordinary{width:20px}#metric{width:16ch}#pseudo::before{content:'x';height:2ex}#retained{height:10px}",
    ));
    // Match the document's CSSFontSelector binding for both style passes.
    let fonts = font_engine::FontEngine::FromFaces(
        &[font_engine::mutation::FontFace {
            family: "MetricFixture".into(),
            bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
                .as_slice()
                .into(),
            ..Default::default()
        }],
        Default::default(),
    );
    let inputs = std::rc::Rc::new(style::embedder::StyleEnvironment::default());
    use std::{cell::OnceCell, rc::Rc};
    let cache = Rc::new(OnceCell::from(font_engine::FontEngineHandle::new(fonts)));
    let mut engine = StyleEngine::for_document_with_fonts(
        std::rc::Rc::new(icu_text::UnicodeProvider),
        &owner, inputs,
        Rc::new(font_engine::embedder::FontMetricsEngine::new(cache.clone())),
        Rc::new(font_engine::embedder::TextMeasurementEngine::new(cache)),
    );
    let mut recalc = |owner: &mut dom::DOM| {
        engine.UpdateWith(owner, &MediaValuesCachedData::default(), &[]).unwrap();
        assert!(engine.Diagnostics().is_empty(), "{:?}", engine.Diagnostics());
    };
    recalc(&mut owner);

    let index = |id: &str| {
        let document = owner.GetDocument();
        (0..document.NodeCount())
            .find(|&node| {
                document
                    .Node(node)
                    .FindAttribute("id")
                    .is_some_and(|attribute| attribute.value == id)
            })
            .unwrap()
    };
    assert!(computed_style(&owner, "metric").BoundFont().is_none());
    let metric = index("metric");
    let pseudo = index("pseudo");
    let retained = index("retained");
    let retained_style = owner.GetDocument().ResolvedStyleHandle(retained).unwrap();

    assert!(owner.GetDocument().GeneratedPseudoElementNamed(pseudo, "before").is_some());
    assert_eq!(owner.GetDocumentMut().InvalidateStylesForFontMetrics(), 2);
    assert_eq!(owner.GetDocumentMut().InvalidateStylesForFontMetrics(), 0);
    let state = owner.GetDocument().GetDirtyTraverser();
    assert_eq!(state.Notifications().len(), 2);
    for node in [metric, pseudo] {
        assert!(state.Notifications().any(|change| change == &dom::style_state::StyleChange::Node(node)));
    }
    assert!(state.SiblingSensitiveNodes().is_empty());
    assert!(state.DescendantSensitiveNodes().is_empty());

    recalc(&mut owner);
    assert!(
        engine.Query().StyleStats().resolved_nodes <= 2,
        "font metrics must not trigger a document-wide recalc"
    );
    assert!(std::sync::Arc::ptr_eq(
        &retained_style,
        &owner.GetDocument().ResolvedStyleHandle(retained).unwrap()
    ));
}

#[test]
fn font_variants_and_adjustment_reach_computed_style_description_and_inherit() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        r#"<div id=p style="font-variant:small-caps no-common-ligatures discretionary-ligatures historical-ligatures no-contextual oldstyle-nums tabular-nums stacked-fractions ordinal slashed-zero ruby proportional-width jis04 stylistic(fancy) styleset(one,two) historical-forms swash(flow) super emoji;font-language-override:'TRK ';font-size-adjust:cap-height calc(0.3 + 0.2)"><div id=c style="font-variant:inherit;font-language-override:inherit;font-size-adjust:inherit"></div><div id=i style="font-variant:initial;font-language-override:initial;font-size-adjust:initial"></div></div>"#,
    );
    update(&mut owner);
    let (p, c, i) = (
        computed_style(&owner, "p").GetFontDescription(),
        computed_style(&owner, "c").GetFontDescription(),
        computed_style(&owner, "i").GetFontDescription(),
    );
    assert_eq!(p.VariantCaps(), FontVariantCaps::kSmallCaps);
    assert_eq!(
        p.GetVariantLigatures(),
        VariantLigatures {
            common: LigaturesState::kDisabledLigaturesState,
            discretionary: LigaturesState::kEnabledLigaturesState,
            historical: LigaturesState::kEnabledLigaturesState,
            contextual: LigaturesState::kDisabledLigaturesState
        }
    );
    let numeric = p.VariantNumeric();
    assert_eq!(numeric.NumericFigureValue(), NumericFigure::kOldstyleNums);
    assert_eq!(numeric.NumericSpacingValue(), NumericSpacing::kTabularNums);
    assert_eq!(
        numeric.NumericFractionValue(),
        NumericFraction::kStackedFractions
    );
    assert_eq!(numeric.OrdinalValue(), Ordinal::kOrdinalOn);
    assert_eq!(numeric.SlashedZeroValue(), SlashedZero::kSlashedZeroOn);
    let east = p.VariantEastAsian();
    assert_eq!(east.Form(), EastAsianForm::kJis04);
    assert_eq!(east.Width(), EastAsianWidth::kProportionalWidth);
    assert!(east.Ruby());
    let alternates = p.FontVariantAlternatesValue().unwrap();
    assert!(alternates.HistoricalForms());
    assert_eq!(alternates.Styleset().len(), 2);
    assert_eq!(unsafe { &*alternates.Stylistic() }.Utf8(), "fancy");
    assert_eq!(unsafe { &*alternates.Swash() }.Utf8(), "flow");
    assert_eq!(
        p.VariantPosition(),
        FontVariantPosition::kSuperVariantPosition
    );
    assert_eq!(p.FontLanguageOverride().Utf8(), "TRK");
    assert_eq!(p.SizeAdjust().GetMetric(), FontSizeAdjustMetric::kCapHeight);
    assert_eq!(p.SizeAdjust().Value(), 0.5);
    assert_eq!(p.VariantCaps(), c.VariantCaps());
    assert_eq!(p.GetVariantLigatures(), c.GetVariantLigatures());
    assert_eq!(p.VariantNumeric(), c.VariantNumeric());
    assert_eq!(p.VariantEastAsian(), c.VariantEastAsian());
    assert!(std::sync::Arc::ptr_eq(
        p.FontVariantAlternatesValue().unwrap(),
        c.FontVariantAlternatesValue().unwrap()
    ));
    assert_eq!(p.SizeAdjust(), c.SizeAdjust());
    assert_eq!(p.FontLanguageOverride(), c.FontLanguageOverride());
    assert_eq!(i.VariantCaps(), FontVariantCaps::kCapsNormal);
    assert_eq!(i.GetVariantLigatures(), VariantLigatures::default());
    assert!(i.VariantNumeric().IsAllNormal() && i.VariantEastAsian().IsAllNormal());
    assert!(i.FontVariantAlternatesValue().is_none());
    assert!(!i.HasSizeAdjust());
    assert!(i.FontLanguageOverride().empty());
}
#[test]
fn font_shorthand_resets_every_stable_font_longhand() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        r#"<div id=a style="font-variant:all-small-caps no-common-ligatures tabular-nums jis78 historical-forms sub emoji;font-size-adjust:from-font;font-language-override:'ENG';font-feature-settings:'liga' 0;font-variation-settings:'wght' 620;font-kerning:none;font-optical-sizing:none;font:italic small-caps bold condensed 20px/1.5 'Example',serif"></div><div id=p style="font:16px monospace"><div id=c style="font:inherit"></div><div id=i style="font:initial"></div></div>"#,
    );
    update(&mut owner);
    let a = computed_style(&owner, "a").GetFontDescription();
    assert_eq!(a.ComputedSize(), 20.0);
    assert_eq!(a.Weight().ToFloat(), 700.0);
    assert_eq!(a.Stretch().ToFloat(), 75.0);
    assert_eq!(a.Style().ToFloat(), 14.0);
    assert_eq!(
        a.GetStyleSyntax(),
        font_contracts::description::StyleSyntax::kItalicKeyword
    );
    assert_eq!(
        computed_style(&owner, "a").LineHeight().PercentValue(),
        150.0
    );
    assert_eq!(a.Family().FamilyName().Utf8(), "Example");
    assert_eq!(a.VariantCaps(), FontVariantCaps::kSmallCaps);
    assert_eq!(a.GetVariantLigatures(), VariantLigatures::default());
    assert!(a.VariantNumeric().IsAllNormal() && a.VariantEastAsian().IsAllNormal());
    assert!(a.FontVariantAlternatesValue().is_none());
    assert_eq!(
        a.VariantPosition(),
        FontVariantPosition::kNormalVariantPosition
    );
    assert_eq!(
        a.VariantEmoji(),
        font_contracts::description::FontVariantEmoji::kNormalVariantEmoji
    );
    assert!(!a.HasSizeAdjust());
    assert!(a.FontLanguageOverride().empty());
    assert_eq!(a.FeatureSettings().unwrap().size(), 0);
    assert!(a.VariationSettings().is_none());
    assert_eq!(
        a.GetKerning(),
        font_contracts::description::Kerning::kAutoKerning
    );
    assert_eq!(
        a.FontOpticalSizing(),
        font_contracts::description::OpticalSizing::kAutoOpticalSizing
    );
    assert!(
        computed_style(&owner, "p").GetFontDescription()
            == computed_style(&owner, "c").GetFontDescription()
    );
    assert_eq!(
        computed_style(&owner, "i")
            .GetFontDescription()
            .VariantCaps(),
        FontVariantCaps::kCapsNormal
    );
}
#[test]
fn invalid_font_grammar_is_rejected_atomically_and_canonicalized() {
    for (id, text) in [
        (
            CSSPropertyID::kFontVariantLigatures,
            "common-ligatures no-common-ligatures",
        ),
        (
            CSSPropertyID::kFontVariantNumeric,
            "lining-nums oldstyle-nums",
        ),
        (CSSPropertyID::kFontVariantEastAsian, "jis78 jis90"),
        (CSSPropertyID::kFontVariantCaps, "small-caps all-small-caps"),
        (
            CSSPropertyID::kFontVariantAlternates,
            "stylistic(a) stylistic(b)",
        ),
        (CSSPropertyID::kFontVariantAlternates, "swash(a,b)"),
        (CSSPropertyID::kFontVariantAlternates, "styleset()"),
        (
            CSSPropertyID::kFontVariantAlternates,
            "styleset(ident(foo))",
        ),
        (CSSPropertyID::kFontVariantAlternates, "annotation(initial)"),
        (CSSPropertyID::kFontLanguageOverride, "'ABCDE'"),
        (CSSPropertyID::kFontLanguageOverride, "'é'"),
        (CSSPropertyID::kFontLanguageOverride, "'   '"),
        (CSSPropertyID::kFontSizeAdjust, "-0.5"),
        (CSSPropertyID::kFont, "all-small-caps 12px serif"),
        (CSSPropertyID::kFont, "12px"),
        (CSSPropertyID::kFont, "12px/ serif"),
        (CSSPropertyID::kFontVariant, "normal ordinal"),
    ] {
        let err = ParseProperty(
            id,
            &String::from(text),
            false,
            CSSParserMode::kHTMLStandardMode,
        )
        .err()
        .unwrap();
        assert_eq!(err.kind, PropertyParseErrorKind::Invalid, "{text}");
    }
    let parsed = ParseProperty(
        CSSPropertyID::kFontVariantEastAsian,
        &String::from("ruby full-width jis90"),
        false,
        CSSParserMode::kHTMLStandardMode,
    )
    .unwrap();
    assert_eq!(parsed[0].Value().CssText().Utf8(), "jis90 full-width ruby");
    let parsed = ParseProperty(
        CSSPropertyID::kFontVariantAlternates,
        &String::from(
            "swash(flow) historical-forms historical-forms stylistic(fancy) styleset(one,two)",
        ),
        false,
        CSSParserMode::kHTMLStandardMode,
    )
    .unwrap();
    assert_eq!(
        parsed[0].Value().CssText().Utf8(),
        "stylistic(fancy) historical-forms styleset(one, two) swash(flow)"
    );
    let parsed = ParseProperty(
        CSSPropertyID::kFont,
        &String::from("0 serif"),
        false,
        CSSParserMode::kHTMLStandardMode,
    )
    .unwrap();
    assert_eq!(parsed.len(), 19);
}

#[test]
fn font_weight_computes_numeric_primitives_before_clamping() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        r#"<div id=box style="--weight:700;font-weight:clamp(400,var(--weight,400),700)">
             <span id=child style="font-weight:inherit"></span>
             <span id=fraction style="font-weight:calc(350 + 125.5)"></span>
             <span id=low style="font-weight:calc(-10)"></span>
             <span id=high style="font-weight:calc(1200)"></span>
           </div>"#,
    );
    update(&mut owner);
    for (id, weight) in [
        ("box", 700.0),
        ("child", 700.0),
        ("fraction", 475.5),
        ("low", 1.0),
        ("high", 1000.0),
    ] {
        let font = computed_style(&owner, id).GetFontDescription();
        assert_eq!(font.Weight().ToFloat(), weight, "{id}");
    }
}

#[test]
fn core_font_and_text_longhands_reach_computed_style_and_inherit() {
    use font_contracts::description::{
        FontSmoothingMode, GenericFamilyType, StyleSyntax, TextRenderingMode,
    };
    use font_contracts::description::FontOrientation;
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        r#"<div id=p style="font-family:'Example',serif,monospace;font-size:large;font-weight:550;font-style:oblique 0.125turn;text-rendering:optimizeLegibility;-webkit-font-smoothing:antialiased;writing-mode:vertical-rl;text-orientation:upright;word-break:auto-phrase;letter-spacing:10%;word-spacing:calc(2px + 20%)"><div id=c style="font-size:200%;font-weight:bolder"></div><div id=i style="font-family:initial;font-size:initial;font-style:initial;text-rendering:initial;-webkit-font-smoothing:initial;text-orientation:initial;word-break:initial;letter-spacing:initial;word-spacing:normal"></div></div>"#,
    );
    update(&mut owner);
    let (p, c, i) = (
        computed_style(&owner, "p"),
        computed_style(&owner, "c"),
        computed_style(&owner, "i"),
    );
    let (pd, cd, id) = (
        p.GetFontDescription(),
        c.GetFontDescription(),
        i.GetFontDescription(),
    );
    assert_eq!(pd.Family().ToString(), "Example, serif, monospace");
    assert_eq!(pd.GenericFamily(), GenericFamilyType::kMonospaceFamily);
    assert!(!pd.IsMonospace());
    assert_eq!(cd.GenericFamily(), pd.GenericFamily());
    assert_eq!(pd.SpecifiedSize(), 18.0);
    assert_eq!(pd.KeywordSize(), 5);
    assert!(!pd.IsAbsoluteSize());
    assert_eq!(cd.SpecifiedSize(), 36.0);
    assert_eq!(cd.KeywordSize(), 0);
    assert!(!cd.IsAbsoluteSize());
    assert_eq!(cd.Weight().ToFloat(), 900.0);
    assert_eq!(pd.Style().ToFloat(), 45.0);
    assert_eq!(pd.GetStyleSyntax(), StyleSyntax::kExplicitAngle);
    assert_eq!(cd.GetStyleSyntax(), StyleSyntax::kExplicitAngle);
    assert_eq!(pd.TextRendering(), TextRenderingMode::kOptimizeLegibility);
    assert_eq!(cd.TextRendering(), pd.TextRendering());
    assert_eq!(pd.FontSmoothing(), FontSmoothingMode::kAntialiased);
    assert_eq!(cd.FontSmoothing(), pd.FontSmoothing());
    assert_eq!(pd.Orientation(), FontOrientation::kVerticalUpright);
    assert_eq!(cd.Orientation(), FontOrientation::kVerticalUpright);
    assert_eq!(p.WordBreak(), style_values::EWordBreak::kAutoPhrase);
    assert_eq!(c.WordBreak(), p.WordBreak());
    assert_eq!(p.ComputedLetterSpacing().PercentValue(), 10.0);
    assert!((p.LetterSpacing() - 1.8).abs() < 0.001);
    assert!((c.LetterSpacing() - 3.6).abs() < 0.001);
    assert!((p.WordSpacing() - 5.6).abs() < 0.001);
    assert!((c.WordSpacing() - 9.2).abs() < 0.001);
    assert_eq!(id.GenericFamily(), GenericFamilyType::kStandardFamily);
    assert_eq!(id.SpecifiedSize(), 16.0);
    assert_eq!(id.KeywordSize(), 4);
    assert_eq!(id.Style().ToFloat(), 0.0);
    assert_eq!(id.TextRendering(), TextRenderingMode::kAutoTextRendering);
    assert_eq!(id.FontSmoothing(), FontSmoothingMode::kAutoSmoothing);
    assert_eq!(id.Orientation(), FontOrientation::kVerticalMixed);
    assert_eq!(i.WordBreak(), style_values::EWordBreak::kNormal);
    assert_eq!(i.LetterSpacing(), 0.0);
    assert_eq!(i.WordSpacing(), 0.0);
}

#[test]
fn font_size_keywords_use_chromium_table_and_preserve_absolute_metadata() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        r#"<div id=mono style="font-family:monospace;font-size:large"></div>
            <div id=quoted style="font-family:'monospace';font-size:large"></div>
            <div id=list style="font-family:monospace,serif;font-size:large"></div>
            <div id=xs style="font-size:x-small"></div><div id=xxl style="font-size:xx-large"></div><div id=xxxl style="font-size:-webkit-xxx-large"></div><div id=p style="font-size:20px;font-style:italic"><div id=c style="font-size:smaller;font-style:inherit;font-weight:lighter"></div><div id=r style="font-size:2em"></div></div>"#,
    );
    update(&mut owner);
    for (name, size, keyword) in [
        ("xs", 10.0, 2),
        ("xxl", 32.0, 7),
        ("xxxl", 48.0, 8),
        ("mono", 16.0, 5),
        ("quoted", 18.0, 5),
        ("list", 18.0, 5),
    ] {
        let d = computed_style(&owner, name).GetFontDescription();
        assert_eq!(d.SpecifiedSize(), size);
        assert_eq!(d.KeywordSize(), keyword);
        assert!(!d.IsAbsoluteSize());
    }
    for name in ["p", "c", "r"] {
        assert!(computed_style(&owner, name)
            .GetFontDescription()
            .IsAbsoluteSize());
    }
    assert!(
        (computed_style(&owner, "c")
            .GetFontDescription()
            .SpecifiedSize()
            - 20.0 / 1.2)
            .abs()
            < 0.001
    );
    assert_eq!(
        computed_style(&owner, "r")
            .GetFontDescription()
            .SpecifiedSize(),
        40.0
    );
    assert_eq!(
        computed_style(&owner, "c")
            .GetFontDescription()
            .GetStyleSyntax(),
        font_contracts::description::StyleSyntax::kItalicKeyword
    );
    assert_eq!(
        computed_style(&owner, "c")
            .GetFontDescription()
            .Weight()
            .ToFloat(),
        100.0
    );
}

#[test]
fn oblique_angles_are_typed_and_invalid_ranges_are_rejected() {
    for text in [
        "oblique 91deg",
        "oblique -91deg",
        "oblique .5turn",
        "oblique 5px",
        "oblique 1deg 2deg",
    ] {
        assert!(
            ParseProperty(
                CSSPropertyID::kFontStyle,
                &String::from(text),
                false,
                CSSParserMode::kHTMLStandardMode
            )
            .is_err(),
            "{text}"
        );
    }
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        r#"<div id=a style="font-style:oblique calc(10deg + 20deg)"></div><div id=b style="font-style:oblique"></div>"#,
    );
    update(&mut owner);
    assert_eq!(
        computed_style(&owner, "a")
            .GetFontDescription()
            .Style()
            .ToFloat(),
        30.0
    );
    assert_eq!(
        computed_style(&owner, "a")
            .GetFontDescription()
            .GetStyleSyntax(),
        font_contracts::description::StyleSyntax::kExplicitAngle
    );
    assert_eq!(
        computed_style(&owner, "b")
            .GetFontDescription()
            .Style()
            .ToFloat(),
        14.0
    );
    assert_eq!(
        computed_style(&owner, "b")
            .GetFontDescription()
            .GetStyleSyntax(),
        font_contracts::description::StyleSyntax::kImplicitAngle
    );
}

#[test]
fn math_size_resolves_depth_changes_in_style_without_a_font_service() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        r#"<div style="font-size:20px">
            <div id="deep" style="font-size:math;math-depth:2">
                <div id="back" style="math-depth:0;font-size:math"></div>
                <div id="fixed" style="math-depth:3;font-size:11px"></div>
                <div id="same" style="math-depth:3;font-size:inherit"></div>
            </div>
        </div>"#,
    );
    update(&mut owner);
    let deep = computed_style(&owner, "deep");
    assert!(deep.HasGlyphRelativeUnits());
    let size = deep.GetFontDescription().SpecifiedSize();
    assert!((size - 20. * 0.71 * 0.71).abs() < 0.0001);
    assert!((computed_style(&owner, "back").ComputedFontSize() - 20.).abs() < 0.0001);
    assert_eq!(computed_style(&owner, "fixed").ComputedFontSize(), 11.);
    assert_eq!(computed_style(&owner, "same").ComputedFontSize(), size);
}

use style::testing::StyleEngineTesting as _;
