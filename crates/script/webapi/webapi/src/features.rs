//! Blink ModulesInitializer and LocalDOMWindow supplements. Factories and
//! IDL are shared by a profile. Native objects belong to a single Window
//! or Document, never to the registry.
pub use crate::dom_bindings::WindowWrapperStore;
use crate::realm_global::WindowJavaScriptBindings;
use javascript::javascript_runtime::{HostCall, HostContinuation, HostResult, HostValue};
use memory_allocator::{AllocatedString, MemoryAllocator};
use std::{
    collections::HashMap,
    rc::Rc,
    sync::{Arc, OnceLock},
};
use webapi_bindings::idl::IDLInterfaceEntry;

pub trait WebApiFeature {
    fn install(self, registry: &mut WebApiRegistry);
}

/// Immutable after assembly. Clones share compiled-in definitions, never
/// JS objects. Adding a feature to a clone invalidates only its own cache.
#[derive(Clone, Default)]
pub struct WebApiFeatures {
    registry: Arc<WebApiRegistry>,
    /// A profile's backend is independent of its optional IDL registrations.
    pub crypto: Option<Arc<dyn webapi_bindings::webcrypto::CryptoProvider>>,
    pub media: media::MediaPlayerFactory,
    pub images: Option<Arc<dyn webapi_canvas::ImageProvider>>,
}

impl WebApiFeatures {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, feature: impl WebApiFeature) -> Self {
        self.register(feature);
        self
    }

    pub fn register(&mut self, feature: impl WebApiFeature) {
        let registry = Arc::make_mut(&mut self.registry);
        registry.source.take();
        feature.install(registry);
    }

    /// A profile owns its generated WebIDL source. Never charge the first
    /// Window that happens to initialize the shared cache.
    pub fn set_source_allocator(&mut self, owner: MemoryAllocator) {
        let registry = Arc::make_mut(&mut self.registry);
        registry.source.take();
        registry.source_allocator = owner;
    }

    pub fn dom_source(&self) -> &str {
        self.registry.source.get_or_init(|| {
            let mut sources: Vec<(&str, &str)> = self.registry.scripts.clone();
            sources.push(("partial interfaces", &self.registry.attributes));
            let mut source = crate::BuildDOMBootstrap(&sources);
            source.shrink_to_fit();
            Arc::new(AllocatedString::new_in(source, &self.registry.source_allocator))
        })
    }

    pub fn window_source(&self) -> String {
        let mut source = webapi_bindings::bootstrap::WindowBootstrapSource(self.crypto.is_some());
        for native in &self.registry.natives {
            crate::AppendInstaller(&mut source, native.name, native.installer);
        }
        source
    }

    pub(crate) fn interface(&self, name: &str) -> Option<&'static IDLInterfaceEntry> {
        crate::dom_bindings::RealmInterface(name).or_else(|| self.registry.interfaces.get(name).copied())
    }

    pub(crate) fn modules(&self) -> &WebApiRegistry {
        &self.registry
    }
}

type WindowFactory = Arc<dyn Fn(Rc<WindowWrapperStore>) -> Rc<dyn WindowSupplement> + Send + Sync>;
type CanvasFactory = fn() -> Box<dyn CanvasContexts>;
#[derive(Clone)]
pub(crate) struct NativeRegistration {
    pub name: &'static str,
    installer: &'static str,
    pub create: fn(&WindowJavaScriptBindings) -> Box<dyn WindowNative>,
}

#[derive(Clone, Default)]
pub struct WebApiRegistry {
    pub(crate) interfaces: HashMap<&'static str, &'static IDLInterfaceEntry>,
    pub(crate) window_constructors: Vec<&'static str>,
    scripts: Vec<(&'static str, &'static str)>,
    attributes: String,
    source_allocator: MemoryAllocator,
    source: OnceLock<Arc<AllocatedString>>,
    pub(crate) supplements: Vec<WindowFactory>,
    pub(crate) canvas: Vec<CanvasFactory>,
    pub(crate) canvas_encoder: Option<canvas::canvas_async_blob_creator::CanvasEncoder>,
    pub(crate) canvas_modules: webapi_bindings::bootstrap::CanvasModules,
    pub(crate) natives: Vec<NativeRegistration>,
}

impl WebApiRegistry {
    /// Install the generated IDL metadata and JS as a pair. A supplement
    /// may add attributes to existing prototypes in the same bootstrap scope.
    pub fn bindings(
        &mut self,
        entries: &'static [&'static IDLInterfaceEntry],
        script: &'static str,
    ) {
        for &entry in entries {
            assert!(
                crate::dom_bindings::RealmInterface(entry.name).is_none()
                    && self.interfaces.insert(entry.name, entry).is_none(),
                "duplicate WebIDL interface {}",
                entry.name
            );
        }
        self.scripts.push(("module", script));
    }

    /// The result lives in the Window namespace even after replacement
    /// of its initial Document.
    pub fn window_constructor(&mut self, name: &'static str) {
        assert!(self.interfaces.contains_key(name));
        self.window_constructors.push(name);
    }

    /// Install readonly attributes on the existing global or prototype using
    /// the same native getter as generated IDL. Only trusted module definitions
    /// participate in bootstrap.
    pub fn readonly(&mut self, interface: &'static str, member: &'static str) {
        use std::fmt::Write;
        let target = if interface == "Window" {
            "globalThis".to_owned()
        } else {
            format!("{interface}.prototype")
        };
        writeln!(
            &mut self.attributes,
            "idlAttribute({target}, '{interface}', '{member}', false, undefined, false);"
        )
        .unwrap();
    }

    pub fn window(
        &mut self,
        create: impl Fn(Rc<WindowWrapperStore>) -> Rc<dyn WindowSupplement> + Send + Sync + 'static,
    ) {
        self.supplements.push(Arc::new(create));
    }

    pub fn canvas(&mut self, create: CanvasFactory) {
        self.canvas.push(create);
    }

    /// The installer captures the private native and removes its global.
    pub fn native(
        &mut self,
        name: &'static str,
        installer: &'static str,
        create: fn(&WindowJavaScriptBindings) -> Box<dyn WindowNative>,
    ) {
        assert!(
            !self.natives.iter().any(|n| n.name == name),
            "duplicate Window native {name}"
        );
        self.natives.push(NativeRegistration {
            name,
            installer,
            create,
        });
    }
}

pub type LocalObject<'a> = dyn Fn(&HostValue) -> Option<u64> + 'a;
pub trait WindowSupplement {
    fn prepare(
        self: Rc<Self>,
        call: &HostCall<'_>,
        local: &LocalObject<'_>,
    ) -> Option<HostContinuation>;
    fn implements(&self, receiver: u64, interface: &str) -> Option<bool>;
    fn context_destroyed(&self);
    fn needs_begin_frame(&self) -> bool {
        false
    }
    fn begin_frame(&self, _time: std::time::Instant) {}
    fn observe_placeholder(
        &self,
        _placeholder: &Arc<canvas::offscreen_canvas_placeholder::OffscreenCanvasPlaceholder>,
        _did_draw: &Rc<dyn Fn()>,
    ) {
    }
}

pub trait WindowNative {
    fn prepare(
        &self,
        window: &WindowJavaScriptBindings,
        arguments: &[HostValue],
    ) -> HostContinuation;
}

pub trait CanvasContexts {
    fn get_context(
        &self,
        canvas: u64,
        owner: &dyn Fn() -> Rc<std::cell::RefCell<canvas::HTMLCanvasElementState>>,
        name: &str,
        kind: canvas::CanvasContextType,
        attributes: canvas::CanvasContextCreationAttributesCore,
    ) -> Option<HostResult>;
    fn interface(&self, id: u64) -> Option<&'static str>;
    fn implements(&self, id: u64, interface: &str) -> Option<bool>;
    fn prepare(&self, id: u64, member: &str, arguments: &[HostValue]) -> Option<HostContinuation>;
    fn call(
        &self,
        id: u64,
        member: &str,
        arguments: &[HostValue],
        dirty: &mut dyn FnMut(u64),
    ) -> Option<HostResult>;
}
