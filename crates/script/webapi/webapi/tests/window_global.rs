//! The realm global host of one Window (`webapi::realm_global`) and its task
//! turn (`window_task_turn`) in a real realm: the composed bootstrap, URL /
//! Document members, globals, tasks, animation frames and
//! structuredClone. Moved from the facade's `window_bindings.rs` tests.

use foundation::begin_frame::BeginFrameSource;
use javascript::javascript_runtime::{JavaScriptRealm, JavaScriptRuntime};
use javascript::quickjs_javascript_runtime::{JsValue, QuickJsJavaScriptRuntime};
use std::cell::RefCell;
use std::io;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use webapi::{dom_bindings::DOMJavaScriptBindings, realm_global::WindowJavaScriptBindings};
use loader::fetch::xhr_transport::{
    XMLHttpRequestData, XMLHttpRequestOperation, XMLHttpRequestTransport, XMLHttpResponseData,
};

struct ImmediateOperation(Option<XMLHttpResponseData>);
impl XMLHttpRequestOperation for ImmediateOperation {
    fn Poll(&mut self) -> io::Result<Option<XMLHttpResponseData>> {
        Ok(self.0.take())
    }
}
struct MockTransport(Rc<RefCell<Vec<XMLHttpRequestData>>>);
impl XMLHttpRequestTransport for MockTransport {
    fn Start(
        &mut self,
        request: &XMLHttpRequestData,
    ) -> io::Result<Box<dyn XMLHttpRequestOperation>> {
        self.0.borrow_mut().push(request.clone());
        if request.url.ends_with("fail") {
            return Err(io::Error::other("network failure"));
        }
        Ok(Box::new(ImmediateOperation(Some(XMLHttpResponseData {
            status: 201,
            final_url: request.url.clone(),
            mime_type: "text/plain".into(),
            body: b"reply".to_vec(),
            ..Default::default()
        }))))
    }
}

fn assert_script(runtime: &mut QuickJsJavaScriptRuntime, realm: &JavaScriptRealm, script: &str) {
    let result = runtime.Evaluate(realm, script, "window-test.js");
    assert!(result.Succeeded(), "{:?}", result.exception);
    assert_eq!(
        result
            .value
            .Implementation::<JsValue>()
            .unwrap()
            .as_boolean(),
        Some(true)
    );
}

fn window_over(owner: Rc<RefCell<dom::DOM>>, user_agent: &str) -> Rc<RefCell<WindowJavaScriptBindings>> {
    let dom = Rc::new(RefCell::new(DOMJavaScriptBindings::new(owner, Box::new(|_| {}))));
    Rc::new(RefCell::new(WindowJavaScriptBindings::new(
        dom,
        Box::new(MockTransport(Rc::new(RefCell::new(Vec::new())))),
        user_agent.into(),
        None,
    )))
}

#[test]
fn nonblocking_task_turn_yields_to_host_after_checkpoint() {
    let window = window_over(Rc::new(RefCell::new(dom::DOM::new())), "test");
    let mut runtime = QuickJsJavaScriptRuntime::new();
    let realm = runtime.CreateRealm(window.clone());
    assert!(runtime
        .Evaluate(&realm, "var taskCount=0, microtaskCount=0", "test:setup")
        .Succeeded());
    fn enqueue(window: &Rc<RefCell<WindowJavaScriptBindings>>, remaining: usize) {
        let next = Rc::downgrade(window);
        window.borrow_mut().EnqueueTaskWithRuntime(
            Box::new(move |runtime, realm| {
                let result = runtime.Evaluate(
                    realm,
                    "taskCount++;Promise.resolve().then(()=>microtaskCount++)",
                    "test:self-posting",
                );
                assert!(result.Succeeded());
                if remaining > 1 {
                    enqueue(&next.upgrade().unwrap(), remaining - 1);
                }
            }),
            None,
        );
    }
    // A finite reproduction of scripts posting more ready tasks. The host
    // must regain control between tasks; their Promise jobs finish first.
    enqueue(&window, 32);
    for expected in 1..=32 {
        WindowJavaScriptBindings::RunTaskTurn(
            &window,
            &mut runtime,
            &realm,
            0.0,
            &mut |error| panic!("unexpected script error: {error:?}"),
        );
        assert_script(
            &mut runtime,
            &realm,
            &format!("taskCount==={expected} && microtaskCount==={expected}"),
        );
    }
}

#[test]
fn bound_window_does_not_own_the_runtime_realm() {
    let window = window_over(Rc::new(RefCell::new(dom::DOM::new())), "test");
    let mut runtime = QuickJsJavaScriptRuntime::new();
    let realm = runtime.CreateRealm(window.clone());
    window.borrow_mut().BindRuntime(&realm);
    let bound = |window: &Rc<RefCell<WindowJavaScriptBindings>>| {
        window.borrow().Global().bound_realm.as_ref().unwrap().IsValid()
    };
    assert!(bound(&window));
    assert_eq!(Rc::strong_count(&window), 2);
    drop(realm);
    assert!(bound(&window), "engine still owns its realm");
    drop(runtime);
    assert!(!bound(&window));
    assert_eq!(
        Rc::strong_count(&window),
        1,
        "runtime destruction must release its host and Page-owned state"
    );
}

#[test]
fn screen_inherits_event_target_in_the_window_namespace() {
    use webapi::web_api_engine::{WebApiEngine, WebApiMutation};
    let engine = WebApiEngine::new(
        Rc::new(RefCell::new(html_parser::html_parser::ParseHTML("<!doctype html>"))),
        Default::default(),
        Box::new(MockTransport(Rc::new(RefCell::new(Vec::new())))),
        "test".into(),
        Rc::new(|_| {}),
    );
    engine.ApplyMutation(WebApiMutation::SetViewport {
        width: 1024.0,
        height: 768.0,
        scale: 2.0,
    });
    let mut runtime = QuickJsJavaScriptRuntime::new();
    let realm = runtime.CreateRealm(engine.WindowBindings().clone());
    let errors = engine.InstallWindowRealm(&mut runtime, &realm).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_script(&mut runtime, &realm, r#"
        const display = screen;
        let changes = 0;
        function changed(event) {
            if (event.target === display && event.currentTarget === display && this === display) ++changes;
        }
        display.addEventListener('change', changed);
        screen.dispatchEvent(new Event('change'));
        display.removeEventListener('change', changed);
        screen.dispatchEvent(new Event('change'));
        if (display !== screen || changes !== 1) throw Error('Screen EventTarget');
        const target = new EventTarget();
        const event = new Event('change', {bubbles:true});
        const original = Object.getOwnPropertyDescriptor(Event.prototype, 'bubbles');
        try {
            Object.defineProperty(Event.prototype, 'bubbles', {get: () => 17});
            if (event.bubbles !== 17) throw Error('Event prototype shadowed');
        } finally {
            Object.defineProperty(Event.prototype, 'bubbles', original);
        }
        if (!event.bubbles || event.target !== null) throw Error('initial event state');
        target.dispatchEvent(event);
        if (event.target !== target || event.currentTarget !== null) throw Error('final target');
        display.dispatchEvent(event);
        if (event.target !== display || event.currentTarget !== null) throw Error('redispatch');
        screen.width === 1024 && screen.height === 768
    "#);
}

#[test]
fn composed_window_bootstrap_url_globals_and_tasks() {
    let owner = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
        "<!doctype html><div></div>",
    )));
    // The loader's canonical origin admission precedes Window bindings;
    // SetURL only changes URL state and cannot manufacture an origin.
    owner
        .borrow_mut()
        .GetDocumentMut()
        .InitializeSecurityContextForNavigation(
            dom::persistent_document::SecurityOrigin::CreateForNavigation(
                "https://www.example.test:443/a/b?old=1#fragment",
                None,
                Rc::new(dom::persistent_document::SecurityOriginSchemeRegistry::default()),
            ),
            false,
        );

    use webapi::web_api_engine::{WebApiEffect, WebApiEngine, WebApiMutation};
    let ticks = Rc::new(RefCell::new(Vec::new()));
    let tick_values = ticks.clone();
    let engine = WebApiEngine::new(
        owner,
        Default::default(),
        Box::new(MockTransport(Rc::new(RefCell::new(Vec::new())))),
        "Mozilla/5.0 TEST".into(),
        Rc::new(move |effect| {
            if let WebApiEffect::AnimationTick { monotonic_time_ms } = effect {
                tick_values.borrow_mut().push(monotonic_time_ms);
            }
        }),
    );
    engine.ApplyMutation(WebApiMutation::SetURL(
        "https://www.example.test:443/a/b?old=1#fragment".into(),
    ));
    engine.ApplyMutation(WebApiMutation::SetUserAgentMetadata(
        Rc::default(), Rc::from("Linux x86_64"),
    ));
    engine.ApplyMutation(WebApiMutation::SetViewport {
        width: 1024.0,
        height: 768.0,
        scale: 2.0,
    });
    engine.ApplyMutation(WebApiMutation::SetPrefersReducedMotion(true));
    let window = engine.WindowBindings().clone();
    let mut runtime = QuickJsJavaScriptRuntime::new();
    let realm = runtime.CreateRealm(window.clone());
    let errors = engine.InstallWindowRealm(&mut runtime, &realm).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    realm
        .WithImplementation::<javascript::quickjs_javascript_runtime::QuickJsRealm, _>(|realm| {
            let element = realm
                .context
                .eval("document.querySelector('div')")
                .unwrap_or_else(|error| panic!("{}", realm.context.format_exception(&error)));
            assert!(
                !realm.context.is_proxy(&element),
                "composed host must preserve ordinary Node wrapping"
            );
            let collection = realm.context.eval("document.childNodes").unwrap();
            assert!(
                realm.context.is_proxy(&collection),
                "indexed collection still needs interception"
            );
            let document = realm.context.eval("document").unwrap();
            assert!(
                !realm.context.is_proxy(&document),
                "Document instance bindings do not require interception"
            );
        })
        .unwrap();
    assert_script(
        &mut runtime,
        &realm,
        r#"
        if (document.location !== location) throw Error('document location identity');
        if (location.href !== document.URL || document.documentURI !== location.href)
            throw Error('document URL mismatch ' + [location.href, document.URL, document.documentURI]);
        const click = new MouseEvent('click');
        for (const [object, prototype, name] of [
            [document, Document.prototype, 'location'],
            [location, Location.prototype, 'href'],
            [location, Location.prototype, 'assign'],
            [click, Event.prototype, 'isTrusted']
        ]) {
            const descriptor = Object.getOwnPropertyDescriptor(object, name);
            if (!descriptor || descriptor.configurable || !descriptor.enumerable ||
                descriptor.writable || Object.hasOwn(prototype, name) ||
                Reflect.deleteProperty(object, name)) throw Error('unforgeable ' + name);
        }
        if (click.isTrusted || Reflect.defineProperty(click, 'isTrusted', {value: true}))
            throw Error('inherited instance attribute');
        if (location.origin !== 'https://www.example.test' || location.host !== 'www.example.test' || location.port !== '') throw Error('default port');
        if (navigator.userAgent !== 'Mozilla/5.0 TEST' || navigator.appVersion !== '5.0 TEST' || navigator.platform !== 'Linux x86_64' || navigator.language !== 'en-US' || navigator.vendor !== 'Google Inc.' || !navigator.onLine || navigator.maxTouchPoints !== 0) throw Error('navigator');
        if (navigator.cookieEnabled || document.cookie !== '' || navigator.plugins.length !== 0 || navigator.mimeTypes.item(0) !== null) throw Error('cookie-disabled source');
        if (innerWidth !== 1024 || outerHeight !== 768 || devicePixelRatio !== 2 || screen.width !== 1024 || screen.colorDepth !== 24) throw Error('viewport');
        if (!matchMedia('(1000px < width <= 1024px) and (resolution: 192dpi)').matches) throw Error('typed media range/resolution');
        if (!matchMedia('(min-width: 64em)').matches || matchMedia('(max-width: 63em)').matches) throw Error('typed media font lengths');
        if (!matchMedia('(prefers-color-scheme: light)').matches || matchMedia('not (unknown: x)').matches) throw Error('typed media preference/unknown');
        if (!matchMedia('(prefers-reduced-motion: reduce)').matches || matchMedia('(prefers-reduced-motion: no-preference)').matches) throw Error('typed reduced motion preference');
        if (!matchMedia('(scripting: enabled)').matches) throw Error('typed media scripting');

        document.cookie='ignored=1';
        document.domain='example.test';
        var rejected=false; try {document.domain='ample.test'} catch(e) {rejected=e instanceof TypeError}
        if (!rejected || document.domain !== 'example.test') throw Error('domain');
        if(!URL.canParse('https://example.test/a')||!URL.canParse('../next','https://example.test/a/')||URL.canParse('../next')||URL.canParse('/next','not a base'))throw Error('URL.canParse');
        if(URL.parse('../next')!==null||URL.parse('/next','not a base')!==null||URL.parse('../next','https://example.test/a/').href!=='https://example.test/next')throw Error('URL.parse');
        const form=new URLSearchParams('plain=a+b&plus=%2B&eq=a=b&bad=%FF%C0%AF&bom=%EF%BB%BF&emoji=%F0%9F%98%80&bare=%zz&nil=%00&dup=first&dup=last');
        if(form.get('plain')!=='a b'||form.get('plus')!=='+'||form.get('eq')!=='a=b'||form.get('bad')!=='���'||form.get('bom')!=='﻿'||form.get('emoji')!=='😀'||form.get('bare')!=='%zz'||form.get('nil')!=='\0'||form.getAll('dup').join(',')!=='first,last')throw Error('form decoding');
        if(new URLSearchParams('q=\ud800').get('q')!=='�'||new URLSearchParams('q=%ED%A0%80').get('q')!=='���')throw Error('form scalar conversion');
        const encoder=globalThis.TextEncoder,decoder=globalThis.TextDecoder;
        globalThis.TextEncoder=globalThis.TextDecoder=function(){throw Error('author codec called')};
        try{if(new URLSearchParams('q=plain+%E4%B8%AD').get('q')!=='plain 中')throw Error('native form decoder')}
        finally{globalThis.TextEncoder=encoder;globalThis.TextDecoder=decoder;}
        var log=[];
        var objectURL = URL.createObjectURL(new Blob(['hello',new Uint8Array([0,255])],{type:'application/octet-stream'}));
        if(!objectURL.startsWith('blob:https://www.example.test/'))throw Error('blob origin');
        var otherObjectURL = URL.createObjectURL(new Blob(['other']));
        if(objectURL===otherObjectURL)throw Error('blob URL identity');
        var bytesPassed = false;
        (async () => {
            const blob = new Blob([new Uint8Array([0, 255])]);
            const data = await blob.bytes();
            data[0] = 9;
            const response = new Response(blob);
            const request = new Request(location.href, {method: 'POST', body: blob});
            const empty = new Response();
            const a = await response.bytes(), b = await request.bytes();
            const again = await response.bytes().catch(e => e.name);
            bytesPassed = data instanceof Uint8Array && a instanceof Uint8Array && b instanceof Uint8Array &&
                a.length === 2 && a[0] === 0 && b[1] === 255 && response.bodyUsed && request.bodyUsed &&
                again === 'TypeError' && (await empty.bytes()).length === 0 && !empty.bodyUsed;
        })();
        var streamPassed = false;
        (async () => {
            const source = new ReadableStream({start(controller) {
                controller.enqueue(new Uint8Array([0, 255]));
                controller.enqueue(new Uint8Array([7]));
                controller.close();
            }});
            const response = new Response(source);
            if (response.body !== source || response.headers.get('content-type') !== null) return;
            const copy = response.clone();
            const a = await response.bytes();
            a[0] = 9;
            const b = await copy.bytes();
            const invalid = new ReadableStream({start(controller) {
                controller.enqueue('invalid');
                controller.close();
            }});
            const error = await new Response(invalid).bytes().catch(e => e.name);
            streamPassed = source.locked && response.bodyUsed && copy.bodyUsed &&
                a.join() === '9,255,7' && b.join() === '0,255,7' && error === 'TypeError';
        })();
        var blobPassed=false, revokePassed=false, blobMethodPassed=false;
        fetch(objectURL).then(response=>{if(response.status!==200||response.headers.get('content-length')!=='7'||response.headers.get('content-type')!=='application/octet-stream')throw Error('blob headers');return response.arrayBuffer()}).then(buffer=>{var bytes=new Uint8Array(buffer);blobPassed=bytes.length===7&&bytes[0]===104&&bytes[5]===0&&bytes[6]===255;});
        fetch(otherObjectURL,{method:'POST'}).catch(error=>{blobMethodPassed=error instanceof TypeError;});
        URL.revokeObjectURL(objectURL);
        fetch(objectURL).catch(error=>{revokePassed=error instanceof TypeError;});
        URL.revokeObjectURL(objectURL);
        rejected=false;try{URL.createObjectURL('invalid')}catch(error){rejected=error instanceof TypeError}
        if(!rejected)throw Error('blob validation');
        queueMicrotask(()=>log.push('queued'));
        Promise.resolve().then(()=>log.push('promise'));
        setTimeout((a,b)=>{if(a!==7||b!==8)throw Error('arguments');log.push('timer');queueMicrotask(()=>log.push('timer-job'));},0,7,8);
        var dropped=setTimeout(()=>{throw Error('cleared timer ran')},0);clearTimeout(dropped);
        var channelLog=[];
        var channel=new MessageChannel();
        channel.port1.onmessage=event=>channelLog.push(event.data.value);
        channel.port2.postMessage({value:9});
        var failingChannel=new MessageChannel();
        failingChannel.port1.onmessage=()=>{throw Error('reported message failure')};
        failingChannel.port2.postMessage(null);
        true
    "#,
    );
    let host_window = window.clone();
    let host_realm = realm.clone();
    // Host callbacks may enqueue another task without a Window borrow panic.
    window.borrow_mut().EnqueueTask(
        Box::new(move || {
            host_window.borrow_mut().EnqueueTask(
                Box::new(move || {
                    assert!(host_realm.IsValid());
                }),
                None,
            );
        }),
        None,
    );
    runtime.PerformMicrotaskCheckpoint();
    assert_script(
        &mut runtime,
        &realm,
        "blobPassed && revokePassed && blobMethodPassed && bytesPassed && streamPassed",
    );
    let mut errors = Vec::new();
    // Explicitly pump separate host turns to complete this finite fixture.
    for _ in 0..8 {
        WindowJavaScriptBindings::RunTaskTurn(&window, &mut runtime, &realm, 0.0, &mut |e| {
            errors.push(e.clone())
        });
    }
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].message.contains("reported message failure"));
    errors.clear();
    assert_script(&mut runtime, &realm, "JSON.stringify(channelLog) === '[9]'");
    assert_script(
        &mut runtime,
        &realm,
        "JSON.stringify(log) === JSON.stringify(['queued','promise','timer','timer-job'])",
    );
    assert_script(
        &mut runtime,
        &realm,
        r#"
        var intervalCount=0, animationCount=0;
        var interval=setInterval(()=>{intervalCount++;clearInterval(interval);throw new Error('reported timer failure')},0);
        requestAnimationFrame(t=>{if(!(t>=16))throw Error('animation timestamp');animationCount++});
        setTimeout('log.push("source-text")',0);
        true
    "#,
    );
    WindowJavaScriptBindings::RunTaskTurn(&window, &mut runtime, &realm, 30.0, &mut |e| {
        errors.push(e.clone())
    });
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].message.contains("reported timer failure"));
    assert_script(
        &mut runtime,
        &realm,
        "intervalCount === 1 && animationCount === 1 && log.at(-1) === 'source-text'",
    );
    assert_eq!(ticks.borrow().len(), 1);
}

#[test]
fn begin_frame_raf_snapshot_timestamp_cancellation_and_checkpoints() {
    struct Source(std::sync::atomic::AtomicUsize);
    impl BeginFrameSource for Source {
        fn request_begin_frame(&self) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
    let owner = Rc::new(RefCell::new(dom::DOM::new()));
    let dom = Rc::new(RefCell::new(DOMJavaScriptBindings::new(owner, Box::new(|_| {}))));
    let ticks = Rc::new(RefCell::new(Vec::new()));
    let observed = ticks.clone();
    let window = Rc::new(RefCell::new(WindowJavaScriptBindings::new(
        dom,
        Box::new(MockTransport(Rc::new(RefCell::new(Vec::new())))),
        "test".into(),
        Some(Box::new(move |timestamp| observed.borrow_mut().push(timestamp))),
    )));
    let source = Arc::new(Source(std::sync::atomic::AtomicUsize::new(0)));
    window.borrow_mut().SetBeginFrameSource(Some(source.clone()));
    let mut runtime = QuickJsJavaScriptRuntime::new();
    let realm = runtime.CreateRealm(window.clone());
    window.borrow_mut().BindRuntime(&realm);
    assert_script(
        &mut runtime,
        &realm,
        r#"(()=>{
        globalThis.frameLog=[];globalThis.frameTimes=[];globalThis.jobFinished=false;
        const timer=setTimeout(()=>frameLog.push('timer'),0);
        cancelAnimationFrame(timer); // RAF cancellation never cancels a timer.
        const first=requestAnimationFrame(t=>{
            frameLog.push('A');frameTimes.push(t);
            queueMicrotask(()=>{jobFinished=true;frameLog.push('microtask');cancelAnimationFrame(second)});
            requestAnimationFrame(t=>{frameLog.push('D');frameTimes.push(t)});
            throw Error('frame callback failure');
        });
        clearTimeout(first); // Timer cancellation never cancels a RAF.
        const second=requestAnimationFrame(()=>{throw Error('cancelled callback ran')});
        requestAnimationFrame(t=>{
            if(!jobFinished)throw Error('missing callback checkpoint');
            frameLog.push('C');frameTimes.push(t);
        });
        let rejected=false;try{requestAnimationFrame('frameLog.push("text")')}catch(e){rejected=e instanceof TypeError}
        return rejected;
    })()"#,
    );
    assert!(source.0.load(std::sync::atomic::Ordering::Relaxed) > 0);
    let mut errors = Vec::new();
    WindowJavaScriptBindings::RunTaskTurn(&window, &mut runtime, &realm, 0.0, &mut |error| {
        errors.push(error.clone())
    });
    assert_script(&mut runtime, &realm, "JSON.stringify(frameLog)==='[\"timer\"]'");
    assert!(ticks.borrow().is_empty());
    let first_time =
        window.borrow().PerformanceTiming().MonotonicOrigin() + Duration::from_millis(40);
    WindowJavaScriptBindings::RunAnimationFrameCallbacks(
        &window,
        &mut runtime,
        &realm,
        first_time,
        &mut |error| errors.push(error.clone()),
    );
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].message.contains("frame callback failure"));
    assert_script(
        &mut runtime,
        &realm,
        "JSON.stringify(frameLog)===JSON.stringify(['timer','A','microtask','C']) && frameTimes.every(t=>t===40)",
    );
    assert!(window.borrow().HasPendingAnimationFrames());
    // An already serviced frame must not execute registrations made in it.
    WindowJavaScriptBindings::RunAnimationFrameCallbacks(
        &window,
        &mut runtime,
        &realm,
        first_time,
        &mut |error| errors.push(error.clone()),
    );
    WindowJavaScriptBindings::RunTaskTurn(&window, &mut runtime, &realm, 0.0, &mut |error| {
        errors.push(error.clone())
    });
    assert_script(&mut runtime, &realm, "frameLog.length===4");
    WindowJavaScriptBindings::RunAnimationFrameCallbacks(
        &window,
        &mut runtime,
        &realm,
        first_time + Duration::from_millis(40),
        &mut |error| errors.push(error.clone()),
    );
    assert_script(
        &mut runtime,
        &realm,
        "JSON.stringify(frameLog)===JSON.stringify(['timer','A','microtask','C','D']) && frameTimes.at(-1)===80",
    );
    assert_eq!(&*ticks.borrow(), &[40.0, 80.0]);
    assert!(!window.borrow().HasPendingAnimationFrames());
    assert_eq!(errors.len(), 1);
}

#[test]
fn structured_clone_cache_preserves_public_freshness_globals_and_current_transfer_contract() {
    let window = window_over(Rc::new(RefCell::new(dom::DOM::new())), "test");
    let mut runtime = QuickJsJavaScriptRuntime::new();
    let realm = runtime.CreateRealm(window.clone());
    window.borrow_mut().BindRuntime(&realm);
    assert_script(
        &mut runtime,
        &realm,
        r#"(()=>{
      function check(condition, label){if(!condition)throw Error(label)}
      const names=Object.getOwnPropertyNames(globalThis).join('|');
      const a={v:{x:7}};a.self=a;const first=structuredClone(a),second=structuredClone(a);
      first.v.x=9;check(first!==second&&second.v.x===7&&a.v.x===7,'fresh graphs');
      check(first.self===first&&second.self===second,'cycles');
      check(Object.getPrototypeOf(first)===Object.prototype,'prototype');
      let reads=0;const buffer=new ArrayBuffer(4);new Uint8Array(buffer)[2]=42;
      let readError=null;try{structuredClone(buffer,{get transfer(){reads++;throw Error('read transfer')}})}catch(e){readError=e}
      check(reads===1&&readError&&readError.message==='read transfer'&&buffer.byteLength===4,'transfer getter');
      const copy=structuredClone(buffer);
      check(copy.byteLength===4&&new Uint8Array(copy)[2]===42&&buffer.byteLength===4,'clone keeps source');
      let duplicate=false;try{structuredClone(buffer,{transfer:[buffer,buffer]})}catch(e){duplicate=true}
      check(duplicate&&buffer.byteLength===4,'duplicate transfer');
      let invalid=false;try{structuredClone(buffer,{transfer:[{}]})}catch(e){invalid=true}
      check(invalid&&buffer.byteLength===4,'invalid transfer');
      const moved=structuredClone(buffer,{transfer:[buffer]});
      check(moved.byteLength===4&&new Uint8Array(moved)[2]===42&&buffer.byteLength===0,'transferred buffer detached');
      const other=new ArrayBuffer(2);
      check(structuredClone(undefined,{transfer:[other]})===undefined&&other.byteLength===0,'undefined value');
      let missing=false;try{structuredClone()}catch(e){missing=true}check(missing,'missing value');
      let caught=false;try{structuredClone({bad:()=>{}})}catch(e){caught=true}
      check(caught&&structuredClone({ok:8}).ok===8,'failure recovery');
      const OriginalMap=Map;let calls=0;
      globalThis.Map=function(){calls++;return new OriginalMap()};
      try {check(structuredClone({ok:9}).ok===9&&calls===0,'native clone ignores author Map')}finally{globalThis.Map=OriginalMap}
      const token={};let originalThrown=false;
      try{structuredClone({get x(){throw token}})}catch(e){originalThrown=e===token}
      check(originalThrown,'original thrown identity');
      check(names===Object.getOwnPropertyNames(globalThis).join('|'),'no helper globals');
      return true;
    })()"#,
    );
}
