//! Trusted Types live in the fetch area (`webapi_fetch::trusted_types`);
//! the facade keeps Document.execCommand's entry point into it.
use super::*;

impl WindowWrapperStore {
    pub(in crate::dom_bindings) fn CheckExecCommandValue(
        &self,
        input: &HostValue,
        html_sink: bool,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Result<String, HostResult> {
        self.trusted_types
            .CheckExecCommandValue(self, input, html_sink, runtime)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use javascript::javascript_runtime::JavaScriptRuntime;
    use javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime;
    fn run(enforce: bool, source: &str) -> Vec<String> {
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            "<html><body></body></html>",
        )));
        let header = "require-trusted-types-for 'script'; trusted-types safe default".to_owned();
        document
            .borrow()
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
        let written = Rc::new(RefCell::new(Vec::new()));
        let output = written.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::WithHost(
            document.clone(),
            Box::new(|_| {}),
            doors::DOMBindingsHost {
                execute_document_editor_command: Some(Rc::new(move |name, check, runtime| {
                    match check(name.eq_ignore_ascii_case("InsertHTML"), runtime) {
                        Ok(value) => {
                            output.borrow_mut().push(value);
                            HostResult {
                                value: HostValue::Boolean(true),
                                ..Default::default()
                            }
                        }
                        Err(error) => error,
                    }
                })),
                ..Default::default()
            },
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings);
        let bootstrap = runtime.Evaluate(&realm, crate::DOMBootstrapSource(), "bootstrap.js");
        assert!(bootstrap.Succeeded(), "{:?}", bootstrap.exception);
        let result = runtime.Evaluate(&realm, source, "trusted-types.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert!(
            !document
                .borrow()
                .GetDocument()
                .ContentSecurityPolicy()
                .TakeLocalViolationDeliveryEffects()
                .is_empty(),
            "sink/policy violations use the Document CSP owner"
        );
        let result = written.borrow().clone();
        result
    }
    #[test]
    fn exec_command_trusted_html_native_brand_and_default_policy() {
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
            check(document.execCommand('insertHTML') && document.execCommand('insertHTML',false,null) && document.execCommand('insertHTML',false,undefined),'null optional union');
            check(document.execCommand('fontName',false,'serif'),'non HTML value');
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
            const before=calls;check(document.execCommand('insertHTML')&&document.execCommand('insertHTML',false,null)&&document.execCommand('bold'),'missing/null/non HTML skip');check(calls===before,'no extra sink callback');
            typeError(()=>trustedTypes.createPolicy('default',{createHTML:s=>s}));
        "#,
        );
        assert_eq!(
            values,
            [
                "",
                "",
                "",
                "serif",
                "<b>x</b>",
                "",
                "<i>clean</i>",
                "",
                "",
                ""
            ]
        );
    }
    #[test]
    fn exec_command_report_only_missing_default_callback_preserves_value() {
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
    }
}
