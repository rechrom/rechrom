//! Experimental browser JS backend for trusted scripts. A document Worker
//! owns its host VM. Rechrom remains responsible for WebIDL, DOM and input.
#![allow(non_snake_case)]
mod bindings;
mod host;
mod values;
use dom_values::task_attribution::TaskAttributionTracker;
use javascript::javascript_runtime::*;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    rc::{Rc, Weak},
};
use values::Js;

type Bindings = Rc<RefCell<dyn JavaScriptHostBindings>>;
type Callback = dyn Fn(&mut Host, &[Js]) -> Result<Js, Js>;
thread_local! {
    static REALMS: RefCell<HashMap<u32,Weak<Realm>>> = RefCell::default();
    static NEXT: Cell<u32> = const {Cell::new(1)};
}
fn fresh() -> u32 {
    NEXT.with(|n| {
        let i = n.get();
        n.set(i.checked_add(1).unwrap());
        i
    })
}

pub struct WebScriptRuntimeProvider;
impl ScriptRuntimeProvider for WebScriptRuntimeProvider {
    fn create_runtime(&self, _: RuntimeOptions) -> Box<dyn JavaScriptRuntime> {
        Box::new(Runtime::default())
    }
}

#[derive(Default)]
struct Runtime(Vec<Weak<Realm>>);
struct Realm {
    id: u32,
    global: Bindings,
    context: JavaScriptCallbackContext,
    tracker: Rc<TaskAttributionTracker>,
    root: Rc<Namespace>,
    selected: RefCell<Rc<Namespace>>,
    active: Rc<Cell<u32>>,
    spaces: RefCell<HashMap<u32, Weak<Namespace>>>,
    callbacks: RefCell<Vec<Rc<Callback>>>,
    tasks: RefCell<VecDeque<JavaScriptNativeMicrotask>>,
    run_task: RefCell<Js>,
    depth: Rc<Cell<usize>>,
    pending: RefCell<Vec<JavaScriptException>>,
    tool: Rc<Cell<Option<[u64; 2]>>>,
}
struct Namespace {
    key: u32,
    realm: Weak<Realm>,
    host: RefCell<Bindings>,
    owner: Cell<Option<HostObjectOwnerIdentity>>,
    wrappers: RefCell<HashMap<u64, Js>>,
}
impl Namespace {
    fn new(realm: Weak<Realm>, host: Bindings) -> Rc<Self> {
        let owner = Cell::new(host.borrow().NativeObjectOwnerIdentity());
        Rc::new(Self {
            realm,
            owner,
            host: RefCell::new(host),
            key: fresh(),
            wrappers: Default::default(),
        })
    }
}
impl HostNamespace for Namespace {
    fn NativeDocumentOwner(&self) -> Option<Rc<dyn std::any::Any>> {
        self.host.borrow().try_borrow().ok()?.NativeDocumentOwner()
    }
    fn MoveWrapper(
        self: Rc<Self>,
        id: u64,
        destination: &JavaScriptHostObjectNamespace,
        new_id: u64,
    ) -> bool {
        let Some(to) = destination.ImplementationOwner::<Self>() else {
            return false;
        };
        let Some(realm) = self.realm.upgrade() else {
            return false;
        };
        let Some(wrapper) = self.wrappers.borrow_mut().remove(&id) else {
            return false;
        };
        let _ = Js::run(
            realm.id,
            "tag",
            &[
                wrapper.clone(),
                Js::num(to.key as f64),
                Js::string(&new_id.to_string()),
            ],
        );
        to.wrappers.borrow_mut().insert(new_id, wrapper);
        true
    }
    fn IsEntered(&self) -> bool {
        self.realm
            .upgrade()
            .is_some_and(|r| r.active.get() == self.key)
    }
}
struct Restore<T: Copy>(Rc<Cell<T>>, T);
impl<T: Copy> Drop for Restore<T> {
    fn drop(&mut self) {
        self.0.set(self.1);
    }
}
impl<T: Copy> Restore<T> {
    fn set(cell: &Rc<Cell<T>>, v: T) -> Self {
        Self(cell.clone(), cell.replace(v))
    }
}
impl JavaScriptHostObjectNamespaceScope for Restore<u32> {}
impl JavaScriptScriptToolInvocationScope for Restore<Option<[u64; 2]>> {}
impl JavaScriptMicrotaskCheckpointScope for Restore<usize> {
    fn IsOutermost(&self) -> bool {
        self.1 == 0
    }
}

struct Host(Rc<Realm>);
impl Host {
    fn realm(realm: &JavaScriptRealm) -> Self {
        Self(
            realm
                .WithImplementation::<Rc<Realm>, _>(|r| r.clone())
                .expect("host JS realm"),
        )
    }
    fn create(global: Bindings) -> JavaScriptRealm {
        let id = fresh();
        let tracker = TaskAttributionTracker::new(Default::default());
        global
            .borrow_mut()
            .BindTaskAttributionTracker(tracker.clone());
        let realm = Rc::new_cyclic(|weak| {
            let root = Namespace::new(weak.clone(), global.clone());
            Realm {
                id,
                global,
                context: JavaScriptCallbackContext::new(id.into(), 0),
                tracker,
                selected: RefCell::new(root.clone()),
                spaces: RefCell::new(HashMap::from([(root.key, Rc::downgrade(&root))])),
                root,
                active: Default::default(),
                callbacks: Default::default(),
                tasks: Default::default(),
                run_task: Default::default(),
                depth: Default::default(),
                pending: Default::default(),
                tool: Default::default(),
            }
        });
        REALMS.with_borrow_mut(|map| map.insert(id, Rc::downgrade(&realm)));
        let mut host = Host(realm.clone());
        host.install();
        let run_task = host.callback("", 0, |host, _| {
            let task = host.0.tasks.borrow_mut().pop_front();
            if let Some(task) = task {
                task(Some(host));
            }
            Ok(Js::default())
        });
        host.0.run_task.replace(run_task);
        JavaScriptRealm::WithNativeMicrotasks(realm.clone(), realm)
    }
    fn run(&self, name: &str, args: &[Js]) -> Result<Js, Js> {
        Js::run(self.0.id, name, args)
    }
    fn js(&self, name: &str, args: &[Js]) -> Js {
        self.run(name, args).unwrap_or_else(|err| {
            self.0.pending.borrow_mut().push(self.diagnostic(&err));
            Js::default()
        })
    }
    fn diagnostic(&self, err: &Js) -> JavaScriptException {
        let message = self
            .run("diagnostic", &[err.clone()])
            .map(|s| s.text())
            .unwrap_or_else(|_| "host exception".into());
        JavaScriptException {
            message,
            ..Default::default()
        }
    }
    fn script_result(&self, result: Result<Js, Js>, name: &str) -> JavaScriptResult {
        match result {
            Ok(value) => JavaScriptResult {
                value: value.value(),
                ..Default::default()
            },
            Err(error) => JavaScriptResult {
                exception: Some(JavaScriptException {
                    source_name: name.into(),
                    ..self.diagnostic(&error)
                }),
                ..Default::default()
            },
        }
    }
    fn evaluate(&self, source: Js, name: &str) -> Result<Js, Js> {
        if self.0.context.IsPaused() {
            return Err(Js::string("script execution paused"));
        }
        self.run("evaluate", &[source, Js::string(name)])
    }
    fn call(&self, f: Js, receiver: &HostValue, args: &[HostValue]) -> Result<Js, Js> {
        if self.0.context.IsPaused() {
            return Err(Js::string("script execution paused"));
        }
        let mut values = vec![f, self.encode(receiver)];
        values.extend(args.iter().map(|v| self.encode(v)));
        self.run("call", &values)
    }
    fn checkpoint(&mut self) {
        if self.0.depth.get() == 0 {
            values::microtask_checkpoint();
        }
    }
}
impl Drop for Realm {
    fn drop(&mut self) {
        self.context.Invalidate();
        REALMS.with_borrow_mut(|m| m.remove(&self.id));
        let _ = Js::run(self.id, "dispose", &[]);
    }
}
impl JavaScriptAgentMicrotasks for Realm {
    fn Enqueue(&self, task: JavaScriptNativeMicrotask) -> Result<(), NativeMicrotaskEnqueueError> {
        if !self.context.ContextIsValid() {
            return Err(NativeMicrotaskEnqueueError::RealmDestroyed);
        }
        Js::run(self.id, "enqueue", &[self.run_task.borrow().clone()])
            .map_err(|_| NativeMicrotaskEnqueueError::AllocationFailed)?;
        self.tasks.borrow_mut().push_back(task);
        Ok(())
    }
}
impl JavaScriptRuntime for Runtime {
    fn CreateRealm(&mut self, host: Bindings) -> JavaScriptRealm {
        let realm = Host::create(host);
        self.0.push(Rc::downgrade(&Host::realm(&realm).0));
        realm
    }
    fn SetScriptExecutionPaused(
        &mut self,
        r: &JavaScriptRealm,
        paused: bool,
    ) -> Result<(), JavaScriptException> {
        Host::realm(r).0.context.SetPaused(paused);
        Ok(())
    }
    fn CreateHostObjectNamespace(
        &mut self,
        r: &JavaScriptRealm,
        b: Bindings,
        initial: bool,
    ) -> Result<JavaScriptHostObjectNamespace, JavaScriptException> {
        Host::realm(r).CreateHostObjectNamespace(b, initial)
    }
    fn SelectDocumentHostObjectNamespace(
        &mut self,
        r: &JavaScriptRealm,
        n: &JavaScriptHostObjectNamespace,
    ) {
        Host::realm(r).SelectDocumentHostObjectNamespace(n)
    }
    fn WithHostRuntime(
        &mut self,
        r: &JavaScriptRealm,
        f: &mut dyn FnMut(&mut dyn JavaScriptHostRuntime),
    ) -> Result<(), JavaScriptException> {
        f(&mut Host::realm(r));
        Ok(())
    }
    fn Evaluate(&mut self, r: &JavaScriptRealm, source: &str, name: &str) -> JavaScriptResult {
        let h = Host::realm(r);
        h.script_result(h.evaluate(Js::string(source), name), name)
    }
    fn Call(
        &mut self,
        r: &JavaScriptRealm,
        f: &JavaScriptFunction,
        this: &HostValue,
        args: &[HostValue],
    ) -> JavaScriptResult {
        Host::realm(r).Call(f, this, args)
    }
    fn EnqueueMicrotask(&mut self, r: &JavaScriptRealm, f: &JavaScriptFunction) -> HostResult {
        Host::realm(r).EnqueueMicrotask(f)
    }
    fn PerformMicrotaskCheckpoint(&mut self) {
        self.0.retain(|r| {
            if let Some(r) = r.upgrade() {
                Host(r).checkpoint();
                true
            } else {
                false
            }
        });
    }
    fn TakePendingExceptions(&mut self, r: &JavaScriptRealm) -> Vec<JavaScriptException> {
        Host::realm(r).0.pending.take()
    }
}

// Exported by link-wasm.sh only in host-script builds. No pointer from a
// caller is dereferenced. Release all table borrows before nested calls.
#[no_mangle]
pub extern "C" fn rechrom_script_dispatch(realm: u32, index: usize, count: usize) -> i32 {
    let Some(realm) = REALMS.with_borrow(|m| m.get(&realm)?.upgrade()) else {
        return -Js::string("detached realm").give();
    };
    let Some(callback) = realm.callbacks.borrow().get(index).cloned() else {
        return -Js::string("unknown host callback").give();
    };
    let args: Vec<_> = (0..count).map(Js::arg).collect();
    match callback(&mut Host(realm), &args) {
        Ok(v) => v.give(),
        Err(e) => -e.give(),
    }
}
