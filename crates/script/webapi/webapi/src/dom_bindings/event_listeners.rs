//! Facade wiring of the events area's listener records
//! (`webapi_events::event_listeners`) and Event dispatch
//! (`webapi_events::realm_events`): the realm's listener-target table, the
//! host graph's listener edges and the `RealmEventHost` port. The records,
//! EventTarget hosts, listener invocation and dispatchEvent live in
//! `webapi_events`.

use super::*;
use interaction::events::{EventListenerRef, EventRef, EventTarget};
use javascript::javascript_runtime::{JavaScriptException, JavaScriptRuntime};
use webapi_events::realm_events::{RealmEventHost, RealmEvents, SyntheticEventHandler};
pub(super) use webapi_events::event_listeners::{
    HasBlockingListener, Listener, ListenerCallback, ListenerTargets, NativeEventContext,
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
        handle: Rc<dyn std::any::Any>,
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
        let resolved = webapi_events::event_listeners::ResolveListenerOptions(options, &|signal| self.native_store.SignalFromValue(signal))?;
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
            return Ok(());
        }
        // LocalDOMWindow::AddedEventListener's DOMWindowStorageController::
        // DidAddEventListener (local_dom_window.cc, dom_window_storage_
        // controller.cc:37-50).
        self.DidAddWindowEventListener(receiver, event_type);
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
    pub(crate) fn ListenerTarget(&self, id: HostObjectId) -> Rc<EventTarget> {
        // The content attribute listeners recorded before this binding call
        // are registered first (ParseAttribute ran synchronously in Blink).
        self.event_handler_attributes.Apply();
        self.listeners
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| {
                CreateListenerTarget(
                    id,
                    &self.document,
                    self.event_handler_document,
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
        self.event_handler_attributes.Apply();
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
    /// EventTarget::dispatchEventForBindings of a script-dispatched Event
    /// through the frame's event dispatcher, in the calling ScriptState with
    /// the Event in flight (`ActiveSyntheticDispatch`) read when the call
    /// runs.
    fn SyntheticDispatcher(&self) -> Option<SyntheticEventHandler> {
        self.native_store.FrameInteraction()?;
        let store = self.native_store.clone();
        let synthetic = self.services.SyntheticDispatchSource();
        Some(Rc::new(move |event: EventRef, target: HostObjectId, runtime: &mut dyn JavaScriptHostRuntime| {
            store.WithFrameInteraction(runtime, synthetic(), |engine, document| {
                engine.DispatchEventForBindings(event, target, document);
            });
        }))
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

    /// Node::DispatchEvent of a user-agent Event at the element `target`
    /// through the frame's EventDispatcher, in this realm's ScriptState:
    /// HTMLScriptElement::DispatchLoadEvent / DispatchErrorEvent
    /// (html_script_element.cc:422-430) call DispatchEvent, so the Event
    /// takes the full EventPath (capture listeners on the Document and the
    /// element's ancestors, then the target). Returns the Event back when
    /// the Window has no frame Interaction, for the caller's at-target
    /// fallback.
    pub fn DispatchNativeDOMEvent(
        bindings: &Rc<RefCell<Self>>,
        event: EventRef,
        target: HostObjectId,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
    ) -> Option<EventRef> {
        let store = bindings.borrow().native_store.clone();
        if store.FrameInteraction().is_none() {
            return Some(event);
        }
        let mut event = Some(event);
        runtime
            .WithHostRuntime(realm, &mut |runtime| {
                let Some(native) = event.take() else {
                    return;
                };
                let undelivered = native.clone();
                if store
                    .WithFrameInteraction(runtime, None, |engine, document| {
                        engine.DispatchNativeDOMEvent(native, target, document);
                    })
                    .is_none()
                {
                    event = Some(undelivered);
                }
            })
            .expect("current concrete HostRuntime");
        event
    }

    pub fn DispatchEventListenersScoped(
        bindings: &Rc<RefCell<Self>>,
        invocation: &EventListenerInvocation<'_>,
        runtime: &mut dyn JavaScriptHostRuntime,
        report_error: &mut dyn FnMut(&JavaScriptException),
    ) -> EventListenerResult {
        // Release the bindings borrow before a listener can re-enter.
        let dispatch = bindings.borrow().operations.dispatch_listeners;
        dispatch(bindings, invocation, runtime, report_error)
    }

    pub(super) fn InvokeListeners(
        bindings: &Rc<RefCell<Self>>,
        invocation: &EventListenerInvocation<'_>,
        runtime: &mut dyn JavaScriptHostRuntime,
        report_error: &mut dyn FnMut(&JavaScriptException),
    ) -> EventListenerResult {
        let (namespace, attributes) = {
            let this = bindings.borrow();
            (this.HostObjectNamespace(), this.event_handler_attributes.clone())
        };
        // The realm's main world, for the content attribute listeners
        // recorded so far (registered before the listeners are selected).
        attributes.NoteRuntime(&*runtime);
        attributes.Apply();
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

}

#[cfg(test)]
mod tests {
    use super::*;
    use dom::dom_mutation::ApplyDOMMutations;

    use javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime;

    use webapi_events::event_clock::StandaloneEventClock;

    fn check(runtime: &mut dyn JavaScriptRuntime, realm: &JavaScriptRealm, source: &str) {
        let result = runtime.Evaluate(realm, source, "services-test.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
    }
    fn native_click(
        document: Rc<RefCell<DOM>>,
        target: HostObjectId,
    ) -> interaction::events::EventRef {
        use interaction::events::{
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
        // The wrapper's native object: the target's dom::Node.
        let node = {
            let current = document.borrow();
            let d = current.GetDocument();
            d.FindNodeById(target).map(|index| d.NodeHandle(index))
        };
        {
            let mut owner = native.borrow_mut();
            owner.SetTarget(node.map(|node| interaction::events::DomEventTargets::new(document).Target(node)));
            let base = owner.BaseEventMut();
            base.SetTrusted(true);
            base.SetEventPhase(PhaseType::kAtTarget);
        }
        native
    }
    #[test]
    fn listener_snapshot_reentry_once_passive_errors_and_event_lifetime() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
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
                None,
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
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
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
            tree.Node(tree.FindElementByIdInTreeScope(tree.Root(), "target").unwrap())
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
}

#[cfg(test)]
mod geometry_snapshot_tests {
    use super::*;
    use javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime;
    #[test]
    fn client_rects_and_bounds_return_independent_native_snapshots() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
            "<div id=box></div>",
        )));
        let reads = Rc::new(Cell::new(0));
        let read_count = reads.clone();
        let host = DOMBindingsHost {
            read_geometry: Some(Box::new(move |_, result| {
                use crate::dom_bindings::ElementGeometry;
                let index = read_count.get();
                read_count.set(index + 1);
                let rects = match result {
                    ElementGeometry::ClientRects(rects) => rects,
                    ElementGeometry::BoundingClientRect(bounds) => {
                        *bounds = foundation::paint_rect::PaintRect {
                            x: 1.25,
                            y: -2.5,
                            width: 11.,
                            height: 13.,
                        };
                        return;
                    }
                };
                if index == 0 {
                    return;
                }
                rects.extend([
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
                ]);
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
        let result=runtime.Evaluate(&realm,r#"(() => {
            function check(v,m){if(!v)throw Error(m)}
            const box=document.getElementById('box');
            const empty=box.getClientRects();check(empty.length===0 && empty.item(0)===null,'empty list');
            const first=box.getClientRects(),second=box.getClientRects();
            check(first instanceof DOMRectList && !Array.isArray(first) && first!==second && first[0]!==second[0],'fresh public list and rect');
            check(first[0] instanceof DOMRect && first[0] instanceof DOMRectReadOnly,'unchanged DOMRect prototypes');
            check(first[0].x===1.125 && first[0].left===-3.125 && first[0].right===1.125 && first.item(0)===first[0] && first.item(9)===null,'snapshot values and item identity');
            first[0].x=123;check(second[0].x===2.125,'independent old snapshot');
            const fromRect=DOMRect.fromRect;let converted=0;
            DOMRect.fromRect=function(rect){converted++;return fromRect.call(this,rect)};
            const third=box.getClientRects();check(converted===0 && third[0].x===3.125,'native list bypasses DOMRect.fromRect');
            DOMRect.fromRect=fromRect;
            const original=box.getClientRects;
            box.getClientRects=()=>[new DOMRect(5,6,7,8)];
            const custom=box.getBoundingClientRect();check(custom.x===1.25 && custom.y===-2.5 && custom.width===11 && custom.height===13,'native bounds bypass the getClientRects override');
            delete box.getClientRects;
            for(let i=0;i<32;i++) {
                const list=original.call(box);check(list.length===2 && list[0] instanceof DOMRect,'repeated actual geometry');
            }
        })()"#,"geometry-snapshot-test.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            reads.get(),
            37,
            "every actual public query still calls real geometry service"
        );
        assert_eq!(
            bindings.borrow().records.borrow().len(),
            records_before,
            "temporary geometry never enters permanent records registry"
        );
        // Native DOMRectList and DOMRect wrappers consume fresh IDs.
        // Collection retires their store entries without reusing those IDs.
        let next_id = bindings.borrow().next_collection_id.get();
        assert!(next_id > next_id_before);
        runtime.CollectGarbage();
        // The next entry delivers released wrapper IDs to the Window store.
        assert!(runtime.Evaluate(&realm, "void 0", "after-gc.js").Succeeded());
        let bindings = bindings.borrow();
        let retained = (next_id_before..next_id)
            .filter(|&id| bindings.native_store.NativeObject(id).is_some())
            .count();
        assert_eq!(retained, 0, "temporary geometry survived collection");
    }
}
