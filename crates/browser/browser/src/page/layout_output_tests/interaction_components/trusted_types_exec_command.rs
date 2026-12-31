//! Document.execCommand through the generated Web IDL member and the
//! Window's Trusted Types policy. An injected editor records only the
//! values that made it through the check. No native selection is installed.

use super::*;
use interaction::editor::{
    DocumentEditorCommandOperation as Op, DocumentEditorCommandResult as Out,
    DocumentEditorCommandValue, EditorCommandError,
};

struct Editor(Rc<RefCell<Vec<String>>>);

impl crate::IEditingEngine for Editor {
    fn Command(
        &self,
        _: &Interaction<'_>,
        _: &InteractionDocument,
        operation: Op,
        name: &str,
        value: DocumentEditorCommandValue<'_>,
    ) -> Result<Out, EditorCommandError> {
        match operation {
            Op::Execute => {
                let Some(value) = value.Resolve(name.eq_ignore_ascii_case("InsertHTML")) else {
                    return Ok(Out::Boolean(false));
                };
                self.0.borrow_mut().push(value.into_owned());
                Ok(Out::Boolean(true))
            }
            Op::Value if name == "last" => Ok(Out::Text(
                self.0.borrow().last().cloned().unwrap_or_default(),
            )),
            _ => Ok(operation.Unavailable()),
        }
    }
    fn Input(
        &self,
        _: &Interaction<'_>,
        _: &InteractionDocument,
        _: &interaction::input_events::InputEvent,
    ) -> interaction::embedder::components::InputResult {
        Ok(Default::default())
    }
    fn TextInputState(
        &self,
        _: &Interaction<'_>,
        _: &InteractionDocument,
    ) -> Option<interaction::queries::TextInputState> {
        None
    }
}

fn run(enforce: bool, source: &str) -> Vec<String> {
    let written = Rc::new(RefCell::new(Vec::new()));
    let context = crate::BrowserContext::default();
    let mut config = PageConfig::new(
        &context,
        320.,
        200.,
        PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
    );
    config.scripts = ScriptConfig::Enabled;
    config.rendering.interaction = Some(
        InteractionComponents {
            editing: Some(Box::new(Editor(written.clone()))),
            selection: None,
            ..Default::default()
        }
        .into(),
    );
    let mut page = Page::new(config).unwrap();
    page.ParseDocumentSource("<!doctype html><p>commands</p>")
        .unwrap();
    let header = "require-trusted-types-for 'script'; trusted-types safe default".to_owned();
    page.Document()
        .GetDocument()
        .AddResponseContentSecurityPolicies(
            "https://example.test/",
            if enforce {
                std::slice::from_ref(&header)
            } else {
                &[]
            },
            if enforce {
                &[]
            } else {
                std::slice::from_ref(&header)
            },
        );
    let result = page.Evaluate(source, "trusted-types.js").unwrap();
    assert!(result.Succeeded(), "{:?}", result.exception);
    assert!(
        !page
            .Document()
            .GetDocument()
            .ContentSecurityPolicy()
            .TakeLocalViolationDeliveryEffects()
            .is_empty(),
        "sink/policy violations use the Document CSP owner"
    );
    written.take()
}

#[test]
fn exec_command_trusted_html_native_brand_and_default_policy() {
    crate::test_thread::run(|| {
        let values = run(
            true,
            r#"
        function check(v,s){if(!v)throw Error(s)}
        function typeError(fn){try{fn()}catch(e){check(e instanceof TypeError,'TypeError');return}throw Error('expected TypeError')}
        check(trustedTypes===trustedTypes && trustedTypes.defaultPolicy===null,'Window factory owner');
        typeError(()=>new TrustedHTML());
        typeError(()=>TrustedHTML.prototype.toString.call({}));
        typeError(()=>trustedTypes.createPolicy('forbidden',{createHTML:s=>s}));
        typeError(()=>document.execCommand('insertHTML',false,'plain'));
        // Web IDL converts explicit null to the DOMString "null" for this
        // non-nullable union. Only omission or undefined uses the default.
        typeError(()=>document.execCommand('insertHTML',false,null));
        check(document.execCommand('insertHTML') && document.execCommand('insertHTML',false,undefined),'optional union');
        check(document.execCommand('fontName',false,'serif'),'non HTML value');
        check(document.queryCommandValue('last') === 'serif', 'query shares the installed editor');
        const policy=trustedTypes.createPolicy('safe',{createHTML:(s,...rest)=>{check(rest[0]===7,'policy extra callback argument');return '<b>'+s+'</b>'}});
        check(policy.name==='safe' && policy instanceof TrustedTypePolicy,'native policy');
        const html=policy.createHTML('x',7);
        check(trustedTypes.isHTML(html) && html instanceof TrustedHTML && String(html)==='<b>x</b>' && html.toJSON()==='<b>x</b>','native HTML value');
        html.toString=()=>{throw Error('must not stringify native union')};
        check(document.execCommand('INSERTHTML',false,html),'native union bypass');
        const forged=Object.create(TrustedHTML.prototype);
        check(!trustedTypes.isHTML(forged),'prototype is not authority');
        typeError(()=>document.execCommand('insertHTML',false,forged));
        check(trustedTypes.isHTML(trustedTypes.emptyHTML) && trustedTypes.emptyHTML===trustedTypes.emptyHTML,'empty native HTML');
        check(document.execCommand('insertHTML',false,trustedTypes.emptyHTML),'empty native union');
        const thrown={marker:1};let calls=0;
        const defaultPolicy=trustedTypes.createPolicy('default',{createHTML:(input,type,sink)=>{calls++;check(type==='TrustedHTML'&&sink==='Document execCommand','source callback args');if(input==='throw')throw thrown;if(input==='null-result')return null;return '<i>'+input+'</i>'}});
        check(trustedTypes.defaultPolicy===defaultPolicy,'retained default policy');
        check(document.execCommand('insertHTML',false,'clean'),'default transform');
        typeError(()=>document.execCommand('insertHTML',false,'null-result'));
        try{document.execCommand('insertHTML',false,'throw');throw Error('lost callback exception')}catch(e){check(e===thrown,'original thrown identity')}
        const before=calls;
        check(document.execCommand('insertHTML',false,null) && calls===before+1,'explicit null checked as DOMString');
        check(document.execCommand('insertHTML')&&document.execCommand('bold'),'missing/non HTML skip');
        check(calls===before+1,'no extra sink callback');
        typeError(()=>trustedTypes.createPolicy('default',{createHTML:s=>s}));
    "#,
        );
        assert_eq!(
            values,
            [
                "",
                "",
                "serif",
                "<b>x</b>",
                "",
                "<i>clean</i>",
                "<i>null</i>",
                "",
                ""
            ]
        );
    });
}

#[test]
fn exec_command_report_only_missing_default_callback_preserves_value() {
    crate::test_thread::run(|| {
        let values = run(
            false,
            r#"
        function check(v,s){if(!v)throw Error(s)}
        const missing=trustedTypes.createPolicy('default',{});
        check(document.execCommand('insertHTML',false,'report-only'),'report-only permits original value');
        let failed=false;try{missing.createHTML('x')}catch(e){failed=e instanceof TypeError}check(failed,'direct createHTML still requires callback');
    "#,
        );
        assert_eq!(values, ["report-only"]);
    });
}
