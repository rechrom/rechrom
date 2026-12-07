//! Document JavaScript execution lifecycle.
//!
//! `ScriptEngine` owns one runtime and realm. It deliberately knows only the
//! neutral host-binding interface; Web APIs, document mutation, resources and
//! Page scheduling remain outside this crate.

use crate::javascript_runtime::{
    HostValue, JavaScriptException, JavaScriptFunction, JavaScriptHostBindings,
    JavaScriptModuleCompilationWake, JavaScriptRealm, JavaScriptResult, JavaScriptRuntime,
};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptSource {
    pub source: String,
    pub source_name: String,
}

/// Result of one complete JavaScript task boundary.
///
/// The direct exception stays on `result`; exceptions produced by Promise
/// reactions and other microtasks are returned separately.
pub struct ScriptExecution {
    pub result: JavaScriptResult,
    pub pending_exceptions: Vec<JavaScriptException>,
}

pub struct ScriptEngine {
    runtime: Box<dyn JavaScriptRuntime>,
    realm: JavaScriptRealm,
}

/// Thread-policy-neutral execution port. The owner decides whether this is a
/// direct call or a message bridge; loading code never sees the concrete JS
/// runtime implementation.
pub trait ScriptExecutor {
    fn SupportsModules(&self) -> bool;
    fn SetModuleCompilationWake(&self, wake: Option<JavaScriptModuleCompilationWake>);
    fn WithRuntimeAndRealm(
        &self,
        callback: &mut dyn FnMut(&mut dyn JavaScriptRuntime, &JavaScriptRealm),
    );
}

pub type ScriptExecutorHandle = Rc<dyn ScriptExecutor>;

impl ScriptExecutor for RefCell<ScriptEngine> {
    fn SupportsModules(&self) -> bool {
        self.borrow().SupportsModules()
    }

    fn SetModuleCompilationWake(&self, wake: Option<JavaScriptModuleCompilationWake>) {
        self.borrow_mut().SetModuleCompilationWake(wake);
    }

    fn WithRuntimeAndRealm(
        &self,
        callback: &mut dyn FnMut(&mut dyn JavaScriptRuntime, &JavaScriptRealm),
    ) {
        let mut engine = self.borrow_mut();
        let (runtime, realm) = engine.RuntimeAndRealm();
        callback(runtime, realm);
    }
}

impl ScriptEngine {
    pub fn GarbageCollectionRequested(&self) -> bool {
        self.runtime.GarbageCollectionRequested()
    }

    pub fn CollectGarbage(&mut self) {
        self.runtime.CollectGarbage();
    }

    pub fn MemoryDiagnostics(
        &self,
    ) -> Option<crate::javascript_runtime::JavaScriptMemoryDiagnostics> {
        self.runtime.MemoryDiagnostics(&self.realm)
    }
    pub fn new<H>(mut runtime: Box<dyn JavaScriptRuntime>, global: Rc<RefCell<H>>) -> Self
    where
        H: JavaScriptHostBindings + 'static,
    {
        let realm = runtime.CreateRealm(global);
        Self { runtime, realm }
    }

    pub fn Realm(&self) -> &JavaScriptRealm {
        &self.realm
    }

    /// Install the new Window selected by DocumentLoader's commit transaction.
    /// Chromium DocumentLoader.cc:2849-2867 constructs a new LocalDOMWindow for
    /// this branch; it does not clear the old global object's properties.
    ///
    /// The caller has completed old-Window teardown and released its invocation
    /// scope before borrowing the engine here. The returned realm retains the
    /// old Window's bindings and wrappers for their original document lifetime;
    /// the new host must bind the newly installed Document. Initial-empty-Window
    /// reuse is a separate commit branch and must not call this operation.
    pub fn InstallNewWindow(
        &mut self,
        global: Rc<RefCell<dyn JavaScriptHostBindings>>,
    ) -> JavaScriptRealm {
        let realm = self.runtime.CreateRealm(global);
        std::mem::replace(&mut self.realm, realm)
    }

    /// Temporary adapter for the existing parser/module scheduler. New Page
    /// code should prefer the complete-task methods on this type.
    pub fn Runtime(&self) -> &dyn JavaScriptRuntime {
        &*self.runtime
    }

    /// Temporary adapter for the existing parser/module scheduler.
    pub fn RuntimeMut(&mut self) -> &mut dyn JavaScriptRuntime {
        &mut *self.runtime
    }

    /// Temporary split adapter for lifecycle code that already accepts the
    /// runtime and realm as separate parameters.
    pub fn RuntimeAndRealm(&mut self) -> (&mut dyn JavaScriptRuntime, &JavaScriptRealm) {
        (&mut *self.runtime, &self.realm)
    }

    pub fn SupportsModules(&self) -> bool {
        self.runtime.SupportsModules()
    }

    pub fn SetModuleCompilationWake(&mut self, wake: Option<JavaScriptModuleCompilationWake>) {
        self.runtime.SetModuleCompilationWake(wake);
    }

    /// Trusted realm initialization. Bootstrap evaluation is not a web task,
    /// so it does not run a microtask checkpoint between source fragments.
    pub fn EvaluateBootstrap(&mut self, sources: &[ScriptSource]) -> Vec<JavaScriptException> {
        sources
            .iter()
            .filter_map(|source| {
                self.runtime
                    .EvaluateBootstrap(&self.realm, &source.source, &source.source_name)
                    .exception
            })
            .collect()
    }

    pub fn Evaluate(&mut self, source: &str, source_name: &str) -> ScriptExecution {
        let result = self.EvaluateRaw(source, source_name);
        let pending_exceptions = self.Checkpoint();
        ScriptExecution {
            result,
            pending_exceptions,
        }
    }

    /// Embedder-internal evaluation inside a larger task. The caller must
    /// finish that task with `Checkpoint`.
    pub fn EvaluateRaw(&mut self, source: &str, source_name: &str) -> JavaScriptResult {
        self.runtime.Evaluate(&self.realm, source, source_name)
    }

    pub fn Call(
        &mut self,
        function: &JavaScriptFunction,
        receiver: &HostValue,
        arguments: &[HostValue],
    ) -> ScriptExecution {
        let result = self
            .runtime
            .Call(&self.realm, function, receiver, arguments);
        let pending_exceptions = self.Checkpoint();
        ScriptExecution {
            result,
            pending_exceptions,
        }
    }

    /// Complete the microtask checkpoint at the end of a host-dispatched task.
    pub fn Checkpoint(&mut self) -> Vec<JavaScriptException> {
        self.runtime.PerformMicrotaskCheckpoint();
        self.runtime.TakePendingExceptions(&self.realm)
    }
}

/// One Document's script executor: the Agent's ScriptEngine, held weakly
/// because the Page owns the Agent, and the Document's realm once its
/// Window exists (ScriptController's WindowProxy setup). The root document
/// binds its Window's realm weakly; a child frame holds its realm; a child
/// document commits its realm when its Window is created.
pub struct DocumentScriptExecutor {
    engine: std::rc::Weak<RefCell<ScriptEngine>>,
    realm: RefCell<Option<DocumentRealm>>,
}

enum DocumentRealm {
    Held(crate::javascript_runtime::JavaScriptRealm),
    Weak(crate::javascript_runtime::WeakJavaScriptRealm),
}

impl DocumentScriptExecutor {
    /// An executor whose realm arrives later (`BindWeak` or `Commit`).
    pub fn new(engine: std::rc::Weak<RefCell<ScriptEngine>>) -> Rc<Self> {
        Rc::new(Self {
            engine,
            realm: RefCell::new(None),
        })
    }
    /// An executor over an existing realm it keeps alive.
    pub fn ForRealm(
        engine: std::rc::Weak<RefCell<ScriptEngine>>,
        realm: crate::javascript_runtime::JavaScriptRealm,
    ) -> Rc<Self> {
        Rc::new(Self {
            engine,
            realm: RefCell::new(Some(DocumentRealm::Held(realm))),
        })
    }
    /// Binds the Window's realm without owning it (one realm per Document).
    pub fn BindWeak(&self, realm: &crate::javascript_runtime::JavaScriptRealm) {
        let mut slot = self.realm.borrow_mut();
        assert!(slot.is_none(), "one realm per Document executor");
        *slot = Some(DocumentRealm::Weak(realm.Downgrade()));
    }
    /// Commits the realm of the Window created for this Document.
    pub fn Commit(&self, realm: crate::javascript_runtime::JavaScriptRealm) {
        *self.realm.borrow_mut() = Some(DocumentRealm::Held(realm));
    }
    fn Engine(&self) -> Rc<RefCell<ScriptEngine>> {
        self.engine.upgrade().expect("live Agent ScriptEngine")
    }
}

impl ScriptExecutor for DocumentScriptExecutor {
    fn SupportsModules(&self) -> bool {
        self.Engine().borrow().SupportsModules()
    }
    fn SetModuleCompilationWake(
        &self,
        wake: Option<crate::javascript_runtime::JavaScriptModuleCompilationWake>,
    ) {
        self.Engine().borrow_mut().SetModuleCompilationWake(wake);
    }
    fn WithRuntimeAndRealm(
        &self,
        callback: &mut dyn FnMut(
            &mut dyn crate::javascript_runtime::JavaScriptRuntime,
            &crate::javascript_runtime::JavaScriptRealm,
        ),
    ) {
        let engine = self.Engine();
        let realm = match &*self.realm.borrow() {
            Some(DocumentRealm::Held(realm)) => realm.clone(),
            Some(DocumentRealm::Weak(realm)) => {
                realm.Upgrade().expect("task belongs to its original live realm")
            }
            None => panic!("Window committed before script execution"),
        };
        callback(engine.borrow_mut().RuntimeMut(), &realm);
    }
}
