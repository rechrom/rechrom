//! Facade wiring of the events area's listener records
//! (`webapi_events::event_listeners`) and Event dispatch
//! (`webapi_events::realm_events`): the realm's listener-target table, the
//! host graph's listener edges and the `RealmEventHost` port. The records,
//! EventTarget hosts, listener invocation and dispatchEvent live in
//! `webapi_events`.

use super::*;
use interaction::dispatch::core::dom::events::{
    add_event_listener_options_resolved::AbortAlgorithmHandle, event::EventRef,
    event_listener::EventListenerRef, event_target::EventTarget,
};
use javascript::javascript_runtime::{JavaScriptException, JavaScriptRuntime};
use webapi_events::realm_events::{RealmEventHost, RealmEvents, SyntheticEventHandler};
pub(super) use webapi_events::event_listeners::{
    CreateAbortTarget, CreateGenericTarget, HasBlockingListener, Listener, ListenerCallback,
    ListenerTargets, NativeEventContext,
};
use webapi_bindings::idl::{IDLException, IDLResult};
use webapi_events::bindings::{EventTargetBindingHost, ListenerOptions};
use webapi_events::event_listeners::{CreateListenerTarget, ListenerBindingGraph};

impl ListenerBindingGraph for DOMHostGraph {
    fn KeepListenerCallbackCells(self: Rc<Self>, cells: Vec<u64>) -> Box<dyn std::any::Any> {
        Box::new(DOMHostGraph::KeepListenerCells(&self, cells))
    }
    fn ClearListenerCallbackReferences(&self, owner: HostObjectId) {
        DOMHostGraph::ClearListenerReferences(self, owner);
    }
    fn ReleaseListenerCallbackReference(&self, owner: HostObjectId, slot: u64) {
        DOMHostGraph::ListenerReference(self, owner, slot, None);
    }
    fn RegisterListenerAbortAlgorithm(
        &self,
        listener: &EventListenerRef,
        handle: Rc<dyn AbortAlgorithmHandle>,
    ) {
        self.window_store
            .get()
            .expect("native abort binding owner")
            .RegisterAbortAlgorithm(listener, handle);
    }
}

// The generated EventTarget members' port (`webapi_events::bindings`): the
// realm's listener-target table, listener callback references and
// AbortSignal owners.
impl EventTargetBindingHost for DOMJavaScriptBindings {
    fn IsEventTarget(&self, receiver: HostObjectId) -> bool {
        self.IsEventTargetReceiver(receiver)
    }
    // EventTarget::Create (event_target.cc): a generic EventTargetImpl.
    fn CreateEventTarget(&mut self) -> IDLResult<HostObjectRef> {
        self.native_store
            .CreateGenericEventTarget()
            .map(|id| HostObjectRef { id })
            .ok_or_else(|| {
                IDLException::TypeError(
                    "Failed to construct 'EventTarget': the execution context is destroyed."
                        .into(),
                )
            })
    }
    // event_target.cc:575-600 AddEventListenerInternal over the resolved
    // options; a listener already registered is not added again.
    fn AddEventListener(
        &mut self,
        receiver: HostObjectId,
        event_type: &str,
        callback: JavaScriptFunction,
        options: ListenerOptions,
    ) -> IDLResult<()> {
        use interaction::dispatch::core::dom::events::add_event_listener_options_resolved::AddEventListenerOptionsResolved;
        let mut resolved = AddEventListenerOptionsResolved::new();
        resolved.setCapture(options.capture);
        if let Some(once) = options.once {
            resolved.setOnce(once);
        }
        if let Some(passive) = options.passive {
            resolved.setPassive(passive);
        }
        // AddEventListenerOptions.signal (add_event_listener_options.idl):
        // an AbortSignal, possibly lent from another host namespace.
        if let Some(signal) = options
            .signal
            .filter(|signal| !matches!(signal, HostValue::Undefined(_) | HostValue::Null(_)))
        {
            let Some(signal) = self.native_store.SignalFromValue(&signal) else {
                return Err(IDLException::TypeError(
                    "Failed to execute 'addEventListener' on 'EventTarget': Failed to read the 'signal' property from 'AddEventListenerOptions': Failed to convert value to 'AbortSignal'.".into(),
                ));
            };
            resolved.setSignal(signal);
        }
        let target = self.ListenerTarget(receiver);
        let slot = self.NewListenerSlot();
        let listener = Rc::new(Listener::new(
            receiver,
            self.StoreListenerCallback(receiver, slot, &callback),
            slot,
            false,
            self.callback_context.borrow().clone(),
            self.callback_context.clone(),
            {
                let weak = Rc::downgrade(&self.native_store);
                let weak: std::rc::Weak<dyn std::any::Any> = weak;
                weak
            },
        ));
        if !target.addEventListenerWithOptions(event_type, Some(listener.clone()), resolved) {
            self.RemoveListenerReference(&listener);
        }
        Ok(())
    }
    // event_target.cc:760-772: the registration with an equal callback and
    // capture flag.
    fn RemoveEventListener(
        &mut self,
        receiver: HostObjectId,
        event_type: &str,
        callback: JavaScriptFunction,
        capture: bool,
    ) -> IDLResult<()> {
        let target = self.ListenerTarget(receiver);
        let listener = Listener::new(
            receiver,
            ListenerCallback::Rooted(callback),
            self.NewListenerSlot(),
            false,
            self.callback_context.borrow().clone(),
            self.callback_context.clone(),
            {
                let weak = Rc::downgrade(&self.native_store);
                let weak: std::rc::Weak<dyn std::any::Any> = weak;
                weak
            },
        );
        target.removeEventListener(event_type, Some(&listener), capture);
        Ok(())
    }
}

impl DOMJavaScriptBindings {
    pub(super) fn ListenerTarget(&self, id: HostObjectId) -> Rc<EventTarget> {
        self.listeners
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| {
                CreateListenerTarget(
                    id,
                    &self.document,
                    (id == 0).then(|| self.window_store.NativeContext()),
                    Rc::downgrade(&self.host_graph) as std::rc::Weak<dyn ListenerBindingGraph>,
                    &self.event_handler_registry,
                )
            })
            .clone()
    }
}

// The realm's Event dispatch port (`webapi_events::realm_events`): its
// listener targets, bootstrap helpers, native EventTargets (the Window
// store's) and the Page's synthetic dispatch door.
impl RealmEventHost for DOMJavaScriptBindings {
    fn RealmEvents(&self) -> &RealmEvents {
        &self.services.realm
    }
    fn RealmEventsMut(&mut self) -> &mut RealmEvents {
        &mut self.services.realm
    }
    fn SetDispatchFocusedNode(&mut self, id: Option<HostObjectId>) {
        self.SetFocusedNode(id);
    }
    fn ExistingListenerTarget(&self, id: HostObjectId) -> Option<Rc<EventTarget>> {
        self.listeners.borrow().get(&id).cloned()
    }
    fn BootstrapHelper(&self, name: &str) -> Option<JavaScriptFunction> {
        self.method_wrappers.get(name).cloned()
    }
    fn CurrentEventSlot(&self) -> Rc<RefCell<Option<HostValue>>> {
        self.current_event.clone()
    }
    fn IsNativeEventTarget(&self, receiver: HostObjectId) -> bool {
        self.native_store.NativeTarget(receiver).is_some()
    }
    fn PrepareNativeTargetDispatch(
        &self,
        receiver: HostObjectId,
        kind: String,
        bubbles: bool,
        cancelable: bool,
        composed: bool,
        handle: HostValue,
        native: Option<EventRef>,
        initialized: bool,
        constructed: bool,
    ) -> HostContinuation {
        self.native_store.PrepareNativeDispatch(
            receiver,
            kind,
            bubbles,
            cancelable,
            composed,
            handle,
            native,
            initialized,
            constructed,
        )
    }
    fn SyntheticDispatcher(&self) -> Option<SyntheticEventHandler> {
        self.services.host.dispatch_synthetic.clone()
    }
    fn RealmIsValid(&self) -> bool {
        self.runtime_realm.IsValid()
    }
}

impl DOMJavaScriptBindings {
    /// The trusted Blink Event of a document lifecycle step
    /// (`webapi_events::lifecycle_event::CreateLifecycleEvent`) on this
    /// realm's embedding clock.
    pub fn CreateLifecycleEvent(&self, event_type: &str) -> EventRef {
        let clock = self
            .services
            .host
            .event_clock
            .as_ref()
            .expect("DOM bindings retain their embedding event clock");
        webapi_events::lifecycle_event::CreateLifecycleEvent(&**clock, event_type)
    }

    /// `webapi_events::lifecycle_event::PrepareLifecycleEventInvocation`.
    pub fn PrepareLifecycleEventInvocation(
        &self,
        native: &EventRef,
        phase: EventPhase,
        capture_listeners: bool,
    ) {
        webapi_events::lifecycle_event::PrepareLifecycleEventInvocation(
            native,
            phase,
            capture_listeners,
        );
    }

    /// `webapi_events::lifecycle_event::FinishLifecycleEvent`.
    pub fn FinishLifecycleEvent(&self, native: &EventRef) {
        webapi_events::lifecycle_event::FinishLifecycleEvent(native);
    }

    /// The listeners of one invocation, run in the realm's host-object
    /// namespace (`webapi_events::realm_events::DispatchEventListeners`).
    pub fn DispatchEventListeners(
        bindings: &Rc<RefCell<Self>>,
        invocation: &EventListenerInvocation<'_>,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        report_error: &mut dyn FnMut(&JavaScriptException),
    ) -> EventListenerResult {
        let mut result = None;
        runtime
            .WithHostRuntime(realm, &mut |runtime| {
                result = Some(Self::DispatchEventListenersScoped(
                    bindings,
                    invocation,
                    runtime,
                    report_error,
                ));
            })
            .expect("current concrete HostRuntime");
        result.expect("synchronous listener dispatch")
    }

    pub fn DispatchEventListenersScoped(
        bindings: &Rc<RefCell<Self>>,
        invocation: &EventListenerInvocation<'_>,
        runtime: &mut dyn JavaScriptHostRuntime,
        report_error: &mut dyn FnMut(&JavaScriptException),
    ) -> EventListenerResult {
        let namespace = bindings.borrow().HostObjectNamespace();
        let _namespace = namespace
            .as_ref()
            .map(|namespace| runtime.EnterHostObjectNamespace(namespace));
        webapi_events::realm_events::DispatchEventListeners(
            bindings,
            invocation,
            &RefCell::new(runtime),
            report_error,
        )
    }

    pub fn SetSyntheticEventHandler(&mut self, handler: Option<SyntheticEventHandler>) {
        self.services.host.dispatch_synthetic = handler;
    }

    pub fn SetFormDataConstructor(&mut self, constructor: Option<doors::FormDataConstructor>) {
        self.native_store.BindFormDataConstructor(constructor);
    }

    pub fn SetFormSubmissionHandler(
        &mut self,
        handler: Option<webapi_html::doors::SubmitFormHandler>,
    ) {
        self.services.host.submit_form = handler;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dom::dom_mutation::ApplyDOMMutations;
    use dom::persistent_document::ResolvedNodeStyle;
    use javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime;
    use layout::input::{Display, ExtendedStyle, Position, TextDirection};
    use webapi_events::event_clock::StandaloneEventClock;

    fn check(runtime: &mut dyn JavaScriptRuntime, realm: &JavaScriptRealm, source: &str) {
        let result = runtime.Evaluate(realm, source, "services-test.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
    }
    fn native_click(
        document: Rc<RefCell<DOM>>,
        target: HostObjectId,
    ) -> interaction::dispatch::core::dom::events::event::EventRef {
        use interaction::dispatch::core::dom::events::event::{
            Event, EventClock, EventInit, EventRef, PhaseType,
        };
        let clock = StandaloneEventClock::new();
        let native = EventRef::new(Event::CreateWithInitializer(
            "click",
            &EventInit {
                bubbles: true,
                cancelable: true,
                composed: true,
            },
            &clock as &dyn EventClock,
        ));
        {
            let mut owner = native.borrow_mut();
            owner.SetTarget(interaction::DomEventTargets::new(document).ResolveTarget(target));
            let base = owner.BaseEventMut();
            base.SetTrusted(true);
            base.SetEventPhase(PhaseType::kAtTarget);
        }
        native
    }
    #[test]
    fn listener_snapshot_reentry_once_passive_errors_and_event_lifetime() {
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            "<p id=target></p>",
        )));
        let changed = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document.clone(),
            Box::new(move |m| {
                ApplyDOMMutations(
                    changed.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(m),
                )
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings.clone());
        check(&mut runtime, &realm, crate::DOMBootstrapSource());
        check(
            &mut runtime,
            &realm,
            r#"
            function check(v,s){if(!v)throw Error(s)}
            var log=[],saved, target=document.getElementById('target');
            function removed(){log.push('removed')}
            function added(){log.push('added')}
            function first(e){saved=e;check(this===target && e.target===target && e.currentTarget===target && e.eventPhase===2 && e.type==='click','event target');log.push('first');target.removeEventListener('click',removed);target.addEventListener('click',added);target.textContent='changed';e.preventDefault();check(!e.defaultPrevented,'passive');}
            target.addEventListener('click',first,{once:true,passive:true});
            target.addEventListener('click',first,{once:false});
            target.addEventListener('click',removed);
            target.onclick=function(e){log.push('attribute');e.preventDefault();};
            target.addEventListener('click',function(){log.push('error');throw Error('listener failed')});
            target.addEventListener('click',function(e){log.push('last');e.stopImmediatePropagation()});
            target.addEventListener('click',function(){log.push('unreachable')});
        "#,
        );
        let target = match bindings
            .borrow_mut()
            .call(
                document
                    .borrow()
                    .GetDocument()
                    .Node(document.borrow().GetDocument().Root())
                    .Id(),
                "getElementById",
                &[HostValue::String("target".into())],
            )
            .value
        {
            HostValue::Object(o) => o.id,
            _ => panic!("target"),
        };
        let event = native_click(document.clone(), target);
        let invocation = EventListenerInvocation {
            event: &event,
            target_node_id: target,
            current_target_node_id: target,
            phase: EventPhase::kAtTarget,
            capture_listeners: false,
            focused_node_id: None,
        };
        let mut errors = Vec::new();
        let result = DOMJavaScriptBindings::DispatchEventListeners(
            &bindings,
            &invocation,
            &mut runtime,
            &realm,
            &mut |e| errors.push(e.clone()),
        );
        assert!(
            result.prevent_default && result.stop_propagation && result.stop_immediate_propagation
        );
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("listener failed"));
        check(
            &mut runtime,
            &realm,
            "check(JSON.stringify(log)===JSON.stringify(['first','attribute','error','last']),'snapshot order');check(target.textContent==='changed' && saved.currentTarget===null && saved.eventPhase===0 && saved.defaultPrevented,'retained event');target.removeEventListener('click',added);",
        );
        let event = native_click(document.clone(), target);
        let invocation = EventListenerInvocation {
            event: &event,
            ..invocation
        };
        let result = DOMJavaScriptBindings::DispatchEventListeners(
            &bindings,
            &invocation,
            &mut runtime,
            &realm,
            &mut |_| {},
        );
        assert!(result.prevent_default);
        check(
            &mut runtime,
            &realm,
            "check(JSON.stringify(log)===JSON.stringify(['first','attribute','error','last','attribute','error','last']),'once and removal');target.onclick=null;check(target.onclick===null,'attribute cleared');",
        );
    }

    #[test]
    fn listener_registration_liveness_preserves_readd_and_attribute_once() {
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            "<p id=target></p>",
        )));
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document.clone(),
            Box::new(|_| {}),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings.clone());
        check(&mut runtime, &realm, crate::DOMBootstrapSource());
        check(
            &mut runtime,
            &realm,
            r#"
            var log=[], target=document.getElementById('target');
            function removed(){log.push('removed')}
            function attribute(){log.push('attribute')}
            target.addEventListener('click',function(){
                log.push('first');
                target.removeEventListener('click',removed);
                target.addEventListener('click',removed);
            },{once:true});
            target.addEventListener('click',removed);
            target.addEventListener('click',attribute,{once:true});
            target.onclick=attribute;
        "#,
        );
        let target = {
            let owner = document.borrow();
            let tree = owner.GetDocument();
            tree.Node(super::super::find_element_by_id(tree, tree.Root(), "target").unwrap())
                .Id()
        };
        for expected in [
            "first,attribute,attribute",
            "first,attribute,attribute,attribute,removed",
        ] {
            let event = native_click(document.clone(), target);
            let invocation = EventListenerInvocation {
                event: &event,
                target_node_id: target,
                current_target_node_id: target,
                phase: EventPhase::kAtTarget,
                capture_listeners: false,
                focused_node_id: None,
            };
            DOMJavaScriptBindings::DispatchEventListeners(
                &bindings,
                &invocation,
                &mut runtime,
                &realm,
                &mut |e| panic!("{e:?}"),
            );
            check(
                &mut runtime,
                &realm,
                &format!("if(log.join(',')!=={expected:?})throw Error(log.join(','));"),
            );
        }
    }

    #[test]
    fn computed_style_uses_live_resolved_document_and_measurement_callbacks() {
        let _heap = foundation::LayoutHeapScope::new();
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            "<div id=box data-info='one'></div>",
        )));
        let node = {
            let tree = document.borrow();
            let tree = tree.GetDocument();
            super::super::find_element_by_id(tree, tree.Root(), "box").unwrap()
        };
        let id = document.borrow().GetDocument().Node(node).Id();
        let update_document = document.clone();
        let measure_document = document.clone();
        let updated = Rc::new(Cell::new(0));
        let count = updated.clone();
        let host = DOMBindingsHost {
            update_style: Some(Box::new(move |_| {
                count.set(count.get() + 1);
                let mut resolved = ResolvedNodeStyle::default();
                resolved.style.display = Display::kInlineFlex;
                resolved.style.position = Position::kSticky;
                resolved.style.direction = TextDirection::kRtl;
                resolved.style.paint.visible = false;
                resolved.style.paint.opacity = 0.25;
                resolved.style.paint.color = foundation::PaintColor {
                    red: 18.0 / 255.0,
                    green: 52.0 / 255.0,
                    blue: 86.0 / 255.0,
                    alpha: 128.0 / 255.0,
                };
                resolved.style.padding.left = 2.125;
                resolved.style.border.top = 1.5;
                resolved.style.extended = Some(
                    ExtendedStyle {
                        font_size: 20.0,
                        font_weight: 700.0,
                        font_italic: true,
                        line_height_percent: Some(150.0),
                        text_align: layout::input::TextAlign::kCenter,
                        text_align_last: layout::input::TextAlignLast::kRight,
                        ..Default::default()
                    }
                    .into(),
                );
                let initial = unsafe {
                    &*layout_style::style::computed_style::ComputedStyle::GetInitialStyleSingleton(
                    )
                };
                let mut builder =
                    layout_style::style::computed_style::ComputedStyleBuilder::from_style(
                        initial,
                    );
                builder.SetMinHeightOwned(foundation::Length::MinContent().clone());
                builder.SetMinWidthOwned(foundation::Length::Fixed(13.5));
                builder.SetMaxWidthOwned(foundation::Length::Percent(75.0));
                builder.SetMaxHeightOwned(foundation::Length::None().clone());
                resolved
                    .SetComputedStyleOwner(foundation::Persistent::from_ptr(builder.TakeStyle()
                        as *mut layout_style::style::computed_style::ComputedStyle));
                std::sync::Arc::make_mut(&mut resolved.custom_properties)
                    .insert("--value".into(), Some(" green ".into()));
                update_document
                    .borrow_mut()
                    .GetDocumentMut()
                    .SetResolvedStyle(node, resolved);
            })),
            read_metric: Some(Box::new(move |target, name| {
                assert_eq!(target, id);
                // Reenter the document to verify no read guard survives a call.
                let tree = &mut *measure_document.borrow_mut();
                assert!(tree.GetDocumentMut().FindNodeById(target).is_some());
                Some(match name {
                    "contentWidth" => 121.234567,
                    "offsetWidth" => 128.0,
                    _ => 0.0,
                })
            })),
            ..Default::default()
        };
        let changed = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::WithHost(
            document,
            Box::new(move |m| {
                ApplyDOMMutations(
                    changed.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(m),
                )
            }),
            host,
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings);
        check(&mut runtime, &realm, crate::DOMBootstrapSource());
        check(
            &mut runtime,
            &realm,
            r#"
            function check(v,s){if(!v)throw Error(s)}
            var box=document.getElementById('box'),s=getComputedStyle(box);
            check(s.display==='inline-flex' && s.position==='sticky' && s.direction==='rtl' && s.visibility==='hidden','resolved style');
            check(s.opacity==='0.25' && s.fontSize==='20px' && s.fontWeight==='700' && s.fontStyle==='italic' && s.lineHeight==='30px','font/paint values');
            check(s.textAlign==='center' && s.textAlignLast==='right','text alignment');
            check(s.minHeight==='min-content' && s.minWidth==='13.5px' && s.maxWidth==='75%' && s.maxHeight==='none','min/max size serialization');
            // Text splitters preserve alignment by copying the resolved value
            // onto the generated block line wrapper.  Keep this hydration path
            // from silently taking its `left` fallback.
            var line=document.createElement('span');
            line.style.textAlign=s.textAlign||'left';
            check(line.style.textAlign==='center','hydrated line alignment');
            check(s.width==='121.235px' && s.paddingLeft==='2.125px' && s.borderTopWidth==='1.5px' && s.getPropertyValue('--value')===' green ' && s.color==='rgba(18, 52, 86, 0.5)','source serialization');
            check(box.offsetWidth===128,'metric');
            var attrs=box.attributes;check(attrs.length===2 && attrs[0].name==='id' && attrs[0].value==='box' && attrs[1].name==='data-info' && attrs[1].namespaceURI===null,'attribute snapshot');
            box.setAttribute('data-info','two');check(attrs[1].value==='one' && box.attributes[1].value==='two','new attribute snapshot');
            check(new XMLSerializer().serializeToString(box)==='<div id="box" data-info="two"></div>','serializeNode');
        "#,
        );
        assert!(updated.get() >= 10);
    }
}

#[cfg(test)]
mod geometry_snapshot_tests {
    use super::*;
    use javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime;
    #[test]
    fn client_rects_keep_fresh_public_snapshots_and_overrides_without_permanent_host_records() {
        let document = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            "<div id=box></div>",
        )));
        let reads = Rc::new(Cell::new(0));
        let read_count = reads.clone();
        let host = DOMBindingsHost {
            read_geometry: Some(Box::new(move |_| {
                let index = read_count.get();
                read_count.set(index + 1);
                if index == 0 {
                    return vec![];
                }
                vec![
                    foundation::paint_rect::PaintRect {
                        x: index as f64 + 0.125,
                        y: -2.5,
                        width: -4.25,
                        height: 5.5,
                    },
                    foundation::paint_rect::PaintRect {
                        x: 7.0,
                        y: 8.0,
                        width: 0.0,
                        height: 0.0,
                    },
                ]
            })),
            ..Default::default()
        };
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::WithHost(
            document,
            Box::new(|_| {}),
            host,
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings.clone());
        assert!(runtime
            .Evaluate(&realm, crate::DOMBootstrapSource(), "browser:dom-webidl")
            .Succeeded());
        let records_before = bindings.borrow().records.borrow().len();
        let next_id_before = bindings.borrow().next_collection_id.get();
        let result=runtime.Evaluate(&realm,r#"
            function check(v,m){if(!v)throw Error(m)}
            const box=document.getElementById('box');
            const empty=box.getClientRects();check(empty.length===0 && empty.item(0)===null,'empty list');
            const first=box.getClientRects(),second=box.getClientRects();
            check(Array.isArray(first) && first!==second && first[0]!==second[0],'fresh public list and rect');
            check(first[0] instanceof DOMRect && first[0] instanceof DOMRectReadOnly,'unchanged DOMRect prototypes');
            check(first[0].x===1.125 && first[0].left===-3.125 && first[0].right===1.125 && first.item(0)===first[0] && first.item(9)===null,'snapshot values and item identity');
            first[0].x=123;check(second[0].x===2.125,'independent old snapshot');
            const fromRect=DOMRect.fromRect;let converted=0;
            DOMRect.fromRect=function(rect){converted++;return fromRect.call(this,rect)};
            const third=box.getClientRects();check(converted===2 && third[0].x===3.125,'fromRect override still invoked');
            DOMRect.fromRect=fromRect;
            const original=box.getClientRects;
            box.getClientRects=()=>[new DOMRect(5,6,7,8)];
            const custom=box.getBoundingClientRect();check(custom.x===5 && custom.y===6 && custom.width===7 && custom.height===8,'existing getClientRects override retained');
            delete box.getClientRects;
            for(let i=0;i<32;i++) {
                const list=original.call(box);check(list.length===2 && list[0] instanceof DOMRect,'repeated actual geometry');
            }
        "#,"geometry-snapshot-test.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            reads.get(),
            36,
            "every actual public query still calls real geometry service"
        );
        assert_eq!(
            bindings.borrow().records.borrow().len(),
            records_before,
            "temporary geometry never enters permanent records registry"
        );
        assert_eq!(
            bindings.borrow().next_collection_id.get(),
            next_id_before,
            "temporary geometry never allocates persistent host IDs"
        );
    }
}
