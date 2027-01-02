#![allow(non_snake_case)]

use dom::document_parser_lifecycle::{DocumentParsingState, DocumentReadyState};
use dom::{Document, DOM};
use html_parser::document_parser::DocumentParser;
use html_parser::html_parser::{
    HTMLDocumentParserState, HTMLParserStatus, ParserScript, ParserSynchronizationPolicy,
};
use javascript::javascript_runtime::{
    JavaScriptException, JavaScriptModuleResolver, JavaScriptRealm, JavaScriptResult,
    JavaScriptRuntime,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use webapi::dom_bindings::DOMJavaScriptBindings;

/// JSBasedEventListener::Invoke reports a synchronous listener exception
/// before control returns to the enclosing classic script. The runtime has
/// queued those reports by the time evaluation returns. Preserve their
/// order relative to an escaping exception without running microtasks early.
pub(crate) fn ReportScriptException(
    result: &JavaScriptResult,
    runtime: &mut dyn JavaScriptRuntime,
    realm: &JavaScriptRealm,
    report: &mut dyn FnMut(&JavaScriptException),
) {
    if result.Succeeded() {
        return;
    }
    for error in runtime.TakePendingExceptions(realm) {
        report(&error);
    }
    if let Some(error) = result.UncaughtException(runtime, realm) {
        report(error);
    }
}

/// Browser-owned state for classic parser-blocking script tasks. Resource
/// loading and script classification remain with the browser scheduler.
pub struct ParserScriptTasks {
    document: Rc<RefCell<DOM>>,
    bindings: Rc<RefCell<DOMJavaScriptBindings>>,
    running: Rc<Cell<bool>>,
    written_markup: Rc<RefCell<String>>,
    pending_host_errors: Option<Rc<dyn Fn() -> Vec<JavaScriptException>>>,
}

/// The Document's `parser_` as Document::open / write / close reach it
/// (`webapi::dom_bindings::DocumentParserDoor`): while a parser-blocking
/// script runs, the Loader's parser's insertion point (its writes are
/// inserted when the script returns, `ExecuteClassic`); otherwise the
/// script-created HTMLDocumentParser Document::open made
/// (document.cc:4005-4012), parsed with kForceSynchronousParsing.
struct DocumentParserSlot {
    document: Rc<RefCell<DOM>>,
    running: Rc<Cell<bool>>,
    written_markup: Rc<RefCell<String>>,
    // Document::parser_ is per receiver. Closed parsers release their
    // tokenizer and construction site at the explicit EOF.
    script_created: std::collections::HashMap<dom::Node, HTMLDocumentParserState>,
}

/// The script-created parser's host. The parser-inserted element events
/// (resource discovery, <script> preparation) of a script-created parser
/// are not connected yet.
struct ScriptCreatedParserHost;
impl html_parser::HTMLParserHost for ScriptCreatedParserHost {
    fn HandleParserElement(&mut self, _event: html_parser::ParserElementEvent<'_>) {}
}

impl DocumentParserSlot {
    /// HTMLDocumentParser::PumpTokenizerIfPossible for a synchronous
    /// script-created parser (html_document_parser.cc): parse everything
    /// available; at EOF end the parse (HTMLDocumentParser::end ->
    /// Document::FinishedParsing state).
    fn Pump(owner: &RefCell<DOM>, parser: &mut HTMLDocumentParserState) {
        let mut host = ScriptCreatedParserHost;
        loop {
            let result = {
                let mut owner = owner.borrow_mut();
                parser.Pump(owner.GetDocumentMut(), &mut host, usize::MAX)
            };
            match result.status {
                HTMLParserStatus::kYielded => continue,
                HTMLParserStatus::kWaitingForScript => {
                    // HTMLParserScriptRunner would execute the parser-blocking
                    // script here; a script-created parser's scripts are not
                    // executed yet, so parsing continues past it.
                    parser.ResumeAfterScript();
                }
                HTMLParserStatus::kNeedMoreInput => return,
                HTMLParserStatus::kFinished => {
                    let lifecycle = parser.Lifecycle();
                    if lifecycle.IsStopped() {
                        return;
                    }
                    // HTMLDocumentParser::PrepareToStopParsing sets the
                    // ready state interactive; end() -> Document::
                    // FinishedParsing (kInDOMContentLoadedEventDispatch, the
                    // DOMContentLoaded event, kFinishedParsing), as
                    // ScriptScheduler does for the Loader's parser. The
                    // readystatechange and DOMContentLoaded events are not
                    // dispatched for a script-created parser yet.
                    let owner = owner.borrow();
                    let document = owner.GetDocument();
                    let target = lifecycle.Document().expect("live parser");
                    document.NavigationLifecycleFor(target).SetReadyState(DocumentReadyState::Interactive);
                    document.SetParsingStateFor(target, DocumentParsingState::InDOMContentLoaded);
                    document.SetParsingStateFor(target, DocumentParsingState::Finished);
                    lifecycle.StopParsing();
                    return;
                }
            }
        }
    }
}

impl webapi::dom_bindings::DocumentParserDoor for DocumentParserSlot {
    fn HasInsertionPoint(&self, target: dom::Node) -> bool {
        if self.running.get() && target == self.document.borrow().GetDocument().RootHandle() {
            return true;
        }
        self.script_created.get(&target).is_some_and(|p| p.Lifecycle().IsParsing())
    }
    fn Insert(&mut self, target: dom::Node, text: &str) {
        if self.running.get() && target == self.document.borrow().GetDocument().RootHandle() {
            self.written_markup.borrow_mut().push_str(text);
            return;
        }
        // HTMLDocumentParser::insert (html_document_parser.cc): a
        // script-created parser's insertion point is the end of its input,
        // which the synchronous pump has consumed.
        let Some(parser) = self.script_created.get_mut(&target) else {
            return;
        };
        parser.Append(text);
        Self::Pump(&self.document, parser);
    }
    fn ImplicitOpen(&mut self, target: dom::Node) {
        // document.cc:4079-4099 after RemoveChildren.
        let mut owner = self.document.borrow_mut();
        let document = owner.GetDocumentMut();
        if target == document.RootHandle() {
            document.SetCompatibilityMode(dom::persistent_document::CompatibilityMode::kNoQuirks);
        }
        // CreateParser: HTMLDocumentParser's construction installs it as
        // the Document's parser (DetachParser of the previous one,
        // SetParsingState(kParsing), SetReadyState(kLoading)).
        let mut host = ScriptCreatedParserHost;
        let mut parser = HTMLDocumentParserState::ForDocument(document, &mut host, target);
        parser.SetSynchronizationPolicy(ParserSynchronizationPolicy::ForceSynchronousParsing);
        // document.cc:4010-4012.
        parser.Lifecycle().SetWasCreatedByScript(true);
        self.script_created.insert(target, parser);
    }
    fn Finish(&mut self, target: dom::Node) {
        // Document::close (document.cc:4299-4312) inserts explicit EOF.
        let Some(mut parser) = self.script_created.remove(&target) else {
            return;
        };
        parser.FinishInput();
        Self::Pump(&self.document, &mut parser);
    }
}

impl ParserScriptTasks {
    pub fn new(document: Rc<RefCell<DOM>>, bindings: Rc<RefCell<DOMJavaScriptBindings>>) -> Self {
        let running = Rc::new(Cell::new(false));
        let written_markup = Rc::new(RefCell::new(String::new()));
        bindings
            .borrow_mut()
            .SetDocumentParser(Box::new(DocumentParserSlot {
                document: document.clone(),
                running: running.clone(),
                written_markup: written_markup.clone(),
                script_created: Default::default(),
            }));
        Self {
            document,
            bindings,
            running,
            written_markup,
            pending_host_errors: None,
        }
    }

    pub(crate) fn SetPendingHostErrors(
        &mut self,
        source: Rc<dyn Fn() -> Vec<JavaScriptException>>,
    ) {
        self.pending_host_errors = Some(source);
    }

    fn ReportHostErrors(&self, report_error: &mut dyn FnMut(&JavaScriptException)) {
        if let Some(source) = &self.pending_host_errors {
            for error in source() {
                report_error(&error);
            }
        }
    }

    // cpp: browser/browser.cc:1632-1643
    // cpp: browser/browser.cc:940-943
    // cpp: browser/browser.cc:1715-1722
    pub fn ExecuteClassic(
        &mut self,
        parser: &mut DocumentParser<'_, '_>,
        script: ParserScript,
        loaded_source: Option<&str>,
        source_name: &str,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        report_error: &mut dyn FnMut(&JavaScriptException),
    ) -> JavaScriptResult {
        assert!(!self.running.get(), "parser script task cannot be nested");
        struct FinishTask {
            bindings: Rc<RefCell<DOMJavaScriptBindings>>,
            running: Rc<Cell<bool>>,
        }
        impl Drop for FinishTask {
            fn drop(&mut self) {
                self.bindings.borrow_mut().SetCurrentScript(0);
                self.running.set(false);
            }
        }
        let result = parser.WithPausedDocument(|tree| {
            let mut inline_source = String::new();
            if loaded_source.is_none() {
                let node = tree
                    .FindNodeById(script.node_id)
                    .expect("parser script node disappeared");
                AppendTextContent(tree, node, &mut inline_source);
            }
            DOM::WithDocument(&self.document, tree, || {
                self.running.set(true);
                let _finish = FinishTask {
                    bindings: self.bindings.clone(),
                    running: self.running.clone(),
                };
                self.bindings.borrow_mut().SetCurrentScript(script.node_id);
                let result =
                    runtime.Evaluate(realm, loaded_source.unwrap_or(&inline_source), source_name);
                // Source listener exceptions are reported before an exception
                // escaping the enclosing script evaluation.
                self.ReportHostErrors(report_error);
                ReportScriptException(&result, runtime, realm, report_error);
                // V8ScriptRunner::RunCompiledScript (v8_script_runner.cc:497)
                // runs the script inside a V8RunMicrotasksScope, so the
                // microtask checkpoint happens inside ClassicScript::RunScript,
                // before PendingScript::ExecuteScriptBlockInternal
                // (pending_script.cc:312-316) pops currentScript.
                runtime.PerformMicrotaskCheckpoint();
                self.bindings.borrow_mut().SetCurrentScript(0);
                self.ReportHostErrors(report_error);
                for error in runtime.TakePendingExceptions(realm) {
                    report_error(&error);
                }
                result
            })
        });
        let markup = std::mem::take(&mut *self.written_markup.borrow_mut());
        if !markup.is_empty() {
            parser.InsertFromScript(&markup);
        }
        result
    }

    // cpp: browser/browser.cc:1615-1643
    // Async/deferred scripts do not have a parser-blocking insertion point.
    // `external`: the script element has a src (its document.write is
    // neutralized, below).
    #[allow(clippy::too_many_arguments)]
    pub fn ExecuteNonBlocking(
        &mut self,
        parser: Option<&mut DocumentParser<'_, '_>>,
        script: ParserScript,
        source: &str,
        source_name: &str,
        external: bool,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        report_error: &mut dyn FnMut(&JavaScriptException),
    ) -> JavaScriptResult {
        self.ExecuteNonBlockingKind(
            parser,
            script,
            source,
            source_name,
            None,
            external,
            runtime,
            realm,
            report_error,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ExecuteModule(
        &mut self,
        parser: Option<&mut DocumentParser<'_, '_>>,
        script: ParserScript,
        module: &javascript::javascript_runtime::JavaScriptValue,
        source_name: &str,
        loader: Rc<dyn JavaScriptModuleResolver>,
        external: bool,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        report_error: &mut dyn FnMut(&JavaScriptException),
    ) -> JavaScriptResult {
        self.ExecuteNonBlockingKind(
            parser,
            script,
            "",
            source_name,
            Some((module, loader)),
            external,
            runtime,
            realm,
            report_error,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn ExecuteNonBlockingKind(
        &mut self,
        parser: Option<&mut DocumentParser<'_, '_>>,
        script: ParserScript,
        source: &str,
        source_name: &str,
        module: Option<(
            &javascript::javascript_runtime::JavaScriptValue,
            Rc<dyn JavaScriptModuleResolver>,
        )>,
        external: bool,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        report_error: &mut dyn FnMut(&JavaScriptException),
    ) -> JavaScriptResult {
        assert!(!self.running.get(), "parser script task cannot be nested");
        let bindings = self.bindings.clone();
        let document = self.document.clone();
        let run = || {
            // PendingScript::ExecuteScriptBlockInternal, spec step 4: an
            // external script increments its Document's ignore-destructive-
            // writes counter while it runs (IgnoreDestructiveWriteCount-
            // Incrementer), so its document.write cannot open the Document.
            // Taken inside the run: the parser's Document is the shared
            // owner's only while the task holds it.
            let _ignore_destructive_writes = external
                .then(|| document.borrow().GetDocument().EnterIgnoreDestructiveWrite());
            struct ClearScript(Rc<RefCell<DOMJavaScriptBindings>>);
            impl Drop for ClearScript {
                fn drop(&mut self) {
                    self.0.borrow_mut().SetCurrentScript(0);
                }
            }
            let _clear = ClearScript(bindings.clone());
            bindings.borrow_mut().SetCurrentScript(if module.is_some() {
                0
            } else {
                script.node_id
            });
            let result = if let Some((module, resolver)) = module.clone() {
                runtime.EvaluateCompiledModule(realm, module, source_name, Some(resolver))
            } else {
                runtime.Evaluate(realm, source, source_name)
            };
            self.ReportHostErrors(report_error);
            ReportScriptException(&result, runtime, realm, report_error);
            // The microtask checkpoint runs inside RunScript's
            // V8RunMicrotasksScope (v8_script_runner.cc:497), before
            // PopCurrentScript (pending_script.cc:316).
            runtime.PerformMicrotaskCheckpoint();
            bindings.borrow_mut().SetCurrentScript(0);
            self.ReportHostErrors(report_error);
            for error in runtime.TakePendingExceptions(realm) {
                report_error(&error);
            }
            result
        };
        if let Some(parser) = parser {
            parser.WithDocument(|tree| DOM::WithDocument(&self.document, tree, run))
        } else {
            let mut run = run;
            run()
        }
    }
}

// cpp: browser/browser.cc:179-184
fn AppendTextContent(tree: &Document, node: usize, output: &mut String) {
    if tree.Node(node).Type() == dom::persistent_document::DOMNodeType::kText {
        output.push_str(tree.Node(node).Data());
    }
    for &child in tree.Node(node).Children() {
        AppendTextContent(tree, child, output);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom_mutation::ApplyDOMTreeMutation;
    use html_parser::html_parser::HTMLDocumentParserState;
    use html_parser::{HTMLParserHost, ParserElementEvent};
    use javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime;

    struct ParserHost;
    impl HTMLParserHost for ParserHost {
        fn HandleParserElement(&mut self, _event: ParserElementEvent<'_>) {}
    }

    #[test]
    fn classic_task_preserves_parser_order_writes_and_recovery_after_error() {
        let document = Rc::new(RefCell::new(DOM::new()));
        let emit_document = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document.clone(),
            Box::new(move |mutation| {
                ApplyDOMTreeMutation(&mut emit_document.borrow_mut(), mutation);
            }),
        )));
        let mut tasks = ParserScriptTasks::new(document.clone(), bindings.clone());
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings);
        let bootstrap =
            runtime.Evaluate(&realm, webapi::DOMBootstrapSource(), "browser:dom-webidl");
        assert!(bootstrap.Succeeded(), "{:?}", bootstrap.exception);

        let mut parse_owner = DOM::new();
        document
            .borrow_mut()
            .SwapDocument(parse_owner.GetDocumentMut());
        let mut parser_host = ParserHost;
        let mut errors = Vec::new();
        let mut scripts = 0;
        {
            let mut parser =
                HTMLDocumentParserState::new(parse_owner.GetDocumentMut(), &mut parser_host);
            parser.Append("<input id=kw><div id=target><span id=old>old</span></div><table id=table></table><template id=template>old</template><script>\
                var field = document.getElementById('kw');\
                if (document.getElementById('later') !== null) throw new Error('parsed too far');\
                if (!document.currentScript || document.currentScript.tagName !== 'SCRIPT') throw new Error('missing currentScript');\
                field.className = 'night';\
                var target = document.getElementById('target'), old = document.getElementById('old');\
                target.innerHTML = '<b id=replacement>new</b><script>throw new Error(\"innerHTML script ran\")<\\/script>';\
                if (target.firstChild.tagName !== 'B' || target.firstChild.textContent !== 'new' || old.parentNode !== null || document.getElementById('old') !== null) throw new Error('innerHTML replacement failed');\
                document.getElementById('table').innerHTML = '<tr><td>cell</td></tr>';\
                if (document.getElementById('table').firstChild.tagName !== 'TBODY') throw new Error('table fragment context lost');\
                document.getElementById('template').innerHTML = '<span>template replacement</span>';\
                if (document.getElementById('template').content.firstChild.textContent !== 'template replacement') throw new Error('template contents lost');\
                document.write('<span id=written></span>');\
                const inlineScript = document.currentScript;\
                Promise.resolve().then(() => {\
                    if (document.currentScript !== inlineScript) throw new Error('currentScript changed during checkpoint');\
                    field.setAttribute('data-job', 'done');\
                    document.write('<span id=job-written></span>');\
                });\
                </script><div id=later></div><script src=external.js>throw new Error('inline fallback executed')</script>\
                <script>\
                if (document.getElementById('kw') !== field || field.className !== 'night' ||\
                    field.getAttribute('data-job') !== 'done' || !document.getElementById('later') ||\
                    !document.getElementById('written') || !document.getElementById('job-written'))\
                    throw new Error('DOM state did not survive parser resume');\
                if (field.getAttribute('data-external') !== 'yes') throw new Error('external script did not run');\
                </script>");
            parser.FinishInput();
            while !parser.IsFinished() {
                let parsed = parser.Pump(parse_owner.GetDocumentMut(), &mut parser_host, 64);
                if parsed.status != HTMLParserStatus::kWaitingForScript {
                    continue;
                }
                let external_source = (scripts == 1).then_some(
                    "field.setAttribute('data-external','yes'); throw new Error('external failure')",
                );
                let result = tasks.ExecuteClassic(
                    &mut DocumentParser::new(&mut parser, parse_owner.GetDocumentMut()),
                    parsed.script.unwrap(),
                    external_source,
                    "page.js",
                    &mut runtime,
                    &realm,
                    &mut |error| errors.push(error.clone()),
                );
                assert_eq!(result.Succeeded(), scripts != 1, "{:?}", result.exception);
                assert_eq!(tasks.bindings.borrow().CurrentScriptId(), 0);
                scripts += 1;
                parser.ResumeAfterScript();
            }
        }
        document
            .borrow_mut()
            .SwapDocument(parse_owner.GetDocumentMut());
        assert_eq!(scripts, 3);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("external failure"));
        // Without an insertion point the write opens the Document first
        // (document.cc:4858-4879): a destructive write into a new
        // script-created parser.
        let outside_write = runtime.Evaluate(
            &realm,
            "document.write('<p>late</p>'); document.getElementById('kw') === null && document.querySelector('p') !== null",
            "late.js",
        );
        assert!(outside_write.Succeeded(), "{:?}", outside_write.exception);
    }
}
