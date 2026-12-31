//! A trusted host binds the script, not a page with a matching ID.
#[path = "support/test_thread.rs"]
mod test_thread;
use browser::{BrowserContext, Page};
use std::{cell::Cell, rc::Rc, time::Duration};

fn open(page: &mut Page, value: &str) {
    let html = format!(
        r#"<input id="field" value="{value}"><script id="other"></script>
        <script type="application/x-rechrom-rust" id="controls"></script>"#
    );
    page.Navigate(&format!(
        "data:text/html,{}",
        html.replace('<', "%3C").replace('>', "%3E")
    ))
    .unwrap();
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
        let allocator = context.memory_allocator.child("Page");
        let rendering = browser::PageRendering::default_in(
            &allocator,
            context.options.fonts.render,
            Some(browser::InteractionModule::default()),
        );
        let mut config = browser::PageConfig::new(&context, 320., 240., rendering);
        config.allocator = Some(allocator);
        config.scripts = browser::ScriptConfig::Enabled;
        let mut page = Page::new(config).unwrap();
        for value in ["first", "second"] {
            open(&mut page, value);
            assert!(!page.Evaluate("1", "probe").unwrap().Succeeded());
            assert!(page
                .RunNativeScript("other", |_| panic!("wrong type"))
                .is_err());
            assert!(page
                .RunNativeScript("missing", |_| panic!("missing"))
                .is_err());
            let calls = Cell::new(0);
            for _ in 0..2 {
                page.RunNativeScript("controls", |window| {
                    let field = window.document().get_element_by_id("field").unwrap();
                    assert_eq!(field.value().as_deref(), Some(value));
                    calls.set(calls.get() + 1);
                    Ok(())
                })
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
        let allocator = context.memory_allocator.child("Page");
        let rendering = browser::PageRendering::default_in(
            &allocator,
            context.options.fonts.render,
            Some(browser::InteractionModule::default()),
        );
        let mut config = browser::PageConfig::new(&context, 320., 240., rendering);
        config.allocator = Some(allocator);
        config.scripts = browser::ScriptConfig::Enabled;
        let mut page = Page::new(config).unwrap();
        open(&mut page, "initial");
        assert!(page.Evaluate(
            "const field = document.getElementById('field'); field.addEventListener('click', () => { field.value = 'before'; });",
            "before"
        ).unwrap().Succeeded());
        let called = Rc::new(Cell::new(false));
        page.RunNativeScript("controls", |window| {
            let field = window.document().get_element_by_id("field").unwrap();
            let called = called.clone();
            field.add_event_listener("click", move |event| {
                assert!(!event.is_trusted());
                let target = event.closest_html_element("input").unwrap();
                assert_eq!(target.value().as_deref(), Some("before"));
                event.prevent_default();
                called.set(true);
            })
        })
        .unwrap();
        assert!(page.Evaluate(
            "let seen = false; field.addEventListener('click', e => { seen = e.defaultPrevented; });
             if (field.dispatchEvent(new MouseEvent('click', {cancelable:true})) || !seen) throw Error('event not canceled');",
            "after"
        ).unwrap().Succeeded());
        assert!(called.get());
    });
}
