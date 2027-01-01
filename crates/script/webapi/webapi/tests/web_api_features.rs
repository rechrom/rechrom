//! Exercise real QuickJS realms with different configurations in one process.
use javascript::{
    javascript_runtime::{JavaScriptRealm, JavaScriptRuntime},
    quickjs_javascript_runtime::QuickJsJavaScriptRuntime,
};
use std::{cell::RefCell, rc::Rc};
use webapi::{
    dom_bindings::DOMBindingsHost,
    modules::*,
    web_api_engine::{WebApiEffect, WebApiEngine},
};

struct Offline;
impl loader::fetch::xhr_transport::XMLHttpRequestTransport for Offline {
    fn Start(
        &mut self,
        _: &loader::fetch::xhr_transport::XMLHttpRequestData,
    ) -> std::io::Result<Box<dyn loader::fetch::xhr_transport::XMLHttpRequestOperation>> {
        Err(std::io::Error::other("offline fixture"))
    }
}

fn document() -> Rc<RefCell<dom::DOM>> {
    Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
        "<!doctype html><canvas></canvas>",
    )))
}

fn window(
    runtime: &mut QuickJsJavaScriptRuntime,
    web_api: WebApiFeatures,
) -> (WebApiEngine, JavaScriptRealm) {
    let dom = document();
    let engine = WebApiEngine::new(
        dom.clone(),
        DOMBindingsHost {
            web_api,
            ..Default::default()
        },
        Box::new(Offline),
        "webapi-test".into(),
        Rc::new(move |effect| {
            if let WebApiEffect::DocumentMutation(mutation) = effect {
                dom::dom_mutation::ApplyDOMMutations(
                    dom.borrow_mut().GetDocumentMut(),
                    &[mutation],
                );
            }
        }),
    );
    let realm = runtime.CreateRealm(engine.WindowBindings().clone());
    let errors = engine.InstallWindowRealm(runtime, &realm).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    (engine, realm)
}

fn check(runtime: &mut QuickJsJavaScriptRuntime, realm: &JavaScriptRealm, code: &str) {
    let result = runtime.Evaluate(
        realm,
        &format!("(() => {{function check(v,m){{if(!v)throw Error(m)}};{code}}})()"),
        "features.js",
    );
    assert!(result.Succeeded(), "{:?}", result.exception);
}

const CORE: &str = r#"
    const canvas = document.querySelector('canvas');
    check(canvas.getContext('webgl') === null && canvas.getContext('bitmaprenderer') === null, 'disabled context');
    check(canvas.width === 300 && canvas.height === 150 && !('transferControlToOffscreen' in canvas), 'canvas element');
    for (const name of ['ImageData', 'OffscreenCanvas', 'ImageBitmap', 'ImageBitmapRenderingContext', 'createImageBitmap']) {
        check(!(name in window), name + ' unexpectedly installed');
    }
    check(document.createElement('div') instanceof HTMLElement,'DOM');
    check(typeof MessageChannel === 'function', 'core events');
    check(!('Worker' in window), 'worker');
    const ch = new MessageChannel();
    check(structuredClone(ch.port1, {transfer:[ch.port1]}) instanceof MessagePort, 'port transfer');
    check(typeof BroadcastChannel === 'function' && typeof fetch === 'function', 'shared APIs');
    check(!('indexedDB' in window) && !('IDBFactory' in window), 'database');
    check(!('gpu' in navigator) && !('GPU' in window), 'gpu');
    check(!('WebGLRenderingContext' in window), 'webgl');
    check(!('AudioContext' in window) && !('__webaudio' in window), 'audio');
"#;

#[test]
fn features_are_scoped_to_the_embedding_and_survive_initial_document_replacement() {
    let mut runtime = QuickJsJavaScriptRuntime::new();
    let core = WebApiFeatures::new();
    let (_empty, a) = window(&mut runtime, core.clone());
    check(&mut runtime, &a, CORE);
    // Extend a configuration whose bootstrap has already been cached.
    let db = core.clone().with(IndexedDB::new(None));
    let db = if ImageData::AVAILABLE { db.with(ImageData) } else { db };
    let db = if ImageBitmap::AVAILABLE { db.with(ImageBitmap) } else { db };
    let db = if Canvas2D::AVAILABLE { db.with(Canvas2D) } else { db };
    let (first, b) = window(&mut runtime, db.clone());
    check(
        &mut runtime,
        &b,
        r#"
        check(indexedDB instanceof IDBFactory,'factory');
        check(indexedDB.cmp('a','b') === -1,'cmp');
        check(!('gpu' in navigator) && !('AudioContext' in window),'unregistered');
        window.savedDB = indexedDB;
    "#,
    );
    let db = if CanvasEncoding::AVAILABLE { db.with(CanvasEncoding) } else { db };
    let full = db.with(WebGPU).with(WebGL).with(WebAudio).with(Worker);
    let (_other, c) = window(&mut runtime, full.clone());
    check(
        &mut runtime,
        &c,
        r#"
        check(indexedDB instanceof IDBFactory && indexedDB === window.indexedDB,'database');
        check(navigator.gpu instanceof GPU && navigator.gpu === navigator.gpu,'gpu');
        check(typeof navigator.gpu.getPreferredCanvasFormat() === 'string','gpu method');
        check(typeof Worker === 'function' && Worker.prototype instanceof EventTarget,'worker IDL');
        check(typeof WebGLRenderingContext === 'function','webgl IDL');
        check(typeof AudioContext === 'function' && !('__webaudio' in window),'audio installer');
        const audio = new OfflineAudioContext(1,128,44100);
        check(audio.sampleRate === 44100, 'audio native');
    "#,
    );
    if CanvasEncoding::AVAILABLE {
        check(&mut runtime, &c, r#"
            const off = new OffscreenCanvas(4, 3);
            check(off.width === 4 && typeof off.convertToBlob === 'function', 'encoder');
            check(typeof createImageBitmap === 'function', 'bitmap factory');
            const el = document.querySelector('canvas');
            el.width = 42;
            check(el.transferControlToOffscreen().width === 42, 'transfer uses reflected size');
        "#);
        check(&mut runtime, &b, "check(!('OffscreenCanvas' in window), 'profile isolation')");
    }
    if ImageData::AVAILABLE {
        check(&mut runtime, &b, "check(structuredClone(new ImageData(2, 1)).width === 2, 'clone pixels')");
    }
    if ImageBitmap::AVAILABLE {
        check(&mut runtime, &b, "check(typeof createImageBitmap === 'function', 'bitmap factory')");
    }
    if Canvas2D::AVAILABLE {
        check(&mut runtime, &b, "window.savedPath = Path2D");
    }
    let replacement = WebApiEngine::ForWindowReuse(
        document(),
        DOMBindingsHost {
            web_api: full,
            ..Default::default()
        },
        &first,
        Rc::new(|_| {}),
    );
    replacement
        .PrepareHostObjectNamespaceForReuse(&mut runtime, &b)
        .unwrap();
    replacement.PublishDocumentForReuse(&mut runtime, &b);
    check(
        &mut runtime,
        &b,
        r#"
        if ('ImageData' in window) check(new ImageData(1, 1).width === 1, 'ImageData in replacement Document');
        if ('savedPath' in window) check(new Path2D() instanceof savedPath, 'Path2D in replacement Document');
        const canvas = document.querySelector('canvas');
        const ctx = canvas.getContext('bitmaprenderer');
        if ('ImageBitmap' in window) check(ctx instanceof ImageBitmapRenderingContext && ctx.canvas === canvas, 'canvas owner');
        else check(ctx === null, 'bitmaprenderer omitted');
        check(!('Worker' in window), 'replacement does not install new features');
        check(savedDB === indexedDB && indexedDB.cmp(2,1) === 1,'reused Window');
        check(!('gpu' in navigator) && !('AudioContext' in window),'feature isolation');
    "#,
    );
    check(&mut runtime, &a, CORE);
    let (_last, d) = window(&mut runtime, core);
    check(&mut runtime, &d, CORE);
}

#[test]
fn worker_constructor_uses_the_original_window_after_replacement() {
    let mut runtime = QuickJsJavaScriptRuntime::new();
    let (first, realm) = window(&mut runtime, WebApiFeatures::new().with(Worker));
    let replacement = WebApiEngine::ForWindowReuse(
        document(),
        DOMBindingsHost::default(),
        &first,
        Rc::new(|_| {}),
    );
    replacement
        .PrepareHostObjectNamespaceForReuse(&mut runtime, &realm)
        .unwrap();
    replacement.PublishDocumentForReuse(&mut runtime, &realm);
    check(
        &mut runtime,
        &realm,
        r#"
        check(!('indexedDB' in window), 'worker only');
        check(typeof Worker.prototype.postMessage === 'function', 'worker methods');
        let error;
        try { new Worker('data:text/javascript,'); } catch (e) { error = e.name; }
        check(error === 'NotSupportedError', 'no thread host: ' + error);
    "#,
    );
}

#[test]
fn svg_root_factories_create_independent_mutable_values() {
    if !SVGDOM::AVAILABLE {
        return;
    }
    let mut runtime = QuickJsJavaScriptRuntime::new();
    let (_engine, realm) = window(&mut runtime, WebApiFeatures::new().with(SVGDOM));
    check(
        &mut runtime,
        &realm,
        r#"
        const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
        svg.setAttribute('viewBox', '1 2 30 40');
        const r = svg.createSVGRect(), other = svg.createSVGRect();
        check(r instanceof SVGRect && r !== other, 'fresh SVGRect');
        check([r.x, r.y, r.width, r.height].every(n => n === 0), 'initial rect');
        r.x = -1.25; r.y = 8; r.width = -7; r.height = 2.5;
        check(r.x === -1.25 && r.y === 8 && r.width === -7 && r.height === 2.5, 'mutable rect');
        check(other.x === 0 && other.width === 0, 'separate rect storage');
        const p = svg.createSVGPoint();
        check(p instanceof SVGPoint && p.x === 0 && p.y === 0, 'initial point');
        p.x = 9;
        check(p.x === 9 && svg.createSVGPoint().x === 0, 'separate point storage');
        check(svg.getAttribute('viewBox') === '1 2 30 40', 'detached from viewBox');
        svg.viewBox.baseVal.x = 3;
        check(svg.getAttribute('viewBox') === '3 2 30 40' && r.x === -1.25, 'bound baseVal');
        let error;
        try { svg.viewBox.animVal.x = 4; } catch (e) { error = e.name; }
        check(error === 'NoModificationAllowedError', 'read-only animVal');
    "#,
    );
}
