//! Context-local ScriptWrappable/DOMDataStore identity. A securely reused
//! Window keeps its global; each Document's bindings and HostGraph retain
//! independent native-id spaces. No clone wire format or author hook is used.
use super::*;
use std::rc::Weak;

pub(super) type WrapperOrigins = host_graph::GraphMap<(usize, usize), (Weak<RefCell<State>>, HostObjectId)>;
// Per-context instance templates. Hold the prototype identity weakly, like
// the wrapper index. Derived interfaces share their parent's member list
// until they install additional members. No script runs during wrapping.
type InstanceMembers = Rc<Vec<(PropKey, Property), MemoryAllocator>>;
struct InstanceTemplate {
    _prototype: WeakObject,
    members: InstanceMembers,
}

pub(super) struct NamespaceRegistry {
    templates: RefCell<host_graph::GraphMap<(usize, usize), InstanceTemplate>>,
    root: RefCell<Weak<RefCell<State>>>,
    states: RefCell<Vec<Rc<RefCell<State>>, MemoryAllocator>>,
    wrappers: Rc<RefCell<WrapperOrigins>>,
    active: RefCell<Option<Weak<RefCell<State>>>>,
    global_objects: RefCell<host_graph::GraphSet<HostObjectId>>,
    window_host: Cell<bool>,
    document_namespaces_bound: Cell<bool>,
    current_document: RefCell<Weak<RefCell<State>>>,
    owners: RefCell<host_graph::GraphMap<HostObjectOwnerIdentity, Weak<RefCell<State>>>>,
}
impl NamespaceRegistry {
    /// V8's inherited instance template (idl_member_installer.cc:245-252,
    /// 355-362). Store the realm's existing getter and method identities.
    pub(super) fn RegisterTemplate(
        &self,
        ctx: &mut Context,
        prototype: &JsObject,
        args: &[Value],
    ) -> JsResult<()> {
        let Some((parent, entries)) = args.split_first() else {
            return Ok(());
        };
        let inherited = parent.as_object().and_then(|p| self.InstanceMembers(p));
        if entries.is_empty() && inherited.is_none() {
            return Ok(());
        }
        let mut members = inherited.unwrap_or_else(|| {
            Rc::new(Vec::new_in(ctx.host_graph_allocator().clone()))
        });
        let mut entries = entries.chunks_exact(3);
        if !entries.remainder().is_empty() {
            return Err(ctx.type_error("invalid instance member registration"));
        }
        for entry in &mut entries {
            let [Value::Str(name), callback, setter] = entry else {
                return Err(ctx.type_error("invalid instance member name"));
            };
            if !ctx.is_callable(callback) {
                return Err(ctx.type_error("invalid instance callback"));
            }
            let property = if setter.is_null() {
                Property::data(callback.clone(), PropFlags::ENUMERABLE)
            } else {
                let set = match setter {
                    Value::Undefined => None,
                    value if ctx.is_callable(value) => Some(value.clone()),
                    _ => return Err(ctx.type_error("invalid instance setter")),
                };
                Property::accessor(Some(callback.clone()), set, PropFlags::ENUMERABLE)
            };
            Rc::make_mut(&mut members).push((PropKey::from_string(name), property));
        }
        self.templates.borrow_mut().insert(prototype.identity(), InstanceTemplate {
            _prototype: WeakObject::new(prototype),
            members,
        });
        Ok(())
    }

    pub(super) fn InstanceMembers(&self, prototype: &JsObject) -> Option<InstanceMembers> {
        self.templates.borrow().get(&prototype.identity()).map(|t| t.members.clone())
    }

    pub(super) fn WithWrappers(
        wrappers: Rc<RefCell<WrapperOrigins>>,
        owner: &MemoryAllocator,
    ) -> Self {
        Self {
            templates: RefCell::new(HashMap::new_in(owner.clone())),
            root: Default::default(),
            states: RefCell::new(Vec::new_in(owner.clone())),
            wrappers,
            active: Default::default(),
            global_objects: RefCell::new(std::collections::HashSet::new_in(owner.clone())),
            window_host: Cell::new(false),
            document_namespaces_bound: Cell::new(false),
            current_document: Default::default(),
            owners: RefCell::new(HashMap::new_in(owner.clone())),
        }
    }
    pub(super) fn RemoveWrapperIdentity(&self, identity: (usize, usize)) {
        self.wrappers.borrow_mut().remove(&identity);
    }
}
pub(super) struct NamespaceScope {
    registry: Rc<NamespaceRegistry>,
    previous: Option<Weak<RefCell<State>>>,
}
impl JavaScriptHostObjectNamespaceScope for NamespaceScope {}
impl Drop for NamespaceScope {
    fn drop(&mut self) {
        *self.registry.active.borrow_mut() = self.previous.take();
        ENTERED.with(|entered| entered.borrow_mut().pop());
    }
}
thread_local! {
    /// The namespaces entered on this thread, innermost last, across every
    /// Context (a same-origin frame's realm has its own registry): the
    /// innermost is the namespace a host call's arguments were localized
    /// to, so a wrapper still tagged with another namespace names an object
    /// of another Document's bindings.
    static ENTERED: RefCell<Vec<Weak<RefCell<State>>>> = const { RefCell::new(Vec::new()) };
}
pub(super) fn Enter(state: &Rc<RefCell<State>>) -> NamespaceScope {
    let registry = state.borrow().namespaces.clone();
    let previous = registry.active.borrow_mut().replace(Rc::downgrade(state));
    ENTERED.with(|entered| entered.borrow_mut().push(Rc::downgrade(state)));
    NamespaceScope { registry, previous }
}
/// `Enter(state)`, or no scope when `state` is already both the innermost
/// namespace entered on this thread and its registry's active namespace
/// (the inner enter of a host function's call, `invoke_with_receiver` under
/// `HostFunction::call`, compared by pointer).
///
/// Skipping is equivalent because scopes nest (every `NamespaceScope` is a
/// lexical guard, the host's `EnterHostObjectNamespace` scopes included, so
/// one entered inside this one is dropped before it): `Enter` would push
/// `state` on top of `state` and replace the active `state` with itself,
/// saving `state` as `previous`, and its drop would restore that same
/// active namespace and pop the pushed entry. While it is held,
/// `Entered()` and `Active()` answer `state` either way, and nothing reads
/// `ENTERED` below its innermost entry. (`Clear`, which resets the active
/// namespace, runs only when the runtime is dropped, never inside one of
/// its host calls.) A `Weak` keeps its allocation alive, so an entry equal
/// to `state`'s pointer names `state` itself.
pub(super) fn EnterUnlessInnermost(state: &Rc<RefCell<State>>) -> Option<NamespaceScope> {
    let innermost = ENTERED.with(|entered| {
        entered
            .borrow()
            .last()
            .is_some_and(|top| std::ptr::eq(top.as_ptr(), Rc::as_ptr(state)))
    });
    let active = innermost
        && state
            .borrow()
            .namespaces
            .active
            .borrow()
            .as_ref()
            .is_some_and(|active| std::ptr::eq(active.as_ptr(), Rc::as_ptr(state)));
    (!active).then(|| Enter(state))
}
/// The innermost namespace entered on this thread (`ENTERED`).
pub(super) fn Entered() -> Option<Rc<RefCell<State>>> {
    ENTERED.with(|entered| entered.borrow().last().and_then(Weak::upgrade))
}
pub(super) fn Active(state: &Rc<RefCell<State>>) -> Rc<RefCell<State>> {
    state
        .borrow()
        .namespaces
        .active
        .borrow()
        .as_ref()
        .and_then(Weak::upgrade)
        .unwrap_or_else(|| state.clone())
}
pub(super) fn Initialize(state: &Rc<RefCell<State>>) {
    *state.borrow().namespaces.root.borrow_mut() = Rc::downgrade(state);
    let window = state.borrow().global_host.borrow().IsWindowHost();
    state.borrow().namespaces.window_host.set(window);
}
pub(super) fn Create(
    state: &Rc<RefCell<State>>,
    host: Rc<RefCell<dyn JavaScriptHostBindings>>,
    initial: bool,
) -> Result<JavaScriptHostObjectNamespace, JavaScriptException> {
    if initial {
        let mut state_ = state.borrow_mut();
        if state_.object_host.is_some() {
            return Err(JavaScriptException {
                message: "initial host namespace is already bound".into(),
                ..Default::default()
            });
        }
        match (&state_.host_graph.source, host.borrow().ObjectTraceSource()) {
            (Some(existing), Some(source)) if Rc::ptr_eq(existing, &source) => {}
            (None, None) => {}
            _ => {
                return Err(JavaScriptException {
                    message: "initial namespace must retain the original host graph".into(),
                    ..Default::default()
                })
            }
        }
        if let Some(owner) = host.borrow().NativeObjectOwnerIdentity() {
            state_
                .namespaces
                .owners
                .borrow_mut()
                .insert(owner, Rc::downgrade(state));
        }
        state_.document_owner = host
            .borrow()
            .NativeDocumentOwner()
            .map(|owner| Rc::downgrade(&owner));
        state_.serializer = host.borrow().ScriptValueSerializerDelegate();
        state_.object_host = Some(host);
        state_.namespaces.document_namespaces_bound.set(true);
        *state_.namespaces.current_document.borrow_mut() = Rc::downgrade(state);
        return Ok(JavaScriptHostObjectNamespace::new(state.clone()));
    }
    let root = state.borrow();
    if root.object_host.is_none() {
        return Err(JavaScriptException {
            message: "initial Document namespace must be installed first".into(),
            ..Default::default()
        });
    }
    let namespace = Rc::new(RefCell::new(State {
        host: host.clone(),
        realms: root.realms.clone(),
        agent_identity: root.agent_identity,
        native_properties: None,
        document_object: host.borrow().DocumentHostObjectId(),
        document_owner: host
            .borrow()
            .NativeDocumentOwner()
            .map(|owner| Rc::downgrade(&owner)),
        object_host: None,
        global_host: root.global_host.clone(),
        serializer: host.borrow().ScriptValueSerializerDelegate(),
        global_serializer: root.global_serializer.clone(),
        clone_hooks: root.clone_hooks.clone(),
        global: root.global.clone(),
        wrappers: HashMap::new_in(root.host_graph.owner.clone()),
        host_graph: HostGraph::new(host.borrow().ObjectTraceSource(), &root.host_graph.owner),
        wrapper_ids: HashMap::new_in(root.host_graph.owner.clone()),
        fallbacks: HashMap::new_in(root.host_graph.owner.clone()),
        methods: HashMap::new_in(root.host_graph.owner.clone()),
        same_object_attributes: HashMap::new_in(root.host_graph.owner.clone()),
        reflect_get: root.reflect_get.clone(),
        reflect_set: root.reflect_set.clone(),
        hooks: root.hooks.clone(),
        namespaces: root.namespaces.clone(),
        realm: root.realm.clone(),
    }));
    if let Some(owner) = host.borrow().NativeObjectOwnerIdentity() {
        assert!(root
            .namespaces
            .owners
            .borrow_mut()
            .insert(owner, Rc::downgrade(&namespace))
            .is_none());
    }
    root.namespaces.states.borrow_mut().push(namespace.clone());
    Ok(JavaScriptHostObjectNamespace::new(namespace))
}
pub(super) fn SelectDocument(
    state: &Rc<RefCell<State>>,
    namespace: &JavaScriptHostObjectNamespace,
) {
    let selected = StateFor(namespace);
    let registry = state.borrow().namespaces.clone();
    assert!(Rc::ptr_eq(&registry, &selected.borrow().namespaces));
    *registry.current_document.borrow_mut() = Rc::downgrade(&selected);
}
pub(super) fn StateFor(namespace: &JavaScriptHostObjectNamespace) -> Rc<RefCell<State>> {
    namespace
        .ImplementationOwner::<RefCell<State>>()
        .expect("namespace belongs to QuickJS")
}
pub(super) fn Tagged(value: &HostValue) -> Option<(Rc<RefCell<State>>, &HostValue)> {
    let HostValue::Retained(owner, value) = value else {
        return None;
    };
    let namespace = if let Some(reference) = owner.downcast_ref::<JavaScriptNativeObjectReference>()
    {
        reference.Namespace().Upgrade()?
    } else {
        owner
            .downcast_ref::<WeakJavaScriptHostObjectNamespace>()?
            .Upgrade()?
    };
    Some((StateFor(&namespace), value))
}
pub(super) fn TaggedIn<'a>(
    state: &Rc<RefCell<State>>,
    value: &'a HostValue,
) -> Option<(Rc<RefCell<State>>, &'a HostValue)> {
    if let Some(tagged) = Tagged(value) {
        return Some(tagged);
    }
    let HostValue::Retained(owner, value) = value else {
        return None;
    };
    let owner = owner.downcast_ref::<HostObjectOwnerIdentity>()?;
    let registry = state.borrow().namespaces.clone();
    let namespace = registry.owners.borrow().get(owner)?.upgrade()?;
    Some((namespace, value))
}
pub(super) fn WrapperOrigin(
    state: &Rc<RefCell<State>>,
    object: &JsObject,
) -> Option<(Rc<RefCell<State>>, HostObjectId)> {
    // A read of the registry's wrapper map under the state's shared borrow
    // (no handle of the registry is cloned: this runs for every object
    // argument of every host call). Nothing here borrows a state mutably.
    let entry = state
        .borrow()
        .namespaces
        .wrappers
        .borrow()
        .get(&object.identity())
        .cloned()?;
    Some((entry.0.upgrade()?, entry.1))
}
pub(super) fn RegisterWrapper(state: &Rc<RefCell<State>>, object: &JsObject, id: HostObjectId) {
    state
        .borrow()
        .namespaces
        .wrappers
        .borrow_mut()
        .insert(object.identity(), (Rc::downgrade(state), id));
}
/// `JavaScriptHostObjectNamespace::MoveWrapper`: the wrapper object of `id`
/// in `from` becomes the wrapper of `new_id` in `to` (a node adopted into
/// another Document's arena). The JS object, its prototype, its expandos and
/// its traced cell stay the same (Blink keeps one wrapper per Node across
/// adoption, in its creation context); only the namespace entries naming it
/// change: `from` forgets it, `to` answers it for `new_id`, and both
/// registries resolve its identity to `(to, new_id)`.
pub(super) fn MoveWrapper(
    from: &Rc<RefCell<State>>,
    id: HostObjectId,
    to: &Rc<RefCell<State>>,
    new_id: HostObjectId,
) -> bool {
    if Rc::ptr_eq(from, to) {
        return false;
    }
    let (Ok(mut source), Ok(mut destination)) = (from.try_borrow_mut(), to.try_borrow_mut()) else {
        return false;
    };
    let Some(wrapper) = source.wrappers.remove(&id) else {
        return false;
    };
    let identity = wrapper.object.identity();
    source.wrapper_ids.remove(&identity);
    if wrapper.object.get().is_none() {
        // A collected wrapper has no identity left to keep.
        source.namespaces.RemoveWrapperIdentity(identity);
        return false;
    }
    if let Some(cell) = source.host_graph.TakeCell(id) {
        destination.host_graph.AdoptCell(new_id, cell);
    }
    destination.wrapper_ids.insert(identity, new_id);
    if let Some(previous) = destination.wrappers.insert(new_id, wrapper) {
        let previous = previous.object.identity();
        if previous != identity {
            destination.wrapper_ids.remove(&previous);
            destination.namespaces.RemoveWrapperIdentity(previous);
        }
    }
    for registry in [&source.namespaces, &destination.namespaces] {
        registry
            .wrappers
            .borrow_mut()
            .insert(identity, (Rc::downgrade(to), new_id));
    }
    true
}
pub(super) fn RemoveWrapper(state: &Rc<RefCell<State>>, identity: (usize, usize)) {
    state
        .borrow()
        .namespaces
        .wrappers
        .borrow_mut()
        .remove(&identity);
}
/// The Window (id 0) or one of its realm-lifetime host objects.
pub(super) fn IsGlobalObject(state: &Rc<RefCell<State>>, id: HostObjectId) -> bool {
    id == 0
        || state
            .borrow()
            .namespaces
            .global_objects
            .borrow()
            .contains(&id)
}
pub(super) fn ObjectState(state: &Rc<RefCell<State>>, id: HostObjectId) -> Rc<RefCell<State>> {
    let registry = state.borrow().namespaces.clone();
    if id == 0 || registry.global_objects.borrow().contains(&id) {
        return state
            .borrow()
            .namespaces
            .root
            .borrow()
            .upgrade()
            .expect("live Context root");
    }
    state.clone()
}
pub(super) fn ObjectHost(
    state: &Rc<RefCell<State>>,
    id: HostObjectId,
) -> Rc<RefCell<dyn JavaScriptHostBindings>> {
    let state_ = state.borrow();
    if id == 0
        || state_.namespaces.global_objects.borrow().contains(&id)
        || state_.document_object == Some(id)
            && state_
                .namespaces
                .current_document
                .borrow()
                .upgrade()
                .is_some_and(|current| Rc::ptr_eq(&current, state))
    {
        state_.global_host.clone()
    } else {
        state_.object_host.as_ref().unwrap_or(&state_.host).clone()
    }
}
/// Called only after the host borrow is released. Conversion and GC must not
/// borrow Window while an InvokeWithRuntime continuation is already in it.
pub(super) fn RecordGlobalResult(state: &Rc<RefCell<State>>, value: &HostValue) {
    let (host, registry) = {
        let state = state.borrow();
        (state.global_host.clone(), state.namespaces.clone())
    };
    match value {
        HostValue::Object(object) if host.borrow().OwnsGlobalHostObject(object.id) => {
            registry.global_objects.borrow_mut().insert(object.id);
        }
        HostValue::Array(values) => {
            for value in values {
                RecordGlobalResult(state, value);
            }
        }
        HostValue::Record(values) => {
            for (_, value) in values {
                RecordGlobalResult(state, value);
            }
        }
        _ => {}
    }
}
pub(super) fn IsWindow(state: &Rc<RefCell<State>>) -> bool {
    let state = state.borrow();
    state.namespaces.window_host.get() && state.namespaces.document_namespaces_bound.get()
}
pub(super) fn Localize(value: &mut HostValue, state: &Rc<RefCell<State>>) {
    while TaggedIn(state, value).is_some_and(|(origin, _)| Rc::ptr_eq(&origin, state)) {
        let HostValue::Retained(_, inner) = std::mem::take(value) else {
            unreachable!()
        };
        *value = *inner;
    }
    match value {
        HostValue::Array(values) => {
            for value in values {
                Localize(value, state);
            }
        }
        HostValue::Record(values) => {
            for (_, value) in values {
                Localize(value, state);
            }
        }
        _ => {}
    }
}
/// The `index`th state of States() (0 is the Context root), without
/// collecting the registry: the per-host-call graph sync walks it in place.
pub(super) fn StateAt(registry: &NamespaceRegistry, index: usize) -> Option<Rc<RefCell<State>>> {
    if index == 0 {
        return registry.root.borrow().upgrade();
    }
    registry.states.borrow().get(index - 1).cloned()
}
/// Whether `probe` holds for some state of the registry (the Context root
/// first), visiting them in place: neither the registry nor a state handle
/// is cloned, so the per-call clean-graph check allocates nothing.
///
/// `caller` is a live state the caller already holds (the namespace of the
/// host call). When the root `Weak` points at that same allocation the root
/// is probed through `caller` without an upgrade: `caller` keeps the
/// allocation's strong count above zero, so `upgrade()` would return that
/// very `Rc` and the probe would see the same `RefCell`. Any other root
/// (another state, or a dangling `Weak::new()`, whose pointer never equals a
/// live `Rc`'s) is upgraded exactly as before.
pub(super) fn AnyState(
    registry: &NamespaceRegistry,
    caller: &Rc<RefCell<State>>,
    mut probe: impl FnMut(&RefCell<State>) -> bool,
) -> bool {
    {
        let root = registry.root.borrow();
        if std::ptr::eq(root.as_ptr(), Rc::as_ptr(caller)) {
            if probe(&**caller) {
                return true;
            }
        } else if let Some(root) = root.upgrade() {
            if probe(&*root) {
                return true;
            }
        }
    }
    registry.states.borrow().iter().any(|state| probe(&**state))
}
pub(super) fn States(state: &Rc<RefCell<State>>) -> Vec<Rc<RefCell<State>>> {
    let registry = state.borrow().namespaces.clone();
    let mut states = vec![registry.root.borrow().upgrade().expect("live Context root")];
    states.extend(registry.states.borrow().iter().cloned());
    states
}
pub(super) fn Clear(state: &Rc<RefCell<State>>) {
    let registry = state.borrow().namespaces.clone();
    registry.active.borrow_mut().take();
    registry.wrappers.borrow_mut().retain(|_, (origin, _)| {
        origin
            .upgrade()
            .is_some_and(|origin| !Rc::ptr_eq(&origin.borrow().namespaces, &registry))
    });
    registry.templates.borrow_mut().clear();
    registry.owners.borrow_mut().clear();
    registry
        .current_document
        .borrow_mut()
        .clone_from(&Weak::new());
    registry.states.borrow_mut().clear();
}
