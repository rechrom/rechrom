//! A trusted host binds the script, not a page with a matching ID.
#[path = "support/test_thread.rs"]
mod test_thread;
use browser::{page::PageHostInput, BrowserContext, Page};
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use std::{cell::Cell, rc::Rc, time::Duration};

fn make_page(context: &BrowserContext) -> Page {
    let allocator = context.memory_allocator.child("Page");
    let rendering = browser::PageRendering::default_in(
        &allocator,
        context.options.fonts.render,
        Some(browser::InteractionModule::default()),
    );
    let mut config = browser::PageConfig::new(context, 320., 240., rendering);
    config.allocator = Some(allocator);
    config.scripts = browser::ScriptConfig::Enabled;
    Page::new(config).unwrap()
}

fn data_url(html: &str) -> String {
    format!(
        "data:text/html,{}",
        html.replace('<', "%3C").replace('>', "%3E")
    )
}

fn open(page: &mut Page, value: &str) {
    let html = format!(
        r#"<input id="field" value="{value}"><script id="other"></script>
        <script type="application/x-rechrom-rust" id="external" src="ignored"></script>
        <div id="slot"></div>
        <script type="application/x-rechrom-rust" id="controls"></script>"#
    );
    page.Navigate(&data_url(&html)).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while page.IsLoading() {
        assert!(std::time::Instant::now() < deadline);
        page.RunFor(Duration::from_millis(1)).unwrap();
    }
}

#[test]
fn native_entry_is_typed_once_per_document_and_independent_of_the_vm() {
    test_thread::run(|| {
        let context = BrowserContext {
            script: None,
            ..Default::default()
        };
        let mut page = make_page(&context);
        for value in ["first", "second"] {
            open(&mut page, value);
            assert!(!page.Evaluate("1", "probe").unwrap().Succeeded());
            for id in ["", "field", "other", "external"] {
                let result = page.Apply(PageHostInput::RegisterNativeScript(id, |_| {
                    panic!("invalid entry")
                }));
                assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::InvalidInput);
            }
            let calls = Rc::new(Cell::new(0));
            for _ in 0..2 {
                let count = calls.clone();
                page.Apply(PageHostInput::RegisterNativeScript(
                    "controls",
                    move |window| {
                        let field = window.document().get_element_by_id("field").unwrap();
                        assert_eq!(field.value().as_deref(), Some(value));
                        count.set(count.get() + 1);
                        Ok(())
                    },
                ))
                .unwrap();
            }
            assert_eq!(calls.get(), 1);
        }
    });
}

#[test]
fn js_and_rust_listeners_share_one_event_and_registration_order() {
    test_thread::run(|| {
        let context = BrowserContext::default();
        let mut page = make_page(&context);
        open(&mut page, "initial");
        assert!(page.Evaluate(
            "const field = document.getElementById('field'); field.addEventListener('click', () => { field.value = 'before'; });",
            "before"
        ).unwrap().Succeeded());
        let called = Rc::new(Cell::new(false));
        let observed = called.clone();
        page.Apply(PageHostInput::RegisterNativeScript(
            "controls",
            move |window| {
                let field = window.document().get_element_by_id("field").unwrap();
                field.add_event_listener("click", move |event| {
                    assert!(!event.is_trusted());
                    let target = event.closest_html_element("input").unwrap();
                    assert_eq!(target.value().as_deref(), Some("before"));
                    event.prevent_default();
                    observed.set(true);
                })
            },
        ))
        .unwrap();
        assert!(page.Evaluate(
            "let seen = false; field.addEventListener('click', e => { seen = e.defaultPrevented; });
             if (field.dispatchEvent(new MouseEvent('click', {cancelable:true})) || !seen) throw Error('event not canceled');",
            "after"
        ).unwrap().Succeeded());
        assert!(called.get());
    });
}

#[test]
fn native_script_shares_the_editor_but_cannot_focus_a_replacement_document() {
    use interaction::queries::TextControlSelectionSnapshot;
    test_thread::run(|| {
        let mut page = make_page(&BrowserContext::default());
        open(&mut page, "a🙂b");
        let saved = Rc::new(Cell::new(None));
        let result = saved.clone();
        page.Apply(PageHostInput::RegisterNativeScript("controls", move |window| {
            result.set(window.document().get_element_by_id("field"));
            Ok(())
        }))
        .unwrap();
        let field = saved.take().unwrap();
        let range = TextControlSelectionSnapshot { start: 1, end: 3, backward: true };
        field.focus();
        field.set_selection_range(range);
        assert!(field.is_focused());
        assert_eq!(field.selection_range(), Some(range));
        assert!(page.Evaluate(
            "const input = document.getElementById('field');
             if (document.activeElement !== input || input.selectionStart !== 1 ||
                 input.selectionEnd !== 3 || input.selectionDirection !== 'backward')
                 throw Error('native and JS selection differ');",
            "selection"
        ).unwrap().Succeeded());

        open(&mut page, "replacement");
        field.focus();
        field.set_selection_range(range);
        assert!(!field.is_focused());
        assert_eq!(field.selection_range(), None);
        assert_ne!(page.FocusedNodeId(), page.Query().ElementById("field", None).map(dom::Element::Id));
    });
}

#[test]
fn registration_waits_for_the_parser_and_starts_only_once() {
    test_thread::run(|| {
        let context = BrowserContext {
            script: None,
            ..Default::default()
        };
        let mut page = make_page(&context);
        let html = format!(
            r#"<input id="field" value="first">{}<script type="application/x-rechrom-rust" id="controls"></script>"#,
            "<p>chunk</p>".repeat(64)
        );
        page.Open(&data_url(&html), 64, 4).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !page.HasCommittedDocument() {
            assert!(std::time::Instant::now() < deadline);
            page.RunTask().unwrap();
        }
        assert!(page.Query().ElementById("controls", None).is_none());
        let called = Rc::new(Cell::new(false));
        let observed = called.clone();
        page.Apply(PageHostInput::RegisterNativeScript(
            "controls",
            move |window| {
                let field = window.document().get_element_by_id("field").unwrap();
                assert_eq!(field.value().as_deref(), Some("first"));
                assert!(!observed.replace(true));
                Ok(())
            },
        ))
        .unwrap();
        page.Apply(PageHostInput::RegisterNativeScript("controls", |_| {
            panic!("duplicate pending")
        }))
        .unwrap();
        assert!(!called.get());
        while page.IsLoading() {
            assert!(std::time::Instant::now() < deadline);
            page.RunTask().unwrap();
        }
        assert!(called.get());
        page.Apply(PageHostInput::RegisterNativeScript("controls", |_| {
            panic!("already started")
        }))
        .unwrap();
    });
}

#[test]
fn a_pending_entry_expires_with_its_document() {
    test_thread::run(|| {
        let context = BrowserContext::default();
        let mut page = make_page(&context);
        open(&mut page, "first");
        let lifetime = Rc::new(());
        let retired = Rc::downgrade(&lifetime);
        page.Apply(PageHostInput::RegisterNativeScript("late", move |_| {
            drop(lifetime);
            panic!("old document's capability")
        }))
        .unwrap();
        assert!(retired.upgrade().is_some());
        open(&mut page, "second");
        assert!(retired.upgrade().is_none());
        let called = Rc::new(Cell::new(false));
        let observed = called.clone();
        page.Apply(PageHostInput::RegisterNativeScript("late", move |_| {
            observed.set(true);
            Ok(())
        }))
        .unwrap();
        let slot = page.Query().ElementById("slot", None).unwrap();
        page.Apply(PageHostInput::DocumentMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetInnerHTML,
            target_node_id: slot.Id(),
            value: r#"<script type="application/x-rechrom-rust" id="late"></script>"#.into(),
            ..Default::default()
        }))
        .unwrap();
        assert!(called.get());
    });
}
