#![allow(non_snake_case)]

pub mod dom_bindings;
pub mod web_api_engine;
pub use webapi_bindings::ExecutionContextPreferences;
pub mod realm_global;
mod media_host;
mod window_task_turn;

// The bootstrap WebIDL sources live in the bindings runtime package
// (`webapi_bindings::bootstrap`); their public paths stay here for Page, the
// loader and tests.
/// The realm's Window bootstrap: the bindings runtime's (SubtleCrypto) and
/// the Web Audio area's interfaces (`webapi_webaudio::BOOTSTRAP_SOURCE`, an
/// installer over the realm global's `__webaudio` native, which it captures
/// and removes).
pub fn WindowBootstrapSource() -> String {
    let mut source = webapi_bindings::bootstrap::WindowBootstrapSource();
    source.push_str(&format!(
        "(() => {{\n'use strict';\nconst native = globalThis.{native};\ntry {{ delete globalThis.{native}; }} catch (_) {{}}\n({installer})(globalThis, native);\n}})();\n",
        native = webapi_webaudio::WEB_AUDIO_NATIVE,
        installer = webapi_webaudio::BOOTSTRAP_SOURCE,
    ));
    // HTMLMediaElement's playback members, MediaError and TimeRanges
    // (`webapi_html::html_media_element::BOOTSTRAP_SOURCE`, an installer over
    // the realm global's `__media` native), after the DOM bootstrap
    // installed HTMLMediaElement.
    source.push_str(&format!(
        "(() => {{\n'use strict';\nconst native = globalThis.{native};\ntry {{ delete globalThis.{native}; }} catch (_) {{}}\n({installer})(globalThis, native);\n}})();\n",
        native = webapi_html::html_media_element::MEDIA_NATIVE,
        installer = webapi_html::html_media_element::BOOTSTRAP_SOURCE,
    ));
    source
}
// The Web Audio engine's embedder boundary (`DOMBindingsHost::audio_output`,
// `webaudio::platform::AudioDeviceFactory`).
pub use webaudio;
// The media engine, for the embedder's video decoder service
// (`media::VideoDecoderService`) and the video frame value.
pub use media;
// The Page's door for a video element's frames and layout changes.
pub use webapi_html::doors::{PresentVideoFrame, VideoFramePresentation};
// The animation area's Page door (`DOMBindingsHost::animation`).
pub use webapi_animation::doors::AnimationHost;
// The Page's worker thread service (core/workers' backing threads, the
// worker's runtime and transport), injected per Window.
pub use webapi_fetch::doors::{WorkerCanvasServices, WorkerThreadHost};
// The Page's document thread wake the Windows' network completions post
// with (shared by every Window of the Page).
pub use webapi_fetch::xml_http_request::DocumentThreadWake;
// The IndexedDB backend boundary the Page supplies
// (`DOMBindingsHost::indexed_db`).
pub use indexed_db;
// The Web Storage areas the Page supplies (`DOMBindingsHost::local_storage`,
// `DOMBindingsHost::session_storage`).
pub use dom_storage;

/// The realm's DOM bootstrap: the hand-written WebIDL script with the
/// generated interface installation of the areas on generated bindings
/// (`webapi_bindings::bootstrap::ComposeDOMBootstrap`).
pub fn DOMBootstrapSource() -> &'static str {
    static SOURCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SOURCE.get_or_init(|| {
        webapi_bindings::bootstrap::ComposeDOMBootstrap(&[
            ("events", webapi_events::bindings::BOOTSTRAP_SOURCE),
            ("dom",webapi_dom::bindings::BOOTSTRAP_SOURCE),
            ("css", webapi_css::bindings::BOOTSTRAP_SOURCE),
            ("html", webapi_html::bindings::BOOTSTRAP_SOURCE),
            ("window", webapi_window::bindings::BOOTSTRAP_SOURCE),
            ("webgpu", webapi_webgpu::bindings::BOOTSTRAP_SOURCE),
            ("fetch", webapi_fetch::bindings::BOOTSTRAP_SOURCE),
            ("canvas", webapi_canvas::bindings::BOOTSTRAP_SOURCE),
            ("webgl", webapi_webgl::bindings::BOOTSTRAP_SOURCE),
            ("animation", webapi_animation::bindings::BOOTSTRAP_SOURCE),
            ("indexeddb", webapi_indexeddb::bindings::BOOTSTRAP_SOURCE),
        ])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use javascript::javascript_runtime::{
        HostCall, HostMethodRef, HostOperation, HostResult, HostValue, JavaScriptHostBindings,
        JavaScriptRuntime,
    };
    use javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    struct BootstrapHost {
        installed: Rc<Cell<usize>>,
        wrapped: Rc<Cell<usize>>,
    }

    impl JavaScriptHostBindings for BootstrapHost {
        fn PrepareInvocation(
            &mut self,
            call: &HostCall<'_>,
        ) -> Option<javascript::javascript_runtime::HostContinuation> {
            if call.operation == HostOperation::kCall && call.member == "__domCreateGetter" {
                return Some(dom_bindings::DOMJavaScriptBindings::PrepareGetter(
                    call.arguments,
                ));
            }
            None
        }

        fn GlobalNames(&self) -> Vec<String> {
            vec![
                "__domHasInterface".into(),
                "__domCreateGetter".into(),
                "__fetchStart".into(),
                "__htmlConstruct".into(),
                "performance".into(),
                "location".into(),
            ]
        }

        // The runtime's `__idlMember`: the realm's registration entries.
        fn BindingMember(
            &self,
            interface: &str,
            member: u32,
            kind: javascript::javascript_runtime::HostBindingKind,
        ) -> Option<javascript::javascript_runtime::HostBindingMember> {
            webapi_bindings::binding_member::BindingMemberOf(
                dom_bindings::RealmInterface(interface)?,
                member,
                kind,
            )
        }

        // The runtime's `__idlInstall` / `__idlRegister`.
        fn InstallInterfacePrototype(
            &mut self,
            _name: &str,
            _prototype: javascript::javascript_runtime::JavaScriptValue,
        ) {
            self.installed.set(self.installed.get() + 1);
        }
        fn RegisterBindingFunction(
            &mut self,
            _name: &str,
            _function: javascript::javascript_runtime::JavaScriptFunction,
        ) {
            self.wrapped.set(self.wrapped.get() + 1);
        }

        fn Invoke(&mut self, call: &HostCall<'_>) -> HostResult {
            if call.receiver == 101
                && call.operation == HostOperation::kGet
                && call.member == "href"
            {
                return HostResult {
                    value: HostValue::String("about:blank".into()),
                    ..Default::default()
                };
            }
            if call.receiver != 0 {
                return HostResult {
                    handled: false,
                    ..Default::default()
                };
            }
            if call.operation == HostOperation::kGet {
                if call.member == "performance" || call.member == "location" {
                    return HostResult {
                        value: HostValue::Object(javascript::javascript_runtime::HostObjectRef {
                            id: if call.member == "performance" {
                                100
                            } else {
                                101
                            },
                        }),
                        ..Default::default()
                    };
                }
                return HostResult {
                    value: HostValue::Method(HostMethodRef {
                        receiver: 0,
                        name: call.member.into(),
                    }),
                    ..Default::default()
                };
            }
            if call.operation == HostOperation::kCall {
                assert!(
                    call.binding.is_none(),
                    "bootstrap must not call a generated member"
                );
                return HostResult {
                    handled: false,
                    ..Default::default()
                };
            }
            HostResult {
                handled: false,
                ..Default::default()
            }
        }
    }

    #[test]
    fn source_equivalent_dom_bootstrap_installs_prototypes_and_wrappers() {
        let installed = Rc::new(Cell::new(0));
        let wrapped = Rc::new(Cell::new(0));
        let host = Rc::new(RefCell::new(BootstrapHost {
            installed: installed.clone(),
            wrapped: wrapped.clone(),
        }));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(host);
        let result = runtime.Evaluate(&realm, DOMBootstrapSource(), "browser:dom-webidl");
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert!(installed.get() >= 25);
        assert!(wrapped.get() >= 5);
        let constructors = runtime.Evaluate(
            &realm,
            "typeof Document === 'function' && typeof HTMLInputElement === 'function' && typeof NodeList === 'function'",
            "bootstrap-check.js",
        );
        assert!(constructors.Succeeded());
        assert_eq!(
            constructors
                .value
                .Implementation::<javascript::quickjs_javascript_runtime::JsValue>()
                .unwrap()
                .as_boolean(),
            Some(true)
        );
        let window = runtime.Evaluate(&realm, &WindowBootstrapSource(), "browser:window-webidl");
        assert!(window.Succeeded(), "{:?}", window.exception);
    }
}

// The UA constraint-validation pattern engine and validity bindings live in
// the HTML area (Blink core/html/forms; `webapi_html::form_validation`).
pub use webapi_html::form_validation;
