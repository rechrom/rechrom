// layout_style declares untranslated symbols that layout_base provides at link time.
use layout_base as _;
// CSSParserContext over the real ParserDocument, CSSUseCounter, execution
// context and URL values, as Blink's css_parser_context_test.cc. Ported from
// the mock-platform tests deleted in 26e0dee6.
// cpp: third_party/blink/renderer/core/css/parser/css_parser_context.cc

use foundation::css_use_counter::{CSSParserFeature, CSSUseCounter};
use foundation::{CSSPropertyID, String};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use style_parser::css_parser_context::{
    CSSParserContext, DocumentHandle, DocumentSnapshot, ExecutionContextSnapshot, Feature,
    ParserDocument, ParserModeOverridingScope, SecureContextMode, StrictCSSParserContext,
};
use style_parser::css_parser_mode::CSSParserMode;
use style_parser::css_resource_fetch_restriction::ResourceFetchRestriction;
use style_parser::production_css_execution_context::{
    CSSReferrerPolicy, ProductionCSSDOMWrapperWorld, ProductionCSSExecutionContext,
    ProductionCSSReferrer,
};
use style_parser::production_css_value::ProductionURL;

/// The Document facet CSSParserContext reads, with its own UseCounter and an
/// attached ExecutionContext that owns a separate deprecation counter.
struct TestDocument {
    handle: DocumentHandle,
    counters: Rc<CSSUseCounter>,
    execution: Rc<ProductionCSSExecutionContext>,
}

fn document(sanitization: bool) -> TestDocument {
    let counters = Rc::new(CSSUseCounter::default());
    let execution = ProductionCSSExecutionContext::new(
        7,
        Arc::new(AtomicBool::new(true)),
        SecureContextMode::kSecureContext,
        Rc::new(CSSUseCounter::default()),
    );
    let handle = Rc::new(ParserDocument::new(
        Rc::new(RefCell::new(Rc::downgrade(&execution))),
        Rc::new(Cell::new(true)),
        counters.clone(),
        sanitization,
    ));
    TestDocument {
        handle,
        counters,
        execution,
    }
}

fn world() -> Rc<ProductionCSSDOMWrapperWorld> {
    Rc::new(ProductionCSSDOMWrapperWorld {
        identity: 3,
        world_id: 1,
    })
}

fn referrer(value: &str) -> ProductionCSSReferrer {
    ProductionCSSReferrer {
        referrer: String::from(value),
        policy: CSSReferrerPolicy::StrictOriginWhenCrossOrigin,
    }
}

fn context(
    document: Option<&DocumentHandle>,
    world: Option<Rc<ProductionCSSDOMWrapperWorld>>,
) -> CSSParserContext {
    CSSParserContext::new(
        ProductionURL::FromString("https://example.test/base/sheet.css"),
        false,
        Some(String::from("legacy")),
        CSSParserMode::kHTMLQuirksMode,
        referrer("https://example.test/"),
        true,
        SecureContextMode::kSecureContext,
        world,
        document,
        ResourceFetchRestriction::kOnlyDataUrls,
    )
}

#[test]
fn copy_equality_weak_document_and_world_identity() {
    let document = document(true);
    let world = world();
    let source = context(Some(&document.handle), Some(world.clone()));
    source.SetIsAdRelated();
    let copy = CSSParserContext::CopyWithDocument(&source, None);
    // cpp: css_parser_context.cc operator== deliberately excludes document_.
    assert!(source == copy);
    assert!(copy.IsAdRelated());
    assert!(source.IsDocumentHandleEqual(Some(&document.handle)));
    assert!(!copy.IsDocumentHandleEqual(Some(&document.handle)));
    assert!(copy.IsDocumentHandleEqual(None));
    // Same world contents in a different allocation is a different world.
    let different_world = context(Some(&document.handle), Some(self::world()));
    different_world.SetIsAdRelated();
    assert!(source != different_world);
    assert!(source.IsForMarkupSanitization());
    assert_eq!(source.GetExecutionContext().unwrap().DocumentIdentity(), 7);
    let import = CSSParserContext::CopyForImport(
        &source,
        ProductionURL::FromString("https://example.test/import.css"),
        true,
        referrer("https://example.test/base/sheet.css"),
        Some(String::from("import encoding")),
        Some(&document.handle),
    );
    assert_eq!(
        import.BaseURL(),
        &ProductionURL::FromString("https://example.test/import.css")
    );
    assert!(import.IsOriginClean());
    // CSSParserIgnoreCharsetForURLs is enabled: the charset is not retained.
    assert_eq!(import.Charset(), &None);
    assert_eq!(import.Mode(), source.Mode());
    assert!(import.IsAdRelated());
    assert_eq!(
        import.ResourceFetchRestriction(),
        ResourceFetchRestriction::kOnlyDataUrls
    );
    assert!(Rc::ptr_eq(import.JavascriptWorld().unwrap(), &world));
    let TestDocument {
        handle,
        counters,
        execution,
    } = document;
    drop(handle);
    drop((counters, execution));
    assert!(source.GetDocument().is_none());
    assert!(!source.IsUseCounterRecordingEnabled());
    assert!(!source.IsForMarkupSanitization());
    assert!(source.IsDocumentHandleEqual(None));
}

#[test]
fn url_dispatch_distinguishes_null_empty_and_ignores_charset() {
    let context = context(None, None);
    assert_eq!(context.Charset(), &None);
    let null = String::default();
    let empty = String::from("");
    assert_eq!(context.CompleteURL(&null), ProductionURL::Null);
    assert_eq!(context.CompleteNonEmptyURL(&null), ProductionURL::Null);
    assert_eq!(
        context.CompleteNonEmptyURL(&empty),
        ProductionURL::Value(String::from(""))
    );
    assert_eq!(
        context.CompleteURL(&String::from("relative.png")),
        ProductionURL::FromString("https://example.test/base/relative.png")
    );
    assert_eq!(
        context.CompleteURL(&String::from("https://other.test/a.png")),
        ProductionURL::FromString("https://other.test/a.png")
    );
}

#[test]
fn counters_obey_mode_document_and_nested_mode_restore() {
    let document = document(false);
    let context = context(Some(&document.handle), None);
    assert!(context.IsUseCounterRecordingEnabled());
    context.CountWebFeature(Feature::Rule);
    context.CountProperty(CSSPropertyID::kColor);
    context.CountDeprecation(Feature::ContainerStyleQuery);
    assert!(document.counters.IsCounted(CSSParserFeature::Rule));
    assert!(document.counters.IsPropertyCounted(CSSPropertyID::kColor));
    // Deprecation::CountDeprecation goes to the ExecutionContext's counter.
    assert!(document
        .execution
        .UseCounter()
        .IsCounted(CSSParserFeature::ContainerStyleQuery));
    assert!(!document.counters.IsCounted(CSSParserFeature::ContainerStyleQuery));
    {
        // UA sheets are not counted (css_parser_mode.h IsUseCounterEnabledForMode).
        let _scope = ParserModeOverridingScope::new(&context, CSSParserMode::kUASheetMode);
        assert!(!context.IsUseCounterRecordingEnabled());
        context.CountWebFeature(Feature::Property);
        context.CountProperty(CSSPropertyID::kWidth);
        context.CountDeprecation(Feature::ContainerRangeSyntax);
        {
            let _nested =
                ParserModeOverridingScope::new(&context, CSSParserMode::kCSSFontFaceRuleMode);
            assert!(context.IsUseCounterRecordingEnabled());
            assert!(!context.InElementContext());
        }
        assert_eq!(context.Mode(), CSSParserMode::kUASheetMode);
    }
    assert_eq!(context.Mode(), CSSParserMode::kHTMLQuirksMode);
    assert!(context.InElementContext());
    assert!(!document.counters.IsCounted(CSSParserFeature::Property));
    assert!(!document.counters.IsPropertyCounted(CSSPropertyID::kWidth));
    assert!(!document
        .execution
        .UseCounter()
        .IsCounted(CSSParserFeature::ContainerRangeSyntax));
    // A document-less copy records nothing.
    let documentless = CSSParserContext::CopyWithDocument(&context, None);
    assert!(!documentless.IsUseCounterRecordingEnabled());
    documentless.CountWebFeature(Feature::ContainerRangeSyntax);
    documentless.CountDeprecation(Feature::ContainerRangeSyntax);
    assert!(!document.counters.IsCounted(CSSParserFeature::ContainerRangeSyntax));
    assert!(!document
        .execution
        .UseCounter()
        .IsCounted(CSSParserFeature::ContainerRangeSyntax));
}

#[test]
fn constructors_and_strict_pool_preserve_source_inputs() {
    let document = document(false);
    let snapshot = DocumentSnapshot {
        document: document.handle.clone(),
        base_url: ProductionURL::FromString("https://example.test/document.html"),
        in_quirks_mode: true,
        is_html_document: false,
        referrer_policy: CSSReferrerPolicy::SameOrigin,
        execution_context: None,
    };
    let context = CSSParserContext::FromDocument(&snapshot);
    assert_eq!(context.Mode(), CSSParserMode::kHTMLQuirksMode);
    assert!(!context.IsHTMLDocument());
    // Without an execution context the document is insecure and worldless.
    assert!(!context.IsSecureContext());
    assert!(context.GetReferrer().referrer.IsNull());
    assert_eq!(context.GetReferrer().policy, CSSReferrerPolicy::SameOrigin);
    assert!(context.JavascriptWorld().is_none());
    assert!(context.IsDocumentHandleEqual(Some(&document.handle)));
    assert_eq!(
        context.BaseURL(),
        &ProductionURL::FromString("https://example.test/document.html")
    );
    let execution = ExecutionContextSnapshot {
        url: ProductionURL::FromString("https://user:pass@example.test/worker.js#frag"),
        referrer_policy: CSSReferrerPolicy::Origin,
        secure_context_mode: SecureContextMode::kSecureContext,
        world: Some(world()),
        local_dom_window_document: None,
    };
    let worker = CSSParserContext::FromExecutionContext(&execution);
    assert!(worker.IsHTMLDocument());
    assert!(worker.IsSecureContext());
    assert_eq!(worker.Mode(), CSSParserMode::kHTMLStandardMode);
    assert!(worker.GetDocument().is_none());
    // KURL::StrippedForUseAsReferrer drops credentials and the fragment.
    assert_eq!(
        worker.GetReferrer().referrer.Utf8(),
        "https://example.test/worker.js"
    );
    assert_eq!(worker.GetReferrer().policy, CSSReferrerPolicy::Origin);
    let secure = StrictCSSParserContext(SecureContextMode::kSecureContext);
    assert!(Rc::ptr_eq(
        &secure,
        &StrictCSSParserContext(SecureContextMode::kSecureContext)
    ));
    let insecure = StrictCSSParserContext(SecureContextMode::kInsecureContext);
    assert!(!Rc::ptr_eq(&secure, &insecure));
    assert!(secure.IsSecureContext());
    assert!(!insecure.IsSecureContext());
    assert_eq!(secure.Mode(), CSSParserMode::kHTMLStandardMode);
}
