//! Module scripts on the worker thread (Chromium at 6c1d401f): the
//! worker's Modulator (core/script/worker_modulator_impl.cc,
//! modulator_impl_base.cc) with its ModuleMap (core/script/module_map.cc),
//! the ModuleTreeLinker that fetches a module and its descendants
//! (core/script/module/module_tree_linker.cc: FetchRoot, FetchDescendants)
//! and WorkerModuleScriptFetcher / ModuleScriptFetcher's response checks
//! (core/loader/modulescript/worker_module_script_fetcher.cc,
//! module_script_fetcher.cc WasModuleLoadSuccessful).
//!
//! DedicatedWorkerGlobalScope::FetchAndRunModuleScript
//! (dedicated_worker_global_scope.cc:365-410) fetches the top-level module
//! tree with the worker's credentials mode, then WorkerGlobalScope::
//! RunWorkerScript runs it; dynamic import() from any script of the worker
//! (DynamicModuleResolver::ResolveDynamically -> Modulator::FetchTree)
//! fetches a tree through the same map. The window's module map
//! (`document_resources::module_resources`) belongs to the Document's
//! ResourceFetcher on the document thread and cannot serve a worker, so the
//! worker keeps its own, over the worker's fetch context
//! (`WorkerGlobalScopeState::StartLoad`).
//!
//! Each module request is mode "cors" (module scripts are always CORS
//! fetches): a cross-origin http(s) response must pass the CORS check
//! (network::cors::CheckAccess). A response must be a JavaScript MIME type
//! and (when HTTP) an ok status; its body decodes as UTF-8. Workers have no
//! import maps: a specifier is a URL or starts with "/", "./" or "../".
//!
//! The engine's resolver hooks (`JavaScriptModuleResolver`) only read
//! prepared records; fetching and compiling happen in [`Self::Pump`], which
//! the worker loop runs as its module task source (and the top-level tree
//! fetch runs until the tree is ready, before the worker loop starts).

use crate::workers::worker_global_scope::{WorkerCredentials, WorkerGlobalScopeState, WorkerLoad};
use crate::workers::worker_script_loader::{DecodeScript, IsSupportedJavaScriptMIMEType};
use javascript::javascript_runtime::{
    JavaScriptException, JavaScriptExceptionKind, JavaScriptModuleResolver, JavaScriptModuleSource,
    JavaScriptRealm, JavaScriptRuntime,
};
use loader::fetch::xhr_transport::{
    XMLHttpRequestData, XMLHttpRequestOperation, XMLHttpResponseData,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::rc::Rc;
use url::Url;

/// Why a module (or a module tree) failed.
#[derive(Clone, Debug)]
pub enum ModuleLoadError {
    /// A fetch failure (network error, rejected response): the module
    /// script is null (DidFailToFetchModuleScript for the top-level tree).
    Fetch { url: String, message: String },
    /// A parse error or an unresolvable import specifier: the module
    /// script's error to rethrow (ModuleScript::CreateParseError).
    Parse(JavaScriptException),
}

impl ModuleLoadError {
    fn Message(&self) -> String {
        match self {
            Self::Fetch { url, message } => {
                format!("Failed to fetch dynamically imported module: {url} ({message})")
            }
            Self::Parse(exception) => exception.message.clone(),
        }
    }
}

/// A compiled module of the map with its resolved requests.
struct PreparedModule {
    source: JavaScriptModuleSource,
    dependencies: Vec<String>,
    resolved_imports: HashMap<String, String>,
}

/// One ModuleMap entry.
enum ModuleState {
    /// Taken by the current pump step.
    Busy,
    Fetching(Box<dyn XMLHttpRequestOperation>),
    Uncompiled {
        url: String,
        source: String,
    },
    Prepared(PreparedModule),
    Failed(ModuleLoadError),
}

/// The worker's ModuleMap and its tree fetches.
pub struct WorkerModuleMap {
    state: Rc<WorkerGlobalScopeState>,
    /// Entries by request URL.
    entries: RefCell<HashMap<String, ModuleState>>,
    /// Entries whose fetch or compilation has not finished.
    work: RefCell<VecDeque<String>>,
    /// A response URL that differs from its request URL (a redirect) ->
    /// the request URL its entry is keyed by.
    aliases: RefCell<HashMap<String, String>>,
    /// An import() was requested since the module task source last ran:
    /// its next turn runs a microtask checkpoint, which resumes an import
    /// whose tree is already in the map.
    dynamic_request: Cell<bool>,
}

/// The ParsedSpecifier of a worker (no import map): a URL, or a relative
/// reference starting with "/", "./" or "../" resolved against `base`.
fn ResolveModuleSpecifier(specifier: &str, base: &str) -> Option<String> {
    if specifier.starts_with('/') || specifier.starts_with("./") || specifier.starts_with("../") {
        let base = Url::parse(base).ok()?;
        return base.join(specifier).ok().map(|url| url.as_str().to_owned());
    }
    Url::parse(specifier)
        .ok()
        .map(|url| url.as_str().to_owned())
}

fn UnresolvableSpecifier(specifier: &str, referrer: &str) -> JavaScriptException {
    JavaScriptException {
        kind: JavaScriptExceptionKind::kTypeError,
        message: format!(
            "Failed to resolve module specifier \"{specifier}\". Relative references must start with either \"/\", \"./\", or \"../\"."
        ),
        source_name: referrer.to_owned(),
        ..Default::default()
    }
}

/// network::cors::CheckAccess (services/network/public/cpp/cors/cors.cc)
/// of a cross-origin response to a request from `origin` with credentials
/// mode `include` or not.
fn CheckAccess(
    headers: &[(String, String)],
    origin: &str,
    include_credentials: bool,
) -> Result<(), String> {
    let header = |name: &str| {
        headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.trim())
    };
    let Some(allow_origin) = header("access-control-allow-origin") else {
        return Err(
            "No 'Access-Control-Allow-Origin' header is present on the requested resource."
                .to_owned(),
        );
    };
    if allow_origin == "*" {
        if !include_credentials {
            return Ok(());
        }
        return Err("The value of the 'Access-Control-Allow-Origin' header in the response must not be the wildcard '*' when the request's credentials mode is 'include'.".to_owned());
    }
    if allow_origin != origin {
        return Err(format!(
            "The 'Access-Control-Allow-Origin' header has a value '{allow_origin}' that is not equal to the supplied origin."
        ));
    }
    if include_credentials && header("access-control-allow-credentials") != Some("true") {
        return Err("The value of the 'Access-Control-Allow-Credentials' header in the response is not 'true', which must be 'true' when the request's credentials mode is 'include'.".to_owned());
    }
    Ok(())
}

impl WorkerModuleMap {
    pub fn new(state: Rc<WorkerGlobalScopeState>) -> Rc<Self> {
        Rc::new(Self {
            state,
            entries: RefCell::new(HashMap::new()),
            work: RefCell::new(VecDeque::new()),
            aliases: RefCell::new(HashMap::new()),
            dynamic_request: Cell::new(false),
        })
    }

    fn URLKey(&self, url: &str) -> String {
        self.aliases
            .borrow()
            .get(url)
            .cloned()
            .unwrap_or_else(|| url.to_owned())
    }

    /// The worker's origin serialization (the global scope's
    /// SecurityOrigin, from its URL).
    fn Origin(&self) -> url::Origin {
        self.state.Url().origin()
    }

    /// ModuleTreeLinker::FetchRoot / FetchDescendants' fetch of one module:
    /// a module the map already has is reused (ModuleMap::FetchSingleModule
    /// returns the existing entry).
    pub fn StartFetch(&self, url: &str) {
        let key = self.URLKey(url);
        if self.entries.borrow().contains_key(&key) {
            return;
        }
        let state = self.Fetch(&key);
        self.entries.borrow_mut().insert(key.clone(), state);
        self.work.borrow_mut().push_back(key);
    }

    /// The top-level module the parent resolved from a blob: URL
    /// (DedicatedWorker::Start's blob URL token): its source, compiled by
    /// the next pump.
    pub fn InsertSource(&self, url: &str, bytes: &[u8], content_type: &str) {
        let key = self.URLKey(url);
        let essence = content_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let state = if IsSupportedJavaScriptMIMEType(&essence) {
            ModuleState::Uncompiled {
                url: key.clone(),
                source: DecodeScript(bytes),
            }
        } else {
            ModuleState::Failed(ModuleLoadError::Fetch {
                url: key.clone(),
                message: format!("Unsupported MIME type '{content_type}'"),
            })
        };
        self.entries.borrow_mut().insert(key.clone(), state);
        self.work.borrow_mut().push_back(key);
    }

    /// WorkerModuleScriptFetcher::Fetch: a GET of `url` in mode "cors"
    /// through the worker's fetch context. A cross-origin request carries
    /// its Origin header.
    fn Fetch(&self, url: &str) -> ModuleState {
        let Ok(parsed) = Url::parse(url) else {
            return ModuleState::Failed(ModuleLoadError::Fetch {
                url: url.to_owned(),
                message: "invalid URL".to_owned(),
            });
        };
        let origin = self.Origin();
        let mut headers = Vec::new();
        if matches!(parsed.scheme(), "http" | "https") && parsed.origin() != origin {
            headers.push(("Origin".to_owned(), origin.ascii_serialization()));
        }
        let request = XMLHttpRequestData {
            method: "GET".to_owned(),
            url: url.to_owned(),
            referrer: self.state.Referrer().to_owned(),
            body: Vec::new(),
            headers,
        };
        match self.state.StartLoad(request) {
            WorkerLoad::Complete(Ok(response)) => self.DidReceiveResponse(url, response),
            WorkerLoad::Complete(Err(())) => ModuleState::Failed(ModuleLoadError::Fetch {
                url: url.to_owned(),
                message: "network error".to_owned(),
            }),
            WorkerLoad::Pending(operation) => ModuleState::Fetching(operation),
        }
    }

    /// ModuleScriptFetcher::WasModuleLoadSuccessful (module_script_fetcher.
    /// cc) after the CORS check of the response (mode "cors"): an ok status
    /// for HTTP, a JavaScript MIME type; the source is UTF-8.
    fn DidReceiveResponse(&self, requested: &str, response: XMLHttpResponseData) -> ModuleState {
        let failed = |message: String| {
            ModuleState::Failed(ModuleLoadError::Fetch {
                url: requested.to_owned(),
                message,
            })
        };
        let final_url = if response.final_url.is_empty() {
            requested.to_owned()
        } else {
            response.final_url.clone()
        };
        let parsed = Url::parse(&final_url).ok();
        let http = parsed
            .as_ref()
            .is_some_and(|url| matches!(url.scheme(), "http" | "https"));
        if http && response.status != 0 && !(200..300).contains(&response.status) {
            return failed(format!("HTTP status {}", response.status));
        }
        let origin = self.Origin();
        if http && parsed.as_ref().is_some_and(|url| url.origin() != origin) {
            let include = self.state.Credentials() == WorkerCredentials::Include;
            if let Err(message) =
                CheckAccess(&response.headers, &origin.ascii_serialization(), include)
            {
                return failed(format!("blocked by CORS policy: {message}"));
            }
        }
        let essence = response
            .mime_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if !IsSupportedJavaScriptMIMEType(&essence) {
            return failed(format!(
                "Expected a JavaScript module script but the server responded with a MIME type of \"{}\".",
                response.mime_type
            ));
        }
        if final_url != requested {
            self.aliases
                .borrow_mut()
                .entry(final_url.clone())
                .or_insert_with(|| requested.to_owned());
        }
        ModuleState::Uncompiled {
            url: final_url,
            source: DecodeScript(&response.body),
        }
    }

    /// ModuleScript::Create (compile without evaluating), then
    /// ModuleTreeLinker::FetchDescendants: each request resolves against
    /// the module's response URL and its module is fetched.
    fn Compile(
        &self,
        url: String,
        source: String,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
    ) -> ModuleState {
        let compilation = match runtime.CompileModule(realm, &source, &url) {
            Ok(compilation) => compilation,
            Err(error) => return ModuleState::Failed(ModuleLoadError::Parse(error)),
        };
        let mut dependencies = Vec::new();
        let mut resolved_imports = HashMap::new();
        for request in compilation.requests {
            let Some(dependency) = ResolveModuleSpecifier(&request, &url) else {
                return ModuleState::Failed(ModuleLoadError::Parse(UnresolvableSpecifier(
                    &request, &url,
                )));
            };
            resolved_imports.insert(request, dependency.clone());
            if !dependencies.contains(&dependency) {
                self.StartFetch(&dependency);
                dependencies.push(dependency);
            }
        }
        ModuleState::Prepared(PreparedModule {
            source: JavaScriptModuleSource {
                url,
                source,
                module: Some(compilation.module),
            },
            dependencies,
            resolved_imports,
        })
    }

    /// The module task source's turn: every entry in progress polls its
    /// fetch once; a finished fetch is checked and compiled, which starts
    /// its descendants' fetches. Returns how many entries progressed.
    pub fn Pump(&self, runtime: &mut dyn JavaScriptRuntime, realm: &JavaScriptRealm) -> usize {
        let count = self.work.borrow().len();
        let mut progressed = 0;
        for _ in 0..count {
            let Some(key) = self.work.borrow_mut().pop_front() else {
                break;
            };
            let Some(state) = self
                .entries
                .borrow_mut()
                .insert(key.clone(), ModuleState::Busy)
            else {
                continue;
            };
            let next = match state {
                ModuleState::Fetching(mut operation) => match operation.Poll() {
                    Ok(None) => {
                        self.work.borrow_mut().push_back(key.clone());
                        ModuleState::Fetching(operation)
                    }
                    Ok(Some(response)) => {
                        progressed += 1;
                        match self.DidReceiveResponse(&key, response) {
                            ModuleState::Uncompiled { url, source } => {
                                self.Compile(url, source, runtime, realm)
                            }
                            other => other,
                        }
                    }
                    Err(error) => {
                        progressed += 1;
                        ModuleState::Failed(ModuleLoadError::Fetch {
                            url: key.clone(),
                            message: error.to_string(),
                        })
                    }
                },
                ModuleState::Uncompiled { url, source } => {
                    progressed += 1;
                    self.Compile(url, source, runtime, realm)
                }
                other => other,
            };
            self.entries.borrow_mut().insert(key, next);
        }
        progressed
    }

    /// Whether an import() was requested since the last call.
    pub fn TakeDynamicRequest(&self) -> bool {
        self.dynamic_request.replace(false)
    }

    /// Whether a fetch or compilation is in progress.
    pub fn HasPendingWork(&self) -> bool {
        !self.work.borrow().is_empty()
    }

    /// Whether the in-progress work is all network fetches (the loop then
    /// polls the transport) rather than ready sources.
    pub fn HasReadySource(&self) -> bool {
        let entries = self.entries.borrow();
        self.work
            .borrow()
            .iter()
            .any(|key| matches!(entries.get(key), Some(ModuleState::Uncompiled { .. })))
    }

    /// ModuleTreeLinker's completion of the tree at `url`: None while a
    /// module of the tree is in progress; the first failure of the tree;
    /// Ok once every module of the tree is prepared.
    fn GraphResult(&self, url: &str) -> Option<Result<(), ModuleLoadError>> {
        let entries = self.entries.borrow();
        let mut stack = vec![self.URLKey(url)];
        let mut visited = HashSet::new();
        let mut pending = false;
        while let Some(key) = stack.pop() {
            if !visited.insert(key.clone()) {
                continue;
            }
            match entries.get(&key) {
                Some(ModuleState::Prepared(module)) => {
                    stack.extend(module.dependencies.iter().map(|url| self.URLKey(url)));
                }
                Some(ModuleState::Failed(error)) => return Some(Err(error.clone())),
                _ => pending = true,
            }
        }
        if pending {
            None
        } else {
            Some(Ok(()))
        }
    }

    /// The root of a finished tree: its prepared record, or the tree's
    /// failure. None while it loads.
    pub fn TreeResult(&self, url: &str) -> Option<Result<JavaScriptModuleSource, ModuleLoadError>> {
        match self.GraphResult(url)? {
            Err(error) => Some(Err(error)),
            Ok(()) => {
                let entries = self.entries.borrow();
                match entries.get(&self.URLKey(url)) {
                    Some(ModuleState::Prepared(module)) => Some(Ok(module.source.clone())),
                    _ => Some(Err(ModuleLoadError::Fetch {
                        url: url.to_owned(),
                        message: "module is not prepared".to_owned(),
                    })),
                }
            }
        }
    }

    fn ResolvePreparedURL(&self, url: &str) -> io::Result<Option<JavaScriptModuleSource>> {
        let entries = self.entries.borrow();
        match entries.get(&self.URLKey(url)) {
            Some(ModuleState::Prepared(module)) => Ok(Some(module.source.clone())),
            Some(ModuleState::Failed(error)) => Err(io::Error::other(error.Message())),
            _ => Err(io::Error::other(format!("Module is not prepared: {url}"))),
        }
    }

    /// The global scope's teardown: the compiled records are released
    /// before the realm.
    pub fn Dispose(&self) {
        self.work.borrow_mut().clear();
        let entries = std::mem::take(&mut *self.entries.borrow_mut());
        drop(entries);
    }
}

impl JavaScriptModuleResolver for WorkerModuleMap {
    /// ModuleRecordResolverImpl::Resolve: the record a prepared module's
    /// request names (resolved when the importer was compiled).
    fn ResolveModule(
        &self,
        specifier: &str,
        referrer: &str,
    ) -> io::Result<Option<JavaScriptModuleSource>> {
        let captured = {
            let entries = self.entries.borrow();
            match entries.get(&self.URLKey(referrer)) {
                Some(ModuleState::Prepared(module)) => {
                    module.resolved_imports.get(specifier).cloned()
                }
                _ => None,
            }
        };
        let url = match captured {
            Some(url) => url,
            None => match ResolveModuleSpecifier(specifier, referrer) {
                Some(url) => url,
                None => return Ok(None),
            },
        };
        self.ResolvePreparedURL(&url)
    }

    /// DynamicModuleResolver::ResolveDynamically (dynamic_module_resolver.
    /// cc): the specifier resolves against the referrer (the importing
    /// script's base URL, else the global scope's URL), then
    /// Modulator::FetchTree.
    fn RequestDynamicModule(&self, specifier: &str, referrer: &str) -> io::Result<Option<String>> {
        let base = if Url::parse(referrer).is_ok() {
            referrer.to_owned()
        } else {
            self.state.Url().as_str().to_owned()
        };
        let Some(url) = ResolveModuleSpecifier(specifier, &base) else {
            return Err(io::Error::other(
                UnresolvableSpecifier(specifier, &base).message,
            ));
        };
        self.StartFetch(&url);
        self.dynamic_request.set(true);
        Ok(Some(url))
    }

    fn PollDynamicModule(&self, url: &str) -> io::Result<Option<JavaScriptModuleSource>> {
        match self.GraphResult(url) {
            None => Ok(None),
            Some(Err(error)) => Err(io::Error::other(error.Message())),
            Some(Ok(())) => self.ResolvePreparedURL(url),
        }
    }
}
