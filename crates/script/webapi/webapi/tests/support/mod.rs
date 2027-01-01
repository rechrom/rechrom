use dom::dom_mutation::ApplyDOMMutations;
use javascript::{
    javascript_runtime::JavaScriptRuntime, quickjs_javascript_runtime::QuickJsJavaScriptRuntime,
};
use std::{cell::RefCell, rc::Rc};
use webapi::{dom_bindings::DOMJavaScriptBindings, realm_global::WindowJavaScriptBindings};

struct NoNetwork;
impl loader::fetch::xhr_transport::XMLHttpRequestTransport for NoNetwork {
    fn Start(
        &mut self,
        _: &loader::fetch::xhr_transport::XMLHttpRequestData,
    ) -> std::io::Result<Box<dyn loader::fetch::xhr_transport::XMLHttpRequestOperation>> {
        Err(std::io::Error::other("fixture has no network"))
    }
}
pub fn run_html(html: &str, script: &str, source: &str) {
    let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(html)));
    let changed = document.clone();
    let dom = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
        document,
        Box::new(move |mutation| {
            ApplyDOMMutations(
                changed.borrow_mut().GetDocumentMut(),
                std::slice::from_ref(mutation),
            );
        }),
    )));
    let window = Rc::new(RefCell::new(WindowJavaScriptBindings::new(
        dom.clone(),
        Box::new(NoNetwork),
        "fixture".into(),
        None,
    )));
    let mut runtime = QuickJsJavaScriptRuntime::new();
    let realm = runtime.CreateRealm(window.clone());
    // Match WebApiEngine::InstallWindowRealm before invoking callbacks
    // with wrappers from this Document.
    let namespace = runtime.CreateHostObjectNamespace(&realm, dom.clone(), true).unwrap();
    dom.borrow_mut().BindHostObjectNamespace(&namespace);
    window.borrow_mut().BindInitialDocumentNamespace(&namespace);
    window.borrow_mut().BindRuntime(&realm);
    for (source, name) in [
        (webapi::DOMBootstrapSource().to_owned(), "dom-webidl"),
        (webapi::WindowBootstrapSource(), "window-webidl"),
    ] {
        let result = runtime.Evaluate(&realm, &source, name);
        assert!(result.Succeeded(), "{name}: {:?}", result.exception);
    }
    let result = runtime.Evaluate(
        &realm,
        &format!("function check(v,m){{if(!v)throw Error(m)}};{script}"),
        source,
    );
    assert!(result.Succeeded(), "{:?}", result.exception);
}
