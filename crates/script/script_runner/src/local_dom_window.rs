//! LocalDOMWindow creation, reuse and retirement, and the ScriptController
//! realm setup each Window gets (core/frame/local_dom_window.cc,
//! core/loader/document_loader.cc InitializeWindow / ShouldReuseDOMWindow,
//! bindings/core/v8/local_window_proxy.cc Initialize). The embedding keeps
//! the frame tree and decides which frame's Window is installed where; the
//! Window's WebAPI engine, its realm and the bootstrap that installs the
//! WebIDL infrastructure in it are created here, the same way for the main
//! frame and every child frame.
use crate::script_scheduler::LifecycleEventType;
use document::DocumentEngine;
use javascript::javascript_runtime::{
    JavaScriptException, JavaScriptHostRuntime, JavaScriptRealm, JavaScriptRuntime,
};
use javascript::script_engine::{DocumentScriptExecutor, ScriptEngine};
use loader::fetch::xhr_transport::{SharedXMLHttpRequestTransport, XMLHttpRequestTransport};
use std::{cell::RefCell, io, rc::Rc};
use webapi::dom_bindings::DOMBindingsHost;
use webapi::realm_global::WindowPerformanceTiming;
use webapi::web_api_engine::{WebApiEffect, WebApiEngine, WebApiMutation};

/// The Agent-scoped services every new Window's WebAPI engine shares: the
/// XMLHttpRequest transport identity and the user agent. Requests and tasks
/// stay owned by the Window that created them; a new Window never takes the
/// old Window's jobs.
#[derive(Clone)]
pub struct WindowScriptFactory {
    xhr: Rc<RefCell<Box<dyn XMLHttpRequestTransport>>>,
    user_agent: String,
}

impl WindowScriptFactory {
    pub fn new(xhr: Box<dyn XMLHttpRequestTransport>, user_agent: String) -> Self {
        Self {
            xhr: Rc::new(RefCell::new(xhr)),
            user_agent,
        }
    }

    /// LocalDOMWindow::Create for `document`: a new Window's WebAPI engine
    /// over the frame's DOM host, its effect route and its performance
    /// timeline.
    pub fn CreateWindow(
        &self,
        document: &DocumentEngine,
        host: DOMBindingsHost,
        effects: Rc<dyn Fn(WebApiEffect)>,
        timing: Rc<WindowPerformanceTiming>,
    ) -> WebApiEngine {
        WebApiEngine::WithPerformanceTiming(
            document.Handle(),
            host,
            Box::new(SharedXMLHttpRequestTransport(self.xhr.clone())),
            self.user_agent.clone(),
            effects,
            timing,
        )
    }

    /// The reused initial empty Window's WebAPI engine for the committed
    /// `document` (DocumentLoader::InitializeWindow's reuse branch): the same
    /// Window services as `previous`, fresh Document bindings.
    pub fn CreateWindowForReuse(
        &self,
        document: &DocumentEngine,
        host: DOMBindingsHost,
        previous: &WebApiEngine,
        effects: Rc<dyn Fn(WebApiEffect)>,
    ) -> WebApiEngine {
        WebApiEngine::ForWindowReuse(document.Handle(), host, previous, effects)
    }
}

/// The media and environment facts a new Window starts with (LocalFrame's
/// viewport, device scale and the Page's preferences).
#[derive(Clone, Copy)]
pub struct WindowEnvironment {
    pub width: f64,
    pub height: f64,
    /// LocalFrame::DevicePixelRatio: the inspector override (host DSF /
    /// layout zoom) multiplied by LayoutZoomFactor.
    pub scale: f64,
    pub preferred_color_scheme: Option<style::PreferredColorScheme>,
    pub forced_colors: Option<style::media_queries::forced_colors::ForcedColors>,
    pub prefers_reduced_motion: Option<bool>,
}

/// Apply the frame's environment to a new Window.
pub fn ApplyWindowEnvironment(web_api: &WebApiEngine, environment: WindowEnvironment) {
    web_api.ApplyMutation(WebApiMutation::SetViewport {
        width: environment.width,
        height: environment.height,
        scale: environment.scale,
    });
    if let Some(reduced) = environment.prefers_reduced_motion {
        web_api.ApplyMutation(WebApiMutation::SetPrefersReducedMotion(reduced));
    }
    if let Some(scheme) = environment.preferred_color_scheme {
        web_api.ApplyMutation(WebApiMutation::SetPreferredColorScheme(scheme));
    }
    if let Some(forced) = environment.forced_colors {
        web_api.ApplyMutation(WebApiMutation::SetForcedColors(forced));
    }
}

/// LocalDOMWindow's URL: the Document's URL.
pub fn ApplyDocumentURL(web_api: &WebApiEngine, document: &DocumentEngine) {
    web_api.ApplyMutation(WebApiMutation::SetURL(
        document.borrow().GetDocument().DocumentURL().to_owned(),
    ));
}

/// DocumentLoader::ShouldReuseDOMWindow (document_loader.cc): the Window of
/// the initial empty Document is reused by the next Document of the same
/// frame when the new Document may access the old one's origin and both
/// have the same credentialless and cross-origin-isolation state. The
/// current embedding admits only nonisolated AgentClusters; compare their
/// actual Window ownership, not a caller default.
pub fn ShouldReuseDOMWindow(
    previous: &DocumentEngine,
    previous_credentialless: bool,
    next: &DocumentEngine,
    credentialless: bool,
) -> bool {
    let old = previous.borrow();
    let next = next.borrow();
    let old = old.GetDocument();
    let next = next.GetDocument();
    old.IsInitialEmptyDocument()
        && previous_credentialless == credentialless
        && old
            .SecurityContext()
            .Origin()
            .CanAccess(next.SecurityContext().Origin().as_ref())
        && old.ExecutionContextIsolation().CrossOriginIsolatedCapability()
            == next.ExecutionContextIsolation().CrossOriginIsolatedCapability()
}

/// LocalDOMWindow::Reset → FrameDestroyed (local_dom_window.cc): a Window
/// that is not reused drops its execution context state and lets go of its
/// Document.
pub fn RetireWindow(previous: &WebApiEngine) {
    previous.WindowBindings().borrow_mut().ResetForNewWindow();
    previous.DOMBindings().borrow_mut().DisassociateWindowDocument();
}

/// LocalWindowProxy::Initialize for a child frame's new Window
/// (ScriptController's child context): create the Window's realm as a child
/// of the Agent's main realm and install the bootstrap WebIDL
/// infrastructure in it. The first bootstrap exception fails the Window.
pub fn CreateChildWindowRealm(
    script: &mut ScriptEngine,
    web_api: &WebApiEngine,
) -> io::Result<JavaScriptRealm> {
    let parent = script.Realm().clone();
    let realm = script
        .RuntimeMut()
        .CreateChildRealm(&parent, web_api.RealmGlobalHost())
        .map_err(|error| io::Error::other(error.message))?;
    let bootstrap_errors = web_api
        .InstallWindowRealm(script.RuntimeMut(), &realm)
        .map_err(|error| io::Error::other(error.message))?;
    if let Some(error) = bootstrap_errors.into_iter().next() {
        return Err(io::Error::other(error.message));
    }
    Ok(realm)
}

/// `CreateChildWindowRealm` from inside a running host callback (a
/// WindowProxy access that creates the frame's Window lazily): the realm is
/// created and bootstrapped with the host runtime the caller holds.
pub fn CreateChildWindowRealmInHost(
    host: &mut dyn JavaScriptHostRuntime,
    web_api: &WebApiEngine,
) -> Result<JavaScriptRealm, JavaScriptException> {
    let realm = host.CreateChildRealm(web_api.RealmGlobalHost())?;
    let mut outcome = Ok(());
    host.WithRealm(&realm, &mut |host| {
        outcome = (|| {
            web_api.BindInitialHostObjectNamespaceInHost(host)?;
            web_api.BindRuntime(&realm);
            for source in WebApiEngine::BootstrapSources() {
                let result = host.EvaluateClassicScript(
                    &source.source.encode_utf16().collect::<Vec<_>>(),
                    &source.source_name,
                );
                if let Some(error) = result.exception {
                    return Err(error);
                }
            }
            Ok(())
        })();
    })?;
    outcome?;
    Ok(realm)
}

/// DocumentLoader::InitializeWindow's reuse branch for a child frame: the
/// new Document's bindings take over the previous Window's realm and
/// global; the previous Window lets go of its Document. No WebIDL bootstrap
/// runs.
pub fn ReuseChildWindowRealm(
    script: &mut ScriptEngine,
    web_api: &WebApiEngine,
    previous: &WebApiEngine,
    realm: &JavaScriptRealm,
) -> io::Result<()> {
    web_api
        .PrepareHostObjectNamespaceForReuse(script.RuntimeMut(), realm)
        .map_err(|error| io::Error::other(error.message))?;
    web_api.BindRuntime(realm);
    previous.DOMBindings().borrow_mut().DisassociateWindowDocument();
    web_api.PublishDocumentForReuse(script.RuntimeMut(), realm);
    Ok(())
}

/// The Agent's ScriptController with the main frame's first Window: its
/// main realm over the Window's global, bootstrapped with the WebIDL
/// infrastructure. Returns the bootstrap exceptions in source order.
pub fn CreateMainScriptController(
    runtime: Box<dyn JavaScriptRuntime>,
    web_api: &WebApiEngine,
) -> (ScriptEngine, Vec<JavaScriptException>) {
    let mut script = ScriptEngine::new(runtime, web_api.WindowBindings().clone());
    let realm = script.Realm().clone();
    let started = browser_tracing::profile_input().then(std::time::Instant::now);
    let bootstrap_bytes = WebApiEngine::BootstrapSources()
        .iter()
        .map(|source| source.source.len())
        .sum::<usize>();
    let bootstrap_errors = web_api
        .InstallWindowRealm(script.RuntimeMut(), &realm)
        .unwrap_or_else(|error| std::panic::panic_any(error));
    if let Some(start) = started {
        eprintln!(
            "javascript-realm-profile phase=bootstrap bytes={} ms={:.3}",
            bootstrap_bytes,
            start.elapsed().as_secs_f64() * 1000.
        );
    }
    (script, bootstrap_errors)
}

/// DocumentLoader::InitializeWindow's new-Window branch for the main frame
/// (document_loader.cc:2849-2867): retire the previous Window
/// (LocalDOMWindow::Reset → FrameDestroyed; Document Shutdown already ran in
/// FrameLoader), install the new Window's global as the Agent's main realm,
/// bind the new Document's executor (and, through `bind_realm`, the
/// Window's other realm users) to it and bootstrap it. Returns the replaced
/// realm and the bootstrap exceptions.
pub fn InstallNewMainWindowRealm(
    script: &mut ScriptEngine,
    previous: &WebApiEngine,
    next: &WebApiEngine,
    executor: &DocumentScriptExecutor,
    bind_realm: &mut dyn FnMut(&JavaScriptRealm),
) -> (JavaScriptRealm, Vec<JavaScriptException>) {
    previous.WindowBindings().borrow_mut().ResetForNewWindow();
    let old_realm = script.InstallNewWindow(next.RealmGlobalHost());
    let realm = script.Realm().clone();
    executor.BindWeak(&realm);
    bind_realm(&realm);
    let bootstrap_errors = next
        .InstallWindowRealm(script.RuntimeMut(), &realm)
        .unwrap_or_else(|error| std::panic::panic_any(error));
    (old_realm, bootstrap_errors)
}

/// DocumentLoader::InitializeWindow's reuse branch for the main frame: the
/// committed Document's bindings get a fresh host-object namespace in the
/// Agent's main realm (same Context, global and Window identity); no WebIDL
/// bootstrap runs. Returns that realm.
pub fn PrepareMainWindowRealmForReuse(
    script: &mut ScriptEngine,
    web_api: &WebApiEngine,
) -> JavaScriptRealm {
    let realm = script.Realm().clone();
    web_api
        .PrepareHostObjectNamespaceForReuse(script.RuntimeMut(), &realm)
        .unwrap_or_else(|error| std::panic::panic_any(error));
    realm
}

/// A frame Window's DOM binding mutation (its bindings' scoped mutation
/// emitter): apply the mutation to the Window's Document, then run the
/// insertion and attribute steps it requested on the Document's resource
/// clients (render-blocking processing, ImageLoader updates and connected
/// subtree discovery, as HTMLImageElement / Node::InsertedInto do).
/// `queue_image_event` takes the image events discovery produces.
pub fn ApplyWindowDOMMutation(
    document: &DocumentEngine,
    discovery: &document_resources::ConnectedResourceDiscovery,
    resources: &document_resources::DocumentResourceFetcher,
    mutation: &dom::dom_mutation::DOMMutation,
    queue_image_event: &mut dyn FnMut(u64),
) -> Result<(), dom::error::DOMException> {
    use document::ResourceRequest;
    let effects = document.ApplyDOMMutation(mutation)?;
    discovery.ProcessRenderBlockingMutations();
    dom::attribute_lifecycle::DrainAttributeLifecycle(&document.Handle());
    for request in effects.resource {
        match request {
            ResourceRequest::LoadDeferredImage { node_id } => {
                resources.LoadDeferredHTMLImage(node_id);
            }
            ResourceRequest::ResetImage { node_id }
            | ResourceRequest::ImageReferrerPolicyChanged { node_id, .. } => {
                if let Some(node) = document.borrow().GetDocument().FindNodeById(node_id) {
                    resources
                        .UpdateHTMLImageLoader(
                            node,
                            dom::persistent_document::ImageLoaderUpdate::IgnorePreviousError,
                            false,
                        )
                        .unwrap_or_else(|error| std::panic::panic_any(error));
                }
            }
            ResourceRequest::DiscoverConnectedSubtree(request) => {
                let node = document.borrow().GetDocument().FindNodeById(request.root_node_id);
                if let Some(node) = node {
                    discovery
                        .PrepareSubtree(node, request.prepare_scripts, &mut |id, _| {
                            queue_image_event(id)
                        })
                        .unwrap_or_else(|error| std::panic::panic_any(error));
                }
            }
        }
    }
    Ok(())
}

/// The Window load completion of any frame's Document, run from the
/// Loader's `ScriptHost::DispatchLoadEvent` (Document::ImplicitClose).
///
/// Document::CheckCompletedInternal (document.cc 4439-4445):
/// SetReadyState(kComplete) fires readystatechange, then, while the load
/// event is still needed, Document::DispatchLoadEventAndFinalize
/// (document.cc 4316-4363) marks kLoadEventInProgress, fires the Window load
/// event (LocalDOMWindow::DispatchLoadAndPageshowEvents ->
/// DispatchLoadEvent, which dispatches to the Window with the Document as
/// legacy target and no node event path) and marks kLoadEventCompleted. A
/// Document whose load event already completed runs none of it; the result
/// is whether the load event ran.
///
/// `dispatch` fires one lifecycle event in the frame's realm and performs
/// the microtask checkpoint that ends that event's script. The owner
/// element's load event in the parent (FrameOwner::DispatchLoad) and
/// LocalFrameClient::DispatchDidFinishLoad stay with each frame's client.
pub fn DispatchWindowLoadEvent(
    document: &DocumentEngine,
    window: &WebApiEngine,
    dispatch: &mut dyn FnMut(LifecycleEventType),
) -> bool {
    use dom::document_parser_lifecycle::DocumentLoadEventProgress;
    if document.borrow().GetDocument().LoadEventFinished() {
        return false;
    }
    window.ApplyMutation(WebApiMutation::SetDocumentReadyState("complete".into()));
    dispatch(LifecycleEventType::kReadyStateChange);
    document
        .borrow()
        .GetDocument()
        .SetLoadEventProgress(DocumentLoadEventProgress::InProgress);
    dispatch(LifecycleEventType::kLoad);
    document
        .borrow()
        .GetDocument()
        .SetLoadEventProgress(DocumentLoadEventProgress::Completed);
    true
}
