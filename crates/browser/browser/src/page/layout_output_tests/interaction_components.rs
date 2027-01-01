//! Verify the public engine contracts from outside the interaction crate.
use super::*;
use crate::{
    IEventDispatchEngine, IMenuListSelectionEngine, IScrollingEngine, ISelectionEngine,
    InteractionComponents,
};
use interaction::embedder::{
    components::{AttachedFrame, DispatchEventResult, ObservedDocument},
    hit_test::{CaretPositionQuery, HitTestPositionData},
    scroll::ScrollSourceType,
};
use interaction::events::{Event, EventRef};
use interaction::mutation::{
    InteractionDocument, InteractionFrameId, InteractionMutation, PageInteractionMutation,
    SelectionEdit,
};
use interaction::Interaction;
use std::cell::Cell;

#[derive(Default)]
struct Calls {
    attached: Cell<usize>,
    detached: Cell<usize>,
    moves: Cell<usize>,
    control: Cell<Option<(u64, crate::ControlSelectionSource)>>,
    scrolls: Cell<usize>,
    events: Cell<usize>,
    observed: Cell<*const dom::Document>,
    prepaint: Cell<*const dom::Document>,
    hit: Cell<Option<dom::Node>>,
    boundary: Cell<Option<dom::Node>>,
    position: Cell<Option<HitTestPositionData>>,
}

struct Dispatch(Rc<Calls>);
impl IEventDispatchEngine for Dispatch {
    fn Dispatch(
        &self,
        turn: &crate::DispatchContext<'_, '_, '_>,
        dispatch: crate::EventDispatch<'_>,
    ) -> DispatchEventResult {
        if dispatch.event.borrow().BaseEvent().r#type() == "example" {
            self.0.events.set(self.0.events.get() + 1);
            turn.Apply(InteractionMutation::SelectionHandle(SelectionEdit::MoveCaret((1, 2))))
                .unwrap();
        }
        crate::EventDispatchEngine.Dispatch(turn, dispatch)
    }
}

#[test]
fn scripted_page_without_user_input_still_dispatches_dom_events() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::default();
        let config = || {
            let mut config = PageConfig::new(
                &context,
                320.,
                200.,
                PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
            );
            config.scripts = ScriptConfig::Enabled;
            config
        };

        struct Events(Rc<Calls>);
        impl IEventDispatchEngine for Events {
            fn Attach(&self, _: InteractionFrameId, _: &InteractionDocument) {
                self.0.attached.set(self.0.attached.get() + 1);
            }
            fn Detach(&self, _: InteractionFrameId) {
                self.0.detached.set(self.0.detached.get() + 1);
            }
            fn Dispatch(
                &self,
                turn: &crate::DispatchContext<'_, '_, '_>,
                dispatch: crate::EventDispatch<'_>,
            ) -> DispatchEventResult {
                if dispatch.event.borrow().BaseEvent().r#type() == "preview-ready" {
                    self.0.events.set(self.0.events.get() + 1);
                }
                crate::EventDispatchEngine.Dispatch(turn, dispatch)
            }
        }

        let calls = Rc::new(Calls::default());
        let mut custom = config();
        custom.rendering.document_events = Some(crate::DocumentEventEngine::new(
            Box::new(Events(calls.clone())),
        ));
        let mut preview = Page::new(custom).unwrap();
        let mut standard = Page::new(config()).unwrap();
        let mut full = config();
        full.rendering.interaction = Some(InteractionModule::default());
        let mut reference = Page::new(full).unwrap();
        let mut last = None;
        for (count, color) in [(1, "red"), (2, "blue")] {
            let old = preview.MainDocument();
            let html = r#"<!doctype html><body><div id="status">waiting</div>
                <script>
                document.addEventListener('DOMContentLoaded', () => {
                    const status = document.getElementById('status');
                    document.addEventListener('preview-ready', e => {
                        e.target.textContent = 'ready';
                        e.target.style.backgroundColor = 'COLOR';
                        e.preventDefault();
                    });
                    const accepted = status.dispatchEvent(
                        new Event('preview-ready', {bubbles:true, cancelable:true}));
                    if (!accepted) status.setAttribute('data-canceled', 'yes');
                    let activations = 0;
                    status.addEventListener('DOMActivate', () => ++activations);
                    const click = () => status.dispatchEvent(
                        new MouseEvent('click', {bubbles:true, cancelable:true}));
                    click();
                    status.setAttribute('data-active', String(activations));
                    status.addEventListener('click', e => e.preventDefault());
                    click();
                    status.setAttribute('data-after', String(activations));
                });
                </script>"#.replace("COLOR", color);
            for page in [&mut preview, &mut standard, &mut reference] {
                page.ParseDocumentSource(&html).unwrap();
                page.RunTask().unwrap();
                let check = page.Evaluate(
                    r#"const statusNode = document.getElementById('status');
                       if (statusNode.getAttribute('data-active') !== '1' ||
                           statusNode.getAttribute('data-after') !== '1')
                           throw Error('unexpected activation counts ' + statusNode.getAttribute('data-active') +
                               '/' + statusNode.getAttribute('data-after'));
                       if (statusNode.textContent !== 'ready' || statusNode.getAttribute('data-canceled') !== 'yes')
                           throw Error('script event did not update the DOM: ' + statusNode.textContent);"#,
                    "test:scripted-preview",
                ).unwrap();
                assert!(check.Succeeded(), "{:?}", check.exception);
            }
            assert!(old.EventFrame().is_none());
            assert_eq!(calls.events.get(), count);
            assert_eq!(calls.attached.get(), calls.detached.get() + 1);
            let expected = crate::RenderPagePng(&mut reference, 320, 200).unwrap();
            for page in [&mut preview, &mut standard] {
                assert!(page.state.InteractionEngine().is_none());
                assert!(page.state.RootInteraction().is_none());
                assert!(page.TouchInput().is_none());
                assert!(page.MainDocument().form_controller.get().is_none());
                assert!(page.MainFrame().GetEventHandlerRegistry().is_some());
                let timing = page.state.MainWindowPerformanceTiming().EventTimingSource();
                assert_eq!(timing.EventCount("click"), 0);
                assert!(timing.GetTopMostEventTimingEntry().is_none());
                assert!(expected == crate::RenderPagePng(page, 320, 200).unwrap());
            }
            if let Some(previous) = last.replace(expected) {
                assert!(last.as_ref() != Some(&previous));
            }
        }
        drop(preview);
        assert_eq!(calls.attached.get(), calls.detached.get());
    });
}

#[test]
fn native_key_and_nested_script_event_use_the_installed_dispatcher() {
    crate::test_thread::run(|| {
        use interaction::input_events::{InputEvent, KeyEvent};
        #[derive(Default)]
        struct Delivery {
            key: Cell<Option<usize>>,
            nested: Cell<usize>,
        }
        struct Events(Rc<Delivery>);
        impl IEventDispatchEngine for Events {
            fn Dispatch(
                &self,
                turn: &crate::DispatchContext<'_, '_, '_>,
                dispatch: crate::EventDispatch<'_>,
            ) -> DispatchEventResult {
                let event = dispatch.event;
                let key = {
                    let owner = event.borrow();
                    let base = owner.BaseEvent();
                    assert!(Rc::ptr_eq(&base.RawTarget().unwrap(), dispatch.target));
                    match base.r#type() {
                        "keydown" => {
                            assert!(base.isTrusted());
                            assert_eq!(self.0.key.replace(Some(event.Identity())), None);
                            true
                        }
                        "nested" => {
                            assert!(!base.isTrusted());
                            assert_ne!(self.0.key.get().unwrap(), event.Identity());
                            self.0.nested.set(self.0.nested.get() + 1);
                            false
                        }
                        _ => false,
                    }
                };
                if event.borrow().BaseEvent().r#type() == "nested" {
                    // A replacement can handle this event itself. The JS
                    // caller must see cancellation on its original Event.
                    event.borrow_mut().preventDefault();
                    return DispatchEventResult::kCanceledByEventHandler;
                }
                let result = crate::EventDispatchEngine.Dispatch(turn, dispatch);
                if key {
                    assert_eq!(self.0.key.take(), Some(event.Identity()));
                }
                result
            }
        }
        let calls = Rc::new(Delivery::default());
        let context = crate::BrowserContext::default();
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        config.scripts = ScriptConfig::Enabled;
        config.rendering.interaction = Some(InteractionModule::default());
        config.rendering.document_events = Some(crate::DocumentEventEngine::new(
            Box::new(Events(calls.clone())),
        ));
        let mut page = Page::new(config).unwrap();
        page.ParseDocumentSource("<!doctype html><body>keys</body>")
            .unwrap();
        page.RunTask().unwrap();
        let setup = page
            .Evaluate(
                r#"
            document.addEventListener('keydown', key => {
                const nested = new Event('nested', {cancelable:true});
                if (!key.target.dispatchEvent(nested) && nested.defaultPrevented)
                    key.preventDefault();
            });
        "#,
                "test:nested-dispatch",
            )
            .unwrap();
        assert!(setup.Succeeded(), "{:?}", setup.exception);
        let timing = page.state.MainWindowPerformanceTiming().EventTimingSource();
        let before = timing.EventCount("keydown");
        let result = page
            .Dispatch(&InputEvent::Key(KeyEvent {
                key: "a".into(),
                code: "KeyA".into(),
                key_code: 65,
                ..Default::default()
            }))
            .unwrap();
        assert_eq!(timing.EventCount("keydown"), before + 1);
        assert!(timing.GetTopMostEventTimingEntry().is_none());
        assert_eq!(calls.nested.get(), 1);
        assert_eq!(calls.key.get(), None);
        assert!(result.default_prevented);
        assert!(!result.propagation_stopped);
    });
}

fn popup_page(context: &crate::BrowserContext, popup: Box<dyn crate::IPopupEngine>) -> Page {
    actions_page(
        context,
        Box::new(crate::FormDataEngine),
        Box::new(crate::FormResetEngine),
        Box::new(crate::FormHistoryEngine),
        Box::new(crate::TemporalInputEngine),
        Box::new(crate::SpinButtonEngine),
        Box::new(crate::AnchorEngine),
        popup,
    )
}

fn actions_page(
    context: &crate::BrowserContext,
    entries: Box<dyn crate::IFormDataEngine>,
    reset: Box<dyn crate::IFormResetEngine>,
    history: Box<dyn crate::IFormHistoryEngine>,
    temporal: Box<dyn crate::ITemporalInputEngine>,
    spin: Box<dyn crate::ISpinButtonEngine>,
    anchor: Box<dyn crate::IAnchorEngine>,
    popup: Box<dyn crate::IPopupEngine>,
) -> Page {
    let mut config = PageConfig::new(
        context,
        320.,
        200.,
        PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
    );
    config.scripts = ScriptConfig::Enabled;
    config.rendering.interaction = Some(
        InteractionComponents {
            default_actions: Some(Rc::new(crate::DefaultActionEngine::new(
                Box::new(crate::ActivationEngine::default()),
                Box::new(crate::FormValidationEngine),
                Box::new(crate::FormSubmissionEngine),
                entries,
                reset,
                history,
                temporal,
                spin,
                Box::new(crate::RangeInputEngine),
                Box::new(crate::KeyboardDefaultEngine),
                anchor,
                Box::new(crate::PickerEngine::default()),
                popup,
                Box::new(crate::SelectControlEngine::default()),
                Box::new(crate::ValidationMessageEngine::default()),
            ))),
            ..Default::default()
        }
        .into(),
    );
    Page::new(config).unwrap()
}

#[test]
fn interest_and_menu_policies_defer_pointer_interest_and_replay_in_order() {
    crate::test_thread::run(|| {
        use crate::{
            IInterestEngine, IMenuTriangleEngine, InterestAction, InterestChange, InterestEngine,
            InterestInput, MenuTriangleEngine, MenuTriangleEvent, MenuTriangleInput, PopupEngine,
        };
        use dom_values::popup_types::{
            DeferredInterestLoss, InterestLostCancelable, InterestLostPopoverBehavior,
            MenuTriangleId,
        };
        use interaction::{
            embedder::popup::PointerDomError,
            input_events::{InputEvent, MouseEvent, MouseEventType, Offset},
            mutation::PopupTask,
        };

        #[derive(Default)]
        struct Trace {
            blocked: Cell<bool>,
            seeded: Cell<bool>,
            calls: std::cell::RefCell<Vec<&'static str>>,
        }
        struct Interests(Rc<Trace>);
        impl IInterestEngine for Interests {
            fn Handle(
                &self,
                input: &InterestInput<'_>,
                action: InterestAction<'_>,
            ) -> Result<(), PointerDomError> {
                match &action {
                    InterestAction::Pointer(_, "pointerover") if self.0.blocked.get() => {
                        self.0.calls.borrow_mut().push("blocked");
                        return Ok(());
                    }
                    InterestAction::GainTask { .. } => self.0.calls.borrow_mut().push("gain task"),
                    InterestAction::Replay(change) => {
                        input.frame.Read(|d| {
                            let state = d.PopupLifecycleState();
                            assert!(state.active_menu_triangle.is_none());
                            assert!(state.menu_triangles.is_empty());
                        });
                        self.0.calls.borrow_mut().push(match change {
                            InterestChange::Loss(_) => "loss",
                            InterestChange::Gain(_) => "gain",
                        });
                    }
                    _ => {}
                }
                InterestEngine.Handle(input, action)
            }
            fn InterestForElement(&self, input: &InterestInput<'_>, node: u64) -> Option<u64> {
                InterestEngine.InterestForElement(input, node)
            }
            fn SuppressNextFocus(&self, input: &InterestInput<'_>, invoker: u64, target: u64) {
                InterestEngine.SuppressNextFocus(input, invoker, target);
            }
        }
        struct Menus(Rc<Trace>);
        impl IMenuTriangleEngine for Menus {
            fn Handle(
                &self,
                input: &MenuTriangleInput<'_>,
                event: MenuTriangleEvent,
            ) -> Result<(), PointerDomError> {
                match &event {
                    MenuTriangleEvent::Expire(_) => self.0.calls.borrow_mut().push("expire"),
                    MenuTriangleEvent::PopoverShown { .. } => {
                        self.0.calls.borrow_mut().push("shown")
                    }
                    _ => {}
                }
                MenuTriangleEngine.Handle(input, event)
            }
            fn ShouldDefer(
                &self,
                input: &MenuTriangleInput<'_>,
                change: InterestChange,
            ) -> Result<bool, PointerDomError> {
                if let InterestChange::Gain(gain) = change {
                    if !self.0.seeded.replace(true) {
                        // Supply the active menu geometry normally created by a
                        // submenu. The actual policy decides whether to queue the
                        // gain and replays it after a pending loss on expiry.
                        let triangle = MenuTriangleId(1);
                        let task = input
                            .frame
                            .Services()?
                            .PostTask(0., PopupTask::MenuTriangleExpire { triangle });
                        input.frame.UpdateState(|state| {
                            state.active_menu_triangle = Some(triangle);
                            state.next_menu_triangle_id = triangle.0;
                            state.menu_triangles.insert(
                                triangle,
                                dom::popup_state::MenuSafeTriangleData {
                                    invoker: Some(gain.target),
                                    submenu: Some(gain.target),
                                    triangle: Default::default(),
                                    submenu_quad: Default::default(),
                                    deferred_gains: Vec::new(),
                                    deferred_losses: vec![DeferredInterestLoss {
                                        invoker: gain.target,
                                        target: gain.target,
                                        cancelable: InterestLostCancelable::Cancelable,
                                        behavior: InterestLostPopoverBehavior::DontClosePopovers,
                                    }],
                                    expire_task: Some(task),
                                },
                            );
                        });
                        self.0.calls.borrow_mut().push("defer");
                    }
                }
                MenuTriangleEngine.ShouldDefer(input, change)
            }
        }

        let context = crate::BrowserContext::default();
        let trace = Rc::new(Trace::default());
        let mut page = popup_page(
            &context,
            Box::new(PopupEngine::new(
                Box::new(crate::CloseWatcherEngine),
                Box::new(crate::DialogEngine),
                Box::new(crate::PopoverEngine),
                Box::new(Interests(trace.clone())),
                Box::new(Menus(trace.clone())),
                Box::new(crate::DetailsToggleEngine),
                Box::new(crate::PopoverInvokerEngine),
            )),
        );
        page.SetSystemCursorSize(0., 0.).unwrap();
        page.ParseDocumentSource(concat!(
            "<!doctype html><style>body{margin:0}button{width:90px;height:50px;interest-delay-start:0s;interest-delay-end:0s}</style>",
            "<button id=one type=button interestfor=card>First</button>",
            "<button id=two type=button interestfor=card>Second</button>",
            "<div popover=auto id=card>Details</div>"
        )).unwrap();
        page.RunTask().unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let document = page.MainDocument().engines.document.Handle();
        let node = id(&page.state, "card");
        let open = || {
            let owner = document.borrow();
            let d = owner.GetDocument();
            d.PopoverOpen(d.FindNodeById(node).unwrap())
        };
        let hover = |page: &mut Page, x| {
            page.Dispatch(&InputEvent::Mouse(MouseEvent {
                r#type: MouseEventType::kMove,
                position: Offset { x, y: 16. },
                ..Default::default()
            }))
            .unwrap();
            for _ in 0..4 {
                page.RunTask().unwrap();
            }
        };
        trace.blocked.set(true);
        hover(&mut page, 16.);
        assert!(!open());
        assert!(trace.calls.borrow().contains(&"blocked"));
        trace.calls.borrow_mut().clear();
        trace.blocked.set(false);
        hover(&mut page, 116.);
        assert_eq!(
            trace.calls.take(),
            ["gain task", "defer", "expire", "loss", "gain", "shown"]
        );
        assert!(open());
    });
}

#[test]
fn popover_policy_controls_invocation_watcher_and_dialog_stack_on_one_page() {
    crate::test_thread::run(|| {
        use crate::{
            IPopoverEngine, PopoverEngine, PopoverEvent, PopoverInput, PopupContext, PopupEngine,
        };
        use interaction::embedder::popup::PointerDomError;

        #[derive(Default)]
        struct Trace {
            block: Cell<bool>,
            reject_invoker: Cell<bool>,
            resolved: Cell<Option<(u64, Option<u64>, Option<crate::PopoverTarget>)>>,
            invoke: Cell<Option<(u64, u64)>>,
            picker: Cell<Option<(u64, u64)>>,
            watcher: Cell<Option<u64>>,
            dialog: Cell<Option<u64>>,
            toggle: Cell<Option<(u64, bool, bool)>>,
        }
        struct Invokers(Rc<Trace>);
        impl crate::IPopoverInvokerEngine for Invokers {
            fn Resolve(
                &self,
                frame: &PopupContext<'_>,
                invoker: u64,
                raw_target: Option<u64>,
            ) -> Option<crate::PopoverTarget> {
                let target = crate::PopoverInvokerEngine.Resolve(frame, invoker, raw_target);
                self.0.resolved.set(Some((invoker, raw_target, target)));
                if self.0.reject_invoker.take() {
                    return None;
                }
                target
            }
        }
        struct Popovers(Rc<Trace>);
        impl IPopoverEngine for Popovers {
            fn Handle(
                &self,
                input: &PopoverInput<'_>,
                event: PopoverEvent<'_>,
            ) -> Result<(), PointerDomError> {
                match &event {
                    PopoverEvent::ShowSelectPicker { node, select } => {
                        self.0.picker.set(Some((*node, *select)));
                        if self.0.block.take() {
                            return Ok(());
                        }
                    }
                    PopoverEvent::SetOpen { open: true, .. } if self.0.block.take() => {
                        return Ok(())
                    }
                    PopoverEvent::Invoke { node, invoker, .. } => {
                        self.0.invoke.set(Some((*node, *invoker)))
                    }
                    PopoverEvent::WatcherClosed(node) => self.0.watcher.set(Some(*node)),
                    PopoverEvent::DialogOpening(node) => self.0.dialog.set(Some(*node)),
                    PopoverEvent::Toggle {
                        node,
                        old_open,
                        new_open,
                        ..
                    } => self.0.toggle.set(Some((*node, *old_open, *new_open))),
                    _ => {}
                }
                PopoverEngine.Handle(input, event)
            }
            fn IsTopmostMenu(&self, frame: &PopupContext<'_>, submenu: u64) -> bool {
                PopoverEngine.IsTopmostMenu(frame, submenu)
            }
            fn IsInMenuChain(&self, frame: &PopupContext<'_>, submenu: u64, target: u64) -> bool {
                PopoverEngine.IsInMenuChain(frame, submenu, target)
            }
        }
        let context = crate::BrowserContext::default();
        let trace = Rc::new(Trace::default());
        let mut page = popup_page(
            &context,
            Box::new(PopupEngine::new(
                Box::new(crate::CloseWatcherEngine),
                Box::new(crate::DialogEngine),
                Box::new(Popovers(trace.clone())),
                Box::new(crate::InterestEngine),
                Box::new(crate::MenuTriangleEngine),
                Box::new(crate::DetailsToggleEngine),
                Box::new(Invokers(trace.clone())),
            )),
        );
        page.ParseDocumentSource(concat!(
            "<!doctype html><button id=opener type=button popovertarget=outer>Open</button>",
            "<button type=button id=parentBtn popovertarget=panel>",
            "<span popover id=panel><span id=within>Inside</span></span></button>",
            "<input type=button id=hideBtn popovertarget=outer popovertargetaction=HiDe>",
            "<div popover=auto id=outer><div popover=auto id=inner>Child</div>",
            "<dialog id=box>Modal</dialog></div>",
            "<style>#custom, #custom::picker(select) {appearance:base-select}</style>",
            "<select id=custom><option id=first selected>A</option>",
            "<optgroup disabled><option id=blocked>X</option></optgroup>",
            "<option id=last>B</option></select>",
            "<script>var picks = [], customMenu = document.getElementById('custom');",
            "['input','change'].forEach(function(k){customMenu.addEventListener(k,function(){picks.push(k)})});</script>"
        ))
        .unwrap();
        page.RunTask().unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let document = page.MainDocument().engines.document.Handle();
        let outer = id(&page.state, "outer");
        let inner = id(&page.state, "inner");
        let opener = id(&page.state, "opener");
        let dialog = id(&page.state, "box");
        let open = |node| {
            let owner = document.borrow();
            let d = owner.GetDocument();
            d.PopoverOpen(d.FindNodeById(node).unwrap())
        };
        let run = |page: &mut Page, script: &str| {
            let result = page.Evaluate(script, "test:popover").unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
        };
        // A blocked show must have no native fallback or registered watcher.
        trace.block.set(true);
        run(&mut page, "document.getElementById('outer').showPopover()");
        assert!(!trace.block.get());
        assert!(!open(outer));
        assert!(!page.SignalCloseWatchers());

        // The installed resolver can suppress a valid binding. A click
        // inside a nested popover must reach the resolver with its raw target.
        trace.reject_invoker.set(true);
        run(&mut page, "document.getElementById('opener').click()");
        let toggle = crate::PopoverTarget {
            node: outer,
            action: crate::PopoverTriggerAction::Toggle,
        };
        assert_eq!(trace.resolved.take(), Some((opener, Some(opener), Some(toggle))));
        assert_eq!(trace.invoke.take(), None);
        assert!(!open(outer));
        let parent = id(&page.state, "parentBtn");
        let within = id(&page.state, "within");
        run(&mut page, "document.getElementById('within').click()");
        assert_eq!(trace.resolved.take(), Some((parent, Some(within), None)));
        assert_eq!(trace.invoke.take(), None);
        assert!(!open(id(&page.state, "panel")));

        let hide = id(&page.state, "hideBtn");
        run(&mut page, "document.getElementById('hideBtn').click()");
        let hide_target = crate::PopoverTarget {
            node: outer,
            action: crate::PopoverTriggerAction::Hide,
        };
        assert_eq!(trace.resolved.take(), Some((hide, Some(hide), Some(hide_target))));
        assert_eq!(trace.invoke.take(), Some((outer, hide)));
        assert!(!open(outer));

        run(&mut page, "document.getElementById('opener').click()");
        assert_eq!(trace.invoke.take(), Some((outer, opener)));
        assert!(open(outer));
        assert_eq!(trace.toggle.get(), None);
        page.RunTask().unwrap();
        page.RunTask().unwrap();
        assert_eq!(trace.toggle.take(), Some((outer, false, true)));
        assert!(page.SignalCloseWatchers());
        assert_eq!(trace.watcher.take(), Some(outer));
        assert!(!open(outer));

        // A horizontal arrow opens a base picker even on platforms where
        // ordinary menu lists would move to the next option.
        use interaction::events::{KeyboardEvent, KeyboardEventInit};
        page.SetActive(true).unwrap();
        let select = id(&page.state, "custom");
        let picker = {
            let owner = document.borrow();
            let d = owner.GetDocument();
            let index = d.FindNodeById(select).unwrap();
            assert!(d.SelectHasBaseAppearance(index));
            let picker = d.SelectPickerElement(index).unwrap();
            assert!(
                d.SelectCachedBasePickerAppearance(index)
                    || d.ResolvedStyleFor(picker)
                        .and_then(|style| style.ComputedStyle())
                        .is_some_and(|s| d.SelectSupportsBaseAppearance(index, s.EffectiveAppearance())),
                "custom picker must resolve base-select"
            );
            d.Node(picker).Id()
        };
        // Give the native event the Window's invocation scope so the
        // nested input/change dispatch can reach JavaScript listeners.
        let dispatch = |page: &Page, event: EventRef, target| {
            let window = page.MainWindow().unwrap();
            window.WithHostRuntime(&mut |host| {
                window.interaction.WithScriptRuntime(host, |engine| {
                    engine.DispatchNativeDOMEvent(event.clone(), target, &document);
                });
            }).unwrap();
        };
        let key = |page: &Page, target, name: &str, code, shift| {
            let frame = page.state.RootInteraction().unwrap();
            let clock = frame.Query().EventClock();
            let mut init = KeyboardEventInit {
                key: name.into(),
                key_code: code,
                ..Default::default()
            };
            init.event_modifier_init.shift_key = shift;
            let event = KeyboardEvent::CreateWithInitializer(false, "keydown", &init, clock.as_ref());
            dispatch(page, EventRef::new(event), target);
        };
        let arrow = |page: &Page| key(page, select, "ArrowRight", 39, false);
        trace.block.set(true);
        arrow(&page);
        assert_eq!(trace.picker.take(), Some((picker, select)));
        assert!(!open(picker));
        arrow(&page);
        assert_eq!(trace.picker.take(), Some((picker, select)));
        assert!(open(picker));
        arrow(&page);
        assert_eq!(trace.picker.take(), None);
        assert!(page.SignalCloseWatchers());
        assert_eq!(trace.watcher.take(), Some(picker));
        assert!(!open(picker));
        run(&mut page, "if (document.getElementById('custom').selectedIndex !== 0) throw new Error('selection changed')");

        use interaction::events::{
            MenuSourceType, MouseEvent, MouseEventInit, SyntheticEventType,
        };
        let mouse = |page: &Page, node, kind: &'static str| {
            let frame = page.state.RootInteraction().unwrap();
            let clock = frame.Query().EventClock();
            let event = MouseEvent::new(
                kind,
                &MouseEventInit::default(),
                clock.Now(),
                SyntheticEventType::kRealOrIndistinguishable,
                MenuSourceType::kMouse,
                None,
                Default::default(),
            );
            dispatch(page, EventRef::new(event), node);
        };
        mouse(&page, select, "mousedown");
        assert_eq!(trace.picker.take(), Some((picker, select)));
        assert!(open(picker));
        assert!(document.borrow().GetDocument().PopoverPickerPointerdown().is_some());
        mouse(&page, opener, "mouseup");
        assert!(document.borrow().GetDocument().PopoverPickerPointerdown().is_none());
        assert!(page.SignalCloseWatchers());
        assert!(!open(picker));

        let first = id(&page.state, "first");
        let last = id(&page.state, "last");
        let blocked = id(&page.state, "blocked");
        mouse(&page, select, "mousedown");
        // Opening and releasing at the same location cannot commit a value.
        mouse(&page, last, "mouseup");
        assert!(open(picker));
        mouse(&page, blocked, "mouseup");
        assert!(open(picker));
        run(&mut page, "if (picks.length || customMenu.selectedIndex !== 0) throw new Error('early choice')");
        mouse(&page, last, "mousedown");
        assert!(open(picker));
        mouse(&page, last, "mouseup");
        assert!(!open(picker));
        run(&mut page, "if (picks.join() !== 'input,change' || customMenu.selectedIndex !== 2) throw new Error('mouse choice ' + customMenu.selectedIndex + ' ' + picks)");

        arrow(&page);
        assert!(open(picker));
        key(&page, last, "ArrowUp", 38, false);
        run(&mut page, "if (document.activeElement.id !== 'first' || customMenu.selectedIndex !== 2) throw new Error('arrow ' + document.activeElement.id)");
        key(&page, first, "End", 35, false);
        run(&mut page, "if (document.activeElement.id !== 'last') throw new Error('end')");
        key(&page, last, "Home", 36, false);
        key(&page, first, "Enter", 13, false);
        assert!(!open(picker));
        run(&mut page, "if (picks.join() !== 'input,change,input,change' || customMenu.selectedIndex !== 0) throw new Error('key choice ' + customMenu.selectedIndex + ' ' + picks)");
        arrow(&page);
        assert!(open(picker));
        key(&page, first, "Tab", 9, true);
        assert!(!open(picker));
        run(&mut page, "if (picks.length !== 4) throw new Error('tab committed')");
        assert!(!page.SignalCloseWatchers());

        // The modal is inside the outer popover but outside its child.
        // Only the child is above the dialog's nearest popover ancestor.
        run(
            &mut page,
            concat!(
                "document.getElementById('outer').showPopover();",
                "document.getElementById('inner').showPopover()"
            ),
        );
        assert!(open(outer) && open(inner));
        run(&mut page, "document.getElementById('box').showModal()");
        assert_eq!(trace.dialog.get(), Some(dialog));
        assert!(open(outer));
        assert!(!open(inner));
    });
}

#[test]
fn dialog_policy_controls_modal_commands_watcher_callbacks_and_toggle_delivery() {
    crate::test_thread::run(|| {
        use crate::{DialogEngine, DialogEvent, DialogInput, IDialogEngine, PopupEngine};
        use interaction::embedder::popup::PointerDomError;
        #[derive(Default)]
        struct Trace {
            block: Cell<bool>,
            shows: Cell<usize>,
            cancels: Cell<usize>,
            closed: Cell<usize>,
            toggles: std::cell::RefCell<Vec<(u64, bool, bool)>>,
        }
        struct Dialogs(Rc<Trace>);
        impl IDialogEngine for Dialogs {
            fn Handle(
                &self,
                input: &DialogInput<'_>,
                event: DialogEvent<'_>,
            ) -> Result<(), PointerDomError> {
                match &event {
                    DialogEvent::ShowModal(_) => {
                        self.0.shows.set(self.0.shows.get() + 1);
                        if self.0.block.take() {
                            return Ok(());
                        }
                    }
                    DialogEvent::WatcherClosed(_) => self.0.closed.set(self.0.closed.get() + 1),
                    DialogEvent::Toggle {
                        node,
                        old_open,
                        new_open,
                        ..
                    } => self
                        .0
                        .toggles
                        .borrow_mut()
                        .push((*node, *old_open, *new_open)),
                    _ => {}
                }
                DialogEngine.Handle(input, event)
            }
            fn DispatchCancel(
                &self,
                input: &DialogInput<'_>,
                node: u64,
                cancelable: bool,
            ) -> Result<bool, PointerDomError> {
                self.0.cancels.set(self.0.cancels.get() + 1);
                DialogEngine.DispatchCancel(input, node, cancelable)
            }
            fn FocusForPopover(&self, input: &DialogInput<'_>, node: u64) {
                DialogEngine.FocusForPopover(input, node)
            }
        }
        let context = crate::BrowserContext::default();
        let trace = Rc::new(Trace::default());
        let mut page = popup_page(
            &context,
            Box::new(PopupEngine::new(
                Box::new(crate::CloseWatcherEngine),
                Box::new(Dialogs(trace.clone())),
                Box::new(crate::PopoverEngine),
                Box::new(crate::InterestEngine),
                Box::new(crate::MenuTriangleEngine),
                Box::new(crate::DetailsToggleEngine),
                Box::new(crate::PopoverInvokerEngine),
            )),
        );
        page.ParseDocumentSource("<!doctype html><dialog id=box>Dialog</dialog>")
            .unwrap();
        page.RunTask().unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let document = page.MainDocument().engines.document.Handle();
        let node = id(&page.state, "box");
        let modal = || {
            let owner = document.borrow();
            let d = owner.GetDocument();
            d.DialogIsModal(d.FindNodeById(node).unwrap())
        };
        let show = |page: &mut Page| {
            let result = page
                .Evaluate("document.getElementById('box').showModal()", "test:dialog")
                .unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
        };
        trace.block.set(true);
        show(&mut page);
        assert!(!modal());
        assert!(!page.SignalCloseWatchers());
        show(&mut page);
        assert_eq!(trace.shows.get(), 2);
        assert!(modal());
        assert!(trace.toggles.borrow().is_empty());
        // Close before the opening toggle runs. Only the replacement task
        // may reach the installed engine, with the original closed state.
        assert!(page.SignalCloseWatchers());
        assert!(!modal());
        assert_eq!((trace.cancels.get(), trace.closed.get()), (1, 1));
        page.RunTask().unwrap();
        page.RunTask().unwrap();
        assert_eq!(trace.toggles.take(), [(node, false, false)]);
    });
}

#[test]
fn watcher_policy_controls_native_signals_and_script_requests_on_the_same_page() {
    crate::test_thread::run(|| {
        use crate::{CloseWatcherEngine, CloseWatcherInput, ICloseWatcherEngine, PopupEngine};
        use dom_values::popup_types::CloseWatcherId;
        use interaction::{
            close_watcher::NativeCloseWatcher,
            embedder::popup::PointerDomError,
            events::{EventTarget, KeyboardEventRef},
        };
        #[derive(Default)]
        struct Trace {
            signals: Cell<usize>,
            registered: std::cell::RefCell<Vec<CloseWatcherId>>,
            requested: Cell<Option<CloseWatcherId>>,
            destroyed: Cell<Option<CloseWatcherId>>,
        }
        struct Watchers(Rc<Trace>);
        impl ICloseWatcherEngine<PointerDomError> for Watchers {
            fn CreateScript(
                &self,
                input: &CloseWatcherInput<'_, PointerDomError>,
                host_id: u64,
                target: Rc<EventTarget>,
                aborted: bool,
            ) -> Option<Rc<NativeCloseWatcher>> {
                CloseWatcherEngine.CreateScript(input, host_id, target, aborted)
            }
            fn Register(
                &self,
                input: &CloseWatcherInput<'_, PointerDomError>,
                watcher: CloseWatcherId,
            ) {
                self.0.registered.borrow_mut().push(watcher);
                CloseWatcherEngine.Register(input, watcher)
            }
            fn SetEnabled(
                &self,
                input: &CloseWatcherInput<'_, PointerDomError>,
                watcher: CloseWatcherId,
                enabled: bool,
            ) {
                CloseWatcherEngine.SetEnabled(input, watcher, enabled)
            }
            fn SetHadUserInteraction(
                &self,
                input: &CloseWatcherInput<'_, PointerDomError>,
                active: bool,
            ) {
                CloseWatcherEngine.SetHadUserInteraction(input, active)
            }
            fn HandleEscape(
                &self,
                input: &CloseWatcherInput<'_, PointerDomError>,
                event: &KeyboardEventRef,
            ) -> Result<(), PointerDomError> {
                CloseWatcherEngine.HandleEscape(input, event)
            }
            fn Signal(
                &self,
                input: &CloseWatcherInput<'_, PointerDomError>,
            ) -> Result<(), PointerDomError> {
                let n = self.0.signals.get();
                self.0.signals.set(n + 1);
                if n == 0 {
                    return Ok(());
                }
                CloseWatcherEngine.Signal(input)
            }
            fn RequestClose(
                &self,
                input: &CloseWatcherInput<'_, PointerDomError>,
                watcher: CloseWatcherId,
            ) -> Result<bool, PointerDomError> {
                self.0.requested.set(Some(watcher));
                CloseWatcherEngine.RequestClose(input, watcher)
            }
            fn Close(
                &self,
                input: &CloseWatcherInput<'_, PointerDomError>,
                watcher: CloseWatcherId,
            ) -> Result<(), PointerDomError> {
                CloseWatcherEngine.Close(input, watcher)
            }
            fn Destroy(
                &self,
                input: &CloseWatcherInput<'_, PointerDomError>,
                watcher: CloseWatcherId,
            ) {
                self.0.destroyed.set(Some(watcher));
                CloseWatcherEngine.Destroy(input, watcher)
            }
        }

        let context = crate::BrowserContext::default();
        let trace = Rc::new(Trace::default());
        let mut page = popup_page(
            &context,
            Box::new(PopupEngine::new(
                Box::new(Watchers(trace.clone())),
                Box::new(crate::DialogEngine),
                Box::new(crate::PopoverEngine),
                Box::new(crate::InterestEngine),
                Box::new(crate::MenuTriangleEngine),
                Box::new(crate::DetailsToggleEngine),
                Box::new(crate::PopoverInvokerEngine),
            )),
        );
        page.ParseDocumentSource(
            "<!doctype html><div id=card popover=auto>Options</div><dialog id=box>Dialog</dialog>",
        )
        .unwrap();
        page.RunTask().unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let run = |page: &mut Page, script: &str| {
            let result = page.Evaluate(script, "test:watchers").unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
        };
        let document = page.MainDocument().engines.document.Handle();
        let card = id(&page.state, "card");
        let is_open = || {
            let owner = document.borrow();
            let d = owner.GetDocument();
            d.PopoverOpen(d.FindNodeById(card).unwrap())
        };
        run(&mut page, "document.getElementById('card').showPopover()");
        assert!(is_open());
        assert_eq!(trace.registered.borrow().len(), 1);
        // A direct fallback to the built-in stack would close on the first signal.
        assert!(page.SignalCloseWatchers());
        assert_eq!(trace.signals.get(), 1);
        assert!(is_open());
        assert!(page.SignalCloseWatchers());
        assert_eq!(trace.signals.get(), 2);
        assert!(!is_open());
        assert!(!page.SignalCloseWatchers());

        run(&mut page, "document.getElementById('box').showModal()");
        let dialog = id(&page.state, "box");
        let modal = || {
            let owner = document.borrow();
            let d = owner.GetDocument();
            d.DialogIsModal(d.FindNodeById(dialog).unwrap())
        };
        assert!(modal());
        assert_eq!(trace.registered.borrow().len(), 2);
        assert!(page.SignalCloseWatchers());
        assert!(!modal());
        assert_eq!(trace.signals.get(), 3);

        // A cancel listener can synchronously request another close on
        // the same watcher. The nested request must not dispatch again.
        run(
            &mut page,
            r#"
            const observer = new CloseWatcher();
            let cancels = 0;
            let closes = 0;
            observer.addEventListener('cancel', event => {
                if (++cancels === 1) { observer.requestClose(); event.preventDefault(); }
            });
            observer.addEventListener('close', () => ++closes);
            observer.requestClose();
            if (cancels !== 1 || closes !== 0) throw new Error('nested cancellation');
            observer.requestClose();
            if (cancels !== 2 || closes !== 1) throw new Error('retry after cancel');
        "#,
        );
        assert!(trace.requested.get().is_some());
        assert!(!page.SignalCloseWatchers());
    });
}

#[test]
fn popup_policy_controls_script_mutations_and_queued_toggle_delivery() {
    crate::test_thread::run(|| {
        use crate::{IPopupEngine, PopupContext, PopupEngine, PopupInput};
        use dom::dom_mutation::{DOMMutation, DOMMutationType};
        use dom_values::popup_types::CloseWatcherId;
        use interaction::{
            close_watcher::NativeCloseWatcher,
            embedder::popup::PointerDomError,
            events::{EventTarget, TimeTicks},
            mutation::PopupTask,
        };

        #[derive(Default)]
        struct Trace {
            block: Cell<bool>,
            attempts: Cell<usize>,
            drains: Cell<usize>,
            toggles: std::cell::RefCell<Vec<(u64, bool, bool)>>,
            created: Cell<Option<CloseWatcherId>>,
            invoked: Cell<Option<CloseWatcherId>>,
            destroyed: Cell<Option<CloseWatcherId>>,
        }
        struct Popups(Rc<Trace>, PopupEngine);
        impl IPopupEngine for Popups {
            fn HandleInput(
                &self,
                popup: &PopupContext<'_>,
                input: PopupInput<'_>,
            ) -> Result<(), PointerDomError> {
                match &input {
                    PopupInput::InvokeScriptCloseWatcher { watcher, .. } => self.0.invoked.set(Some(*watcher)),
                    PopupInput::DestroyScriptCloseWatcher(watcher) => self.0.destroyed.set(Some(*watcher)),
                    _ => {}
                }
                self.1.HandleInput(popup, input)
            }
            fn ApplyMutation(
                &self,
                popup: &PopupContext<'_>,
                mutation: &DOMMutation,
            ) -> Result<bool, PointerDomError> {
                if mutation.mutation_type == DOMMutationType::kSetPopoverOpen {
                    self.0.attempts.set(self.0.attempts.get() + 1);
                    if self.0.block.replace(false) {
                        return Ok(true);
                    }
                }
                self.1.ApplyMutation(popup, mutation)
            }
            fn Drain(&self, popup: &PopupContext<'_>) -> Result<(), PointerDomError> {
                self.0.drains.set(self.0.drains.get() + 1);
                self.1.Drain(popup)
            }
            fn RunTask(
                &self,
                popup: &PopupContext<'_>,
                task: PopupTask,
            ) -> Result<(), PointerDomError> {
                if let PopupTask::Toggle {
                    node,
                    old_open,
                    new_open,
                    dialog: false,
                    ..
                } = task
                {
                    self.0.toggles.borrow_mut().push((node, old_open, new_open));
                }
                self.1.RunTask(popup, task)
            }
            fn RecordUserInteraction(&self, popup: &PopupContext<'_>, now: TimeTicks) {
                self.1.RecordUserInteraction(popup, now)
            }
            fn CreateScriptCloseWatcher(
                &self,
                popup: &PopupContext<'_>,
                host_id: u64,
                target: Rc<EventTarget>,
                aborted: bool,
            ) -> Result<Rc<NativeCloseWatcher>, PointerDomError> {
                let owner = self.1.CreateScriptCloseWatcher(popup, host_id, target, aborted)?;
                self.0.created.set(Some(owner.watcher));
                Ok(owner)
            }
            fn SignalCloseWatchers(&self, popup: &PopupContext<'_>) -> Result<(), PointerDomError> {
                self.1.SignalCloseWatchers(popup)
            }
        }
        let context = crate::BrowserContext::default();
        let trace = Rc::new(Trace::default());
        let mut page = popup_page(
            &context,
            Box::new(Popups(trace.clone(), PopupEngine::default())),
        );
        page.ParseDocumentSource("<!doctype html><div id=card popover=manual>Options</div>")
            .unwrap();
        page.RunTask().unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let card = id(&page.state, "card");
        let document = page.MainDocument().engines.document.Handle();
        let open = || {
            let owner = document.borrow();
            let d = owner.GetDocument();
            d.PopoverOpen(d.FindNodeById(card).unwrap())
        };
        // Suppress the first show. Any concrete fallback would open the card.
        trace.block.set(true);
        let initial = page
            .Evaluate(
                "document.getElementById('card').showPopover()",
                "test:blocked",
            )
            .unwrap();
        assert!(initial.Succeeded(), "{:?}", initial.exception);
        assert_eq!(trace.attempts.get(), 1);
        assert!(!open());
        trace.drains.set(0);
        // Direct commands have no attribute queue to drain. Change the
        // popover type on the live element to exercise the attribute hook.
        let result = page.Evaluate(
            concat!(
                "let card = document.getElementById('card');",
                "card.setAttribute('popover', 'auto');",
                "card.showPopover();card.hidePopover();card.showPopover()"
            ),
            "test:toggle",
        ).unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert!(open());
        assert_eq!(trace.attempts.get(), 4);
        assert!(trace.drains.get() > 0);
        assert!(trace.toggles.borrow().is_empty());
        page.RunTask().unwrap();
        page.RunTask().unwrap();
        // The two superseded task handles must never reach the policy.
        assert_eq!(trace.toggles.take(), [(card, false, true)]);

        // A direct close and an abort must reach the same Page instance.
        let closed = page.Evaluate("new CloseWatcher().close()", "test:close").unwrap();
        assert!(closed.Succeeded(), "{:?}", closed.exception);
        let first = trace.created.take().expect("first watcher");
        assert_eq!(trace.invoked.take(), Some(first));
        let aborted = page.Evaluate(
            concat!(
                "const controller = new AbortController();",
                "const watcher = new CloseWatcher({signal: controller.signal});",
                "controller.abort()"
            ),
            "test:abort",
        ).unwrap();
        assert!(aborted.Succeeded(), "{:?}", aborted.exception);
        let second = trace.created.take().expect("second watcher");
        assert_ne!(first, second);
        assert_eq!(trace.destroyed.take(), Some(second));
    });
}

#[test]
fn picker_policy_routes_click_script_chooser_replies_and_directory_results() {
    crate::test_thread::run(|| {
        use crate::picker::*;
        use interaction::input_events::{
            InputEvent, MouseButton, MouseEvent, MouseEventType, Offset,
        };
        use std::sync::Arc;

        #[derive(Default)]
        struct Host {
            file: RefCell<Option<RunFileChooserRequest>>,
            color: RefCell<Option<RunColorChooserRequest>>,
        }
        impl WebLocalFrameClient for Host {}
        impl WebViewClient for Host {
            fn DidEventHandlerChromeEffect(&mut self, _: EventHandlerChromeEffect) {}
            fn RunFileChooser(&self, request: RunFileChooserRequest) -> bool {
                assert!(self.file.replace(Some(request)).is_none());
                true
            }
            fn RunColorChooser(&self, request: RunColorChooserRequest) -> bool {
                assert!(self.color.replace(Some(request)).is_none());
                true
            }
        }
        struct Reader;
        impl NativeFileReader for Reader {
            fn ContentType(&self, _: &str) -> Result<String, NativeFileError> {
                Ok("text/plain".into())
            }
            fn Read(
                &self,
                _: String,
                _: Option<fileapi::NativeFileMetadata>,
                _: fileapi::native_file::NativeFileReadCompletion,
            ) {
                panic!("choosing a file must keep its backing lazy")
            }
        }
        type Calls = Rc<RefCell<Vec<&'static str>>>;
        struct Pickers {
            children: PickerEngine,
            calls: Calls,
            reject_paths: Cell<bool>,
        }
        impl IPickerEngine for Pickers {
            fn HandleDOMActivateEvent(
                &self,
                activation: &dyn IPickerActivation,
                target: PickerTarget<'_>,
            ) -> bool {
                let opened = self.children.HandleDOMActivateEvent(activation, target);
                if opened {
                    self.calls.borrow_mut().push("activated");
                }
                opened
            }
            fn OpenPopupView(&self, target: PickerTarget<'_>) {
                self.calls.borrow_mut().push("script");
                self.children.OpenPopupView(target);
            }
            fn Complete(&self, reply: PickerReply<'_>) {
                let kind = match &reply {
                    PickerReply::Files { connected: false, .. } if self.reject_paths.take() => {
                        self.calls.borrow_mut().push("rejected paths");
                        return;
                    }
                    PickerReply::Files { .. } => "file reply",
                    PickerReply::Directory { .. } => "directory reply",
                    PickerReply::Color { .. } => "color reply",
                };
                self.calls.borrow_mut().push(kind);
                self.children.Complete(reply);
            }
            fn ReceiveDroppedFiles(
                &self,
                input: &dyn IFileSelection,
                files: &[Arc<File>],
            ) -> Result<bool, &'static str> {
                self.calls.borrow_mut().push("file drop");
                self.children.ReceiveDroppedFiles(input, files)
            }
        }
        struct Files(Calls);
        impl IFilePickerEngine for Files {
            fn OpenPopupView(&self, input: &dyn IFilePickerInput) {
                self.0.borrow_mut().push("file");
                FilePickerEngine.OpenPopupView(input);
            }
            fn FilesChosen(
                &self,
                input: &dyn IFileSelection,
                result: Option<FileChooserResult>,
                reader: Option<&Arc<dyn NativeFileReader>>,
                connected: bool,
            ) {
                self.0
                    .borrow_mut()
                    .push(if connected { "chosen" } else { "paths" });
                FilePickerEngine.FilesChosen(input, result, reader, connected);
            }
            fn DirectoryFilesChosen(
                &self,
                input: &dyn IFileSelection,
                files: Result<Vec<Arc<File>>, NativeFileError>,
            ) {
                self.0.borrow_mut().push("directory");
                FilePickerEngine.DirectoryFilesChosen(input, files);
            }
            fn ReceiveDroppedFiles(
                &self,
                input: &dyn IFileSelection,
                files: &[Arc<File>],
            ) -> Result<bool, &'static str> {
                self.0.borrow_mut().push("drop");
                FilePickerEngine.ReceiveDroppedFiles(input, files)
            }
        }
        struct Colors(Calls);
        impl IColorPickerEngine for Colors {
            fn OpenPopupView(&self, input: &dyn IColorPickerInput) {
                self.0.borrow_mut().push("color");
                ColorPickerEngine.OpenPopupView(input);
            }
            fn Reply(&self, input: &dyn IColorPickerInput, reply: ColorChooserReply) {
                let reply = match reply {
                    ColorChooserReply::DidChooseColor(_) => {
                        self.0.borrow_mut().push("picked");
                        ColorChooserReply::DidChooseColor(0xff123456)
                    }
                    ColorChooserReply::DidEndChooser => {
                        self.0.borrow_mut().push("closed");
                        reply
                    }
                };
                ColorPickerEngine.Reply(input, reply);
            }
        }
        let host = Rc::new(RefCell::new(Host::default()));
        let calls = Calls::default();
        let context = crate::BrowserContext::default();
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        config.client = Some(host.clone());
        config.scripts = ScriptConfig::Enabled;
        config.rendering.interaction = Some(
            InteractionComponents {
                default_actions: Some(Rc::new(crate::DefaultActionEngine::new(
                    Box::new(crate::ActivationEngine::default()),
                    Box::new(crate::FormValidationEngine),
                    Box::new(crate::FormSubmissionEngine),
                    Box::new(crate::FormDataEngine),
                    Box::new(crate::FormResetEngine),
                    Box::new(crate::FormHistoryEngine),
                    Box::new(crate::TemporalInputEngine),
                    Box::new(crate::SpinButtonEngine),
                    Box::new(crate::RangeInputEngine),
                    Box::new(crate::KeyboardDefaultEngine),
                    Box::new(crate::AnchorEngine),
                    Box::new(Pickers {
                        children: PickerEngine::new(
                            Box::new(Files(calls.clone())),
                            Box::new(Colors(calls.clone())),
                        ),
                        calls: calls.clone(),
                        reject_paths: Cell::new(true),
                    }),
                    Box::new(crate::PopupEngine::default()),
                    Box::new(crate::SelectControlEngine::default()),
                    Box::new(crate::ValidationMessageEngine::default()),
                ))),
                ..Default::default()
            }
            .into(),
        );
        let mut page = Page::new(config).unwrap();
        crate::test_thread::InstallInteractionTextSettings(&mut page);
        page.SetSystemCursorSize(0., 0.).unwrap();
        page.SetNativeFileReader(Arc::new(Reader));
        page.ParseDocumentSource(concat!(
            "<!doctype html><body style='margin:0'>",
            "<input id=f type=file multiple accept='.TXT, text/plain, invalid' style='display:block;width:280px;height:40px'>",
            "<button id=b style='display:block;width:200px;height:40px'>Choose</button>",
            "<input id=c type=color value='#abcdef' list=colors>",
            "<datalist id=colors><option value='#00ffaa' label='A'><option disabled value='#ffffff'></datalist>",
            "<input id=d type=file webkitdirectory><input id=x type=file webkitdirectory disabled>",
            "<script>document.getElementById('b').onclick = function(){document.getElementById('c').showPicker()};",
            "document.getElementById('f').click();</script>"
        )).unwrap();
        page.RunTask().unwrap();
        page.PaintInto(
            320,
            200,
            1.,
            &mut vec![0; 320 * 200],
            PixelFormat::Rgba8888,
            320,
        )
        .unwrap();
        page.SetActive(true).unwrap();
        let [f, c, d, x] = ["f", "c", "d", "x"].map(|name| id(&page.state, name));
        let click = |page: &mut Page, y| {
            for kind in [MouseEventType::kDown, MouseEventType::kUp] {
                page.Dispatch(&InputEvent::Mouse(MouseEvent {
                    r#type: kind,
                    position: Offset { x: 16., y },
                    button: MouseButton::kPrimary,
                    buttons: if kind == MouseEventType::kDown {
                        MouseButton::kPrimary.ButtonsMask()
                    } else {
                        0
                    },
                    click_count: 1,
                    ..Default::default()
                }))
                .unwrap();
            }
            assert!(!page
                .state
                .RootInteraction()
                .unwrap()
                .Query()
                .HasTransientUserActivation());
        };
        assert!(calls.borrow().is_empty());
        click(&mut page, 16.);
        let request = host.borrow().file.take().unwrap();
        assert_eq!(request.input, f);
        assert_eq!(request.params.accept_types, ["text/plain", ".txt"]);
        let completion = FileChooserCompletion {
            request_id: request.request_id,
            result: Some(FileChooserResult {
                files: vec![NativeFileInfo {
                    file_path: "/folder/item.txt".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }),
        };
        page.FileChooserCompleted(completion.clone()).unwrap();
        page.FileChooserCompleted(completion).unwrap();
        let file = |page: &Page, node| {
            let doc = page.Document();
            let tree = doc.GetDocument();
            tree.InputFiles(tree.FindNodeById(node).unwrap())
                .unwrap()
                .item(0)
                .unwrap()
        };
        let selected = file(&page, f);
        assert_eq!(selected.name(), "item.txt");
        for node in [x, d] {
            page.RootFrameTurn(InteractionMutation::DirectoryFilesChosen {
                node,
                files: Ok(vec![selected.clone()]),
            })
            .unwrap();
        }
        assert!(Arc::ptr_eq(&selected, &file(&page, d)));
        // A parent veto must leave the original File object installed.
        page.SetFileInputFiles(None, f, vec!["/folder/rejected.txt".into()])
            .unwrap();
        assert!(Arc::ptr_eq(&selected, &file(&page, f)));
        page.SetFileInputFiles(None, f, vec!["/folder/next.txt".into()])
            .unwrap();
        assert_eq!(file(&page, f).name(), "next.txt");
        use interaction::mutation::{DragOperation, DragTargetAction};
        let source_operations = DragOperation::Copy as u32;
        let mut data = text_drag_data();
        let payload = Arc::get_mut(&mut data).unwrap();
        payload.strings.clear();
        payload.file_items.push(selected.clone());
        let mut drag = |action| {
            page.TargetSystemDrag(
                action,
                (16., 16.),
                Some((16., 16.)),
                0,
                std::time::Instant::now(),
            )
            .unwrap()
        };
        drag(DragTargetAction::Enter { data, source_operations });
        let over = drag(DragTargetAction::Update { source_operations });
        assert_eq!(over.operation, DragOperation::Copy);
        drag(DragTargetAction::Drop { operation: over.operation });
        assert!(Arc::ptr_eq(&selected, &file(&page, f)));
        click(&mut page, 56.);
        let request = host.borrow().color.take().unwrap();
        assert_eq!(request.input, c);
        assert_eq!(request.color, 0xffabcdef);
        assert_eq!(request.suggestions.len(), 1);
        assert_eq!(request.suggestions[0].color, 0xff00ffaa);
        let color = |page: &Page| {
            let doc = page.Document();
            let tree = doc.GetDocument();
            let index = tree.FindNodeById(c).unwrap();
            (
                tree.ControlValue(index),
                tree.ColorInputHasOpenedPopup(index),
            )
        };
        assert_eq!(color(&page), ("#abcdef".into(), true));
        for reply in [
            ColorChooserReply::DidChooseColor(0xff000000),
            ColorChooserReply::DidEndChooser,
            ColorChooserReply::DidEndChooser,
        ] {
            page.ColorChooserReplied(ColorChooserCompletion {
                chooser_id: request.chooser_id,
                reply,
            })
            .unwrap();
        }
        assert_eq!(color(&page), ("#123456".into(), false));
        assert_eq!(
            &*calls.borrow(),
            &[
                "file",
                "activated",
                "file reply",
                "chosen",
                "directory reply",
                "directory",
                "rejected paths",
                "file reply",
                "paths",
                "file drop",
                "drop",
                "script",
                "color",
                "color reply",
                "picked",
                "color reply",
                "closed"
            ]
        );
    });
}

#[test]
fn anchor_policy_routes_activation_delayed_clicks_and_pending_targets() {
    crate::test_thread::run(|| {
        use crate::{AnchorEngine, AnchorInput, IAnchorEngine};
        use interaction::embedder::navigation::{
            html_anchor_element::{
                AnchorFrame, AnchorNavigationLookup, AnchorNavigationPending,
                AnchorNavigationTarget, IAnchorNavigationClient,
            },
            DownloadNavigateEventParams, FrameLoadRequest, FrameLoadRequestEnvironment,
            NavigateDispatchResult, NavigationEventModifiers, NavigationPolicy, ReferrerPolicy,
            ResourceRequest, ScriptInvocation,
        };
        use interaction::events::{
            KeyboardEvent, KeyboardEventInit, MenuSourceType, PointerEvent, PointerEventInit,
            SyntheticEventType, TimeTicks,
        };
        use std::cell::RefCell;

        type Resume = Box<dyn FnOnce(Option<Rc<dyn AnchorNavigationTarget>>)>;
        #[derive(Default)]
        struct Pending(RefCell<Option<Resume>>);
        impl AnchorNavigationPending for Pending {
            fn Resume(&self, run: Resume) {
                assert!(self.0.replace(Some(run)).is_none());
            }
        }
        #[derive(Default)]
        struct Trace {
            pending: Rc<Pending>,
            delayed: RefCell<Option<Box<dyn FnOnce()>>>,
            targets: RefCell<Vec<String>>,
            keys: Cell<usize>,
            clicks: Cell<usize>,
        }
        impl IAnchorNavigationClient for Trace {
            fn FindOrCreateFrameForNavigation(
                &self,
                request: &Rc<FrameLoadRequest>,
                target: &str,
            ) -> AnchorNavigationLookup {
                assert!(request.anchor_click.get());
                assert!(request.source_element.borrow().is_some());
                self.targets.borrow_mut().push(target.to_owned());
                AnchorNavigationLookup::Pending(self.pending.clone())
            }
            fn InitiatorStateToken(&self) -> [u64; 2] {
                [1, 2]
            }
            fn DownloadURL(&self, _: Rc<ResourceRequest>) {
                unreachable!()
            }
            fn FetchLinkAuditPing(&self, _: Option<&dyn ScriptInvocation>, _: Rc<ResourceRequest>) {
                unreachable!()
            }
            fn DispatchNavigateEvent(
                &self,
                _: &dyn ScriptInvocation,
                _: DownloadNavigateEventParams,
            ) -> NavigateDispatchResult {
                unreachable!()
            }
            fn InformAboutCanceledNavigationDropped(&self, _: &dyn ScriptInvocation) {
                unreachable!()
            }
        }
        struct Frame(Rc<Trace>);
        impl FrameLoadRequestEnvironment for Frame {
            fn Now(&self) -> TimeTicks {
                TimeTicks::new()
            }
            fn CurrentInputStartTime(&self) -> Option<TimeTicks> {
                None
            }
            fn DocumentReferrerPolicy(&self) -> ReferrerPolicy {
                ReferrerPolicy::Default
            }
            fn HasTransientUserActivation(&self) -> bool {
                false
            }
            fn ReportPartitioningBlobURLIssue(&self, _: &str) {
                unreachable!()
            }
        }
        impl AnchorFrame for Frame {
            fn Client(&self) -> Rc<dyn IAnchorNavigationClient> {
                self.0.clone()
            }
            fn CurrentInputNavigationModifiers(&self) -> Option<NavigationEventModifiers> {
                Some(NavigationEventModifiers {
                    alt: true,
                    ..Default::default()
                })
            }
            fn PostDelayedNavigationTask(&self, task: Box<dyn FnOnce()>) {
                assert!(self.0.delayed.replace(Some(task)).is_none());
            }
        }
        #[derive(Default)]
        struct Target(RefCell<Vec<(String, NavigationPolicy)>>);
        impl AnchorNavigationTarget for Target {
            fn IsCurrentFrame(&self) -> bool {
                true
            }
            fn NavigateStandard(&self, request: Rc<FrameLoadRequest>) {
                self.0.borrow_mut().push((
                    request.resource.Read(|r| r.url.clone()),
                    request.navigation_policy.get(),
                ));
            }
        }
        struct Links(Rc<dyn AnchorFrame>, Rc<Trace>);
        impl IAnchorEngine for Links {
            fn HasActivationBehavior(&self, d: &dom::Document, index: usize) -> bool {
                d.Node(index).FindAttribute("data-skip").is_none()
                    && AnchorEngine.HasActivationBehavior(d, index)
            }
            fn HandleDefaultEvent(&self, input: &AnchorInput<'_>) {
                match input.event.borrow().BaseEvent().r#type() {
                    "keydown" => self.1.keys.set(self.1.keys.get() + 1),
                    "click" => self.1.clicks.set(self.1.clicks.get() + 1),
                    _ => {}
                }
                AnchorEngine.HandleDefaultEvent(&AnchorInput {
                    frame: &self.0,
                    ..*input
                });
            }
        }
        let trace = Rc::new(Trace::default());
        let target = Rc::new(Target::default());
        let context = crate::BrowserContext::default();
        let mut page = actions_page(
            &context,
            Box::new(crate::FormDataEngine),
            Box::new(crate::FormResetEngine),
            Box::new(crate::FormHistoryEngine),
            Box::new(crate::TemporalInputEngine),
            Box::new(crate::SpinButtonEngine),
            Box::new(Links(Rc::new(Frame(trace.clone())), trace.clone())),
            Box::new(crate::PopupEngine::default()),
        );
        page.ParseDocumentSource(concat!(
            "<!doctype html><a id=link href=' https://example.invalid/key ' target=first>link</a>",
            "<a id=skip href='https://example.invalid/skip' data-skip>skip</a>",
            "<map><area id=area href='https://example.invalid/area' target=second></map>",
        ))
        .unwrap();
        page.RunTask().unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let link = id(&page.state, "link");
        let area = id(&page.state, "area");
        let skip = id(&page.state, "skip");
        let frame = page.state.RootInteraction().unwrap();
        let document = page.MainDocument().engines.document.Handle();
        let clock = frame.Query().EventClock();
        let click = |node, alt| {
            let mut init = PointerEventInit::default();
            init.pointer_id = Some(1);
            init.pointer_type = Some("mouse".into());
            init.mouse_event_init.event_modifier_init.alt_key = alt;
            let event = PointerEvent::Create(
                "click",
                &init,
                clock.as_ref(),
                SyntheticEventType::kRealOrIndistinguishable,
                MenuSourceType::kMouse,
                false,
                Default::default(),
            );
            frame.DispatchNativeDOMEvent(EventRef::new(event), node, &document);
        };
        click(skip, false);
        assert_eq!(trace.clicks.get(), 0);
        frame.FocusElementFromScript(&document, link, true);
        let key = KeyboardEvent::CreateWithInitializer(
            false,
            "keydown",
            &KeyboardEventInit {
                key: "Enter".into(),
                key_code: 13,
                ..Default::default()
            },
            clock.as_ref(),
        );
        frame.DispatchNativeDOMEvent(EventRef::new(key), link, &document);
        assert_eq!(trace.keys.get(), 1);
        assert_eq!(trace.clicks.get(), 1);
        assert_eq!(&*trace.targets.borrow(), &["first"]);
        assert!(target.0.borrow().is_empty());
        let resume = trace.pending.0.take().unwrap();
        resume(Some(target.clone()));
        assert_eq!(
            &*target.0.borrow(),
            &[(
                "https://example.invalid/key".to_owned(),
                NavigationPolicy::kNavigationPolicyCurrentTab
            )]
        );
        click(area, true);
        assert_eq!(trace.clicks.get(), 2);
        assert_eq!(trace.targets.borrow().len(), 1);
        let delayed = trace.delayed.take().unwrap();
        delayed();
        assert_eq!(&*trace.targets.borrow(), &["first", "second"]);
        let resume = trace.pending.0.take().unwrap();
        resume(Some(target.clone()));
        assert_eq!(
            target.0.borrow()[1],
            (
                "https://example.invalid/area".to_owned(),
                NavigationPolicy::kNavigationPolicyDownload
            )
        );
        // A pending target declined by the embedder never navigates.
        click(link, false);
        let deny = trace.pending.0.take().unwrap();
        deny(None);
        assert_eq!(target.0.borrow().len(), 2);

        // The embedding may answer after the source frame has gone.
        click(link, false);
        let late = trace.pending.0.take().unwrap();
        click(area, true);
        let late_click = trace.delayed.take().unwrap();
        let lookups = trace.targets.borrow().len();
        drop(frame);
        drop(document);
        drop(page);
        late(Some(target.clone()));
        late_click();
        assert_eq!(target.0.borrow().len(), 2);
        assert_eq!(trace.targets.borrow().len(), lookups);
    });
}

#[test]
fn range_and_keyboard_defaults_share_one_turn_without_double_handling() {
    use interaction::input_events::{InputEvent, KeyEvent};

    #[derive(Default)]
    struct Calls {
        range: Cell<usize>,
        keyboard: Cell<usize>,
    }
    struct Keys(Rc<Calls>);
    impl crate::IRangeInputEngine for Keys {
        fn HandleKey(&self, input: &crate::RangeInput<'_>) -> crate::RangeKeyResult {
            self.0.range.set(self.0.range.get() + 1);
            crate::RangeInputEngine.HandleKey(input)
        }
    }
    impl crate::IKeyboardDefaultEngine for Keys {
        fn HandleKey(&self, input: &crate::KeyboardDefaultInput<'_>) {
            if input.event.borrow().r#type() == "keydown" {
                self.0.keyboard.set(self.0.keyboard.get() + 1);
            }
            crate::KeyboardDefaultEngine.HandleKey(input);
        }
    }

    crate::test_thread::run(|| {
        let calls = Rc::new(Calls::default());
        let context = crate::BrowserContext::default();
        let mut config = PageConfig::new(
            &context, 320., 200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        config.scripts = ScriptConfig::Enabled;
        config.rendering.interaction = Some(InteractionComponents {
            default_actions: Some(Rc::new(crate::DefaultActionEngine::new(
                Box::new(crate::ActivationEngine::default()),
                Box::new(crate::FormValidationEngine),
                Box::new(crate::FormSubmissionEngine),
                Box::new(crate::FormDataEngine),
                Box::new(crate::FormResetEngine),
                Box::new(crate::FormHistoryEngine),
                Box::new(crate::TemporalInputEngine),
                Box::new(crate::SpinButtonEngine),
                Box::new(Keys(calls.clone())),
                Box::new(Keys(calls.clone())),
                Box::new(crate::AnchorEngine),
                Box::new(crate::PickerEngine::default()),
                Box::new(crate::PopupEngine::default()),
                Box::new(crate::SelectControlEngine::default()),
                Box::new(crate::ValidationMessageEngine::default()),
            ))),
            ..Default::default()
        }.into());
        let mut page = Page::new(config).unwrap();
        page.ParseDocumentSource(concat!(
            "<!doctype html><input type=range id=level min=0 max=200 step=any value=198>",
            "<input id=field>",
        )).unwrap();
        page.RunTask().unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        page.SetActive(true).unwrap();
        editor_commands::eval(&mut page, r#"
            window.slider = document.getElementById('level');
            window.changes = [];
            slider.addEventListener('input', () => changes.push('input:' + slider.value));
            slider.addEventListener('change', () => changes.push('change:' + slider.value));
            slider.focus();
        "#);
        let press = |page: &mut Page, key: &str, key_code| {
            page.Dispatch(&InputEvent::Key(KeyEvent {
                key: key.into(), code: key.into(), key_code, ..Default::default()
            })).unwrap();
        };
        press(&mut page, "ArrowRight", 39);
        press(&mut page, "ArrowRight", 39);
        assert_eq!(calls.range.get(), 2);
        assert_eq!(calls.keyboard.get(), 0, "a clamped key cannot scroll the page");
        editor_commands::eval(&mut page, r#"
            if (changes.join() !== 'input:200,change:200') throw Error(changes.join());
        "#);
        press(&mut page, "PageDown", 34);
        editor_commands::eval(&mut page, r#"
            if (slider.value !== '180') throw Error(slider.value);
        "#);
        press(&mut page, "Escape", 27);
        assert_eq!(calls.range.get(), 4);
        assert_eq!(calls.keyboard.get(), 1, "unclaimed key reaches the Node default");
        editor_commands::eval(&mut page, "document.getElementById('field').focus()");
        press(&mut page, "Escape", 27);
        assert_eq!(calls.keyboard.get(), 2, "text-field early dispatch runs exactly once");
    });
}

#[test]
fn spin_button_policy_routes_owner_mouse_and_scheduled_repeat_through_one_engine() {
    crate::test_thread::run(|| {
        use crate::{
            ISpinButtonEngine, SpinButtonEngine, SpinButtonEvent, SpinButtonInput, SpinButtonMouse,
            SpinButtonTimer,
        };
        use interaction::events::{
            KeyboardEvent, KeyboardEventInit, MouseEvent, WheelEvent, WheelEventInit,
        };
        use std::time::{Duration, Instant};

        #[derive(Default)]
        struct Calls {
            key: Cell<bool>,
            down: Cell<Option<u64>>,
            up: Cell<Option<u64>>,
            wheel: Cell<Option<i32>>,
            repeats: Cell<usize>,
        }
        struct Spin(Rc<Calls>);
        impl ISpinButtonEngine for Spin {
            fn HandleMouse(
                &self,
                input: &SpinButtonInput<'_>,
                spin: u64,
                kind: SpinButtonMouse,
                button: i16,
                absolute: gfx::PointF,
            ) -> bool {
                match kind {
                    SpinButtonMouse::Down => self.0.down.set(Some(spin)),
                    SpinButtonMouse::Up => self.0.up.set(Some(spin)),
                    SpinButtonMouse::Move => {}
                }
                SpinButtonEngine.HandleMouse(input, spin, kind, button, absolute)
            }
            fn HandleOwnerEvent(
                &self,
                input: &SpinButtonInput<'_>,
                node: u64,
                event: SpinButtonEvent<'_>,
            ) -> bool {
                let event = match event {
                    SpinButtonEvent::Keydown {
                        key: "ArrowUp",
                        alt,
                    } => {
                        self.0.key.set(true);
                        SpinButtonEvent::Keydown {
                            key: "ArrowDown",
                            alt,
                        }
                    }
                    SpinButtonEvent::Wheel(delta) => {
                        self.0.wheel.set(Some(delta));
                        SpinButtonEvent::Wheel(delta)
                    }
                    other => other,
                };
                SpinButtonEngine.HandleOwnerEvent(input, node, event)
            }
            fn RepeatingTimerFired(
                &self,
                input: &SpinButtonInput<'_>,
                spin: u64,
                task: SpinButtonTimer,
            ) {
                assert_eq!(Some(spin), self.0.down.get());
                self.0.repeats.set(self.0.repeats.get() + 1);
                // An unrelated delivery must leave the current press armed.
                SpinButtonEngine.RepeatingTimerFired(
                    input,
                    spin,
                    SpinButtonTimer(task.0.wrapping_add(1)),
                );
                SpinButtonEngine.RepeatingTimerFired(input, spin, task);
            }
        }
        let calls = Rc::new(Calls::default());
        let context = crate::BrowserContext::default();
        let mut page = actions_page(
            &context,
            Box::new(crate::FormDataEngine),
            Box::new(crate::FormResetEngine),
            Box::new(crate::FormHistoryEngine),
            Box::new(crate::TemporalInputEngine),
            Box::new(Spin(calls.clone())),
            Box::new(crate::AnchorEngine),
            Box::new(crate::PopupEngine::default()),
        );
        crate::test_thread::InstallInteractionTextSettings(&mut page);
        page.ParseDocumentSource("<!doctype html><input type=number id=amount value=12>")
            .unwrap();
        page.RunTask().unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let node = id(&page.state, "amount");
        let document = page.MainDocument().engines.document.Handle();
        let spin = {
            let dom = document.borrow();
            let d = dom.GetDocument();
            let i = d.FindNodeById(node).unwrap();
            d.Node(d.TextFieldSpinButton(i).unwrap()).Id()
        };
        let value = || {
            let dom = document.borrow();
            let d = dom.GetDocument();
            String::from_utf16(&d.ControlValueUTF16(d.FindNodeById(node).unwrap()))
                .unwrap()
                .parse::<i32>()
                .unwrap()
        };
        let frame = page.state.RootInteraction().unwrap();
        let clock = frame.Query().EventClock();
        let key = KeyboardEvent::CreateWithInitializer(
            false,
            "keydown",
            &KeyboardEventInit {
                key: "ArrowUp".into(),
                key_code: 38,
                ..Default::default()
            },
            clock.as_ref(),
        );
        frame.DispatchNativeDOMEvent(EventRef::new(key), node, &document);
        assert!(calls.key.get());
        assert_eq!(value(), 11);
        let mouse = |kind: &str| {
            let event = MouseEvent::CreateFromScript(
                None,
                kind,
                &Default::default(),
                clock.as_ref(),
                Default::default(),
            );
            frame.DispatchNativeDOMEvent(EventRef::new(event), spin, &document);
        };
        mouse("mousedown");
        assert_eq!(calls.down.get(), Some(spin));
        let pressed = value();
        assert_eq!((pressed - 11).abs(), 1);
        let run_due = || {
            page.Scheduler()
                .RunDuePopupTask(Instant::now() + Duration::from_secs(1))
                .unwrap()
        };
        for _ in 0..8 {
            if calls.repeats.get() == 1 || !run_due() {
                break;
            }
        }
        assert_eq!(calls.repeats.get(), 1);
        assert_eq!(value(), pressed + (pressed - 11));
        mouse("mouseup");
        assert_eq!(calls.up.get(), Some(spin));
        for _ in 0..8 {
            if !run_due() {
                break;
            }
        }
        assert_eq!(calls.repeats.get(), 1, "release cancels the next firing");
        let before = value();
        let wheel = WheelEvent::CreateWithInitializer(
            "wheel",
            &WheelEventInit {
                wheel_delta_y: 120,
                ..Default::default()
            },
            clock.as_ref(),
            Default::default(),
            None,
        );
        frame.DispatchNativeDOMEvent(EventRef::new(wheel), node, &document);
        assert_eq!(calls.wheel.get(), Some(120));
        assert_eq!(value(), before + 1);
        drop(frame);

        // Script and button steps share decimal alignment. Only the button
        // enters beforeinput, where a listener may edit or veto the value.
        let setup = page.Evaluate(r#"
            const amountField = document.getElementById('amount');
            amountField.setAttribute('min', '0.1');
            amountField.setAttribute('step', '0.2');
            amountField.value = '0.2';
            let pendingStep = [];
            document.addEventListener('beforeinput', event => {
                pendingStep.push(event.data);
                event.preventDefault();
            }, true);
            amountField.stepUp();
            if (amountField.value !== '0.3' || pendingStep.length)
                throw new Error('script alignment ' + amountField.value);
        "#, "test:spin-step").unwrap();
        assert!(setup.Succeeded(), "{:?}", setup.exception);
        // The injected owner policy maps ArrowUp to ArrowDown.
        let event = EventRef::new(KeyboardEvent::CreateWithInitializer(
            false, "keydown",
            &KeyboardEventInit { key: "ArrowUp".into(), key_code: 38, ..Default::default() },
            clock.as_ref(),
        ));
        let window = page.MainWindow().unwrap();
        window.WithHostRuntime(&mut |host| {
            window.interaction.WithScriptRuntime(host, |engine| {
                engine.DispatchNativeDOMEvent(event.clone(), node, &document);
            });
        }).unwrap();
        let result = page.Evaluate(r#"
            if (pendingStep.join() !== '0.1' || amountField.value !== '0.3')
                throw new Error('canceled spin ' + pendingStep + '/' + amountField.value);
        "#, "test:spin-cancel").unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
    });
}

#[test]
fn temporal_input_policy_shares_partial_edits_with_validity_and_history() {
    crate::test_thread::run(|| {
        use crate::{
            ITemporalInputEngine, ITemporalInputSession, TemporalFocus, TemporalInput,
            TemporalInputEngine, TemporalInputLocaleData, TemporalKey, TemporalNumberParser,
        };
        use interaction::events::{KeyboardEvent, KeyboardEventInit};

        #[derive(Default)]
        struct Calls {
            edits: Cell<usize>,
            saved: Cell<bool>,
            restored: Cell<bool>,
            validated: Cell<bool>,
        }
        struct Engine(Rc<Calls>);
        struct Session(Box<dyn ITemporalInputSession>, Rc<Calls>);
        impl ITemporalInputEngine for Engine {
            fn Attach(&self, numbers: &TemporalNumberParser) -> Box<dyn ITemporalInputSession> {
                Box::new(Session(TemporalInputEngine.Attach(numbers), self.0.clone()))
            }
        }
        impl ITemporalInputSession for Session {
            fn SetLocale(&self, locale: Rc<TemporalInputLocaleData>) {
                self.0.SetLocale(locale);
            }
            fn DidCommitValue(
                &self,
                node: dom::Node,
                kind: dom::DOMInputType,
                value: &[u16],
                revision: u64,
            ) {
                self.0.DidCommitValue(node, kind, value, revision);
            }
            fn HasBadInput(&self, d: &dom::Document, i: usize, value: &[u16]) -> bool {
                let bad = self.0.HasBadInput(d, i, value);
                if bad {
                    self.1.validated.set(true);
                }
                bad
            }
            fn SaveFields(&self, d: &dom::Document, i: usize) -> Option<Vec<Rc<[u16]>>> {
                let fields = self.0.SaveFields(d, i)?;
                self.1.saved.set(fields[4].as_ref() == [b'2' as u16]);
                Some(fields)
            }
            fn RestoreFields(&self, input: TemporalInput<'_>, state: &[Rc<[u16]>]) -> bool {
                self.1.restored.set(state[4].as_ref() == [b'2' as u16]);
                self.0.RestoreFields(input, state)
            }
            fn Focus(&self, input: TemporalInput<'_>, focus: TemporalFocus) {
                self.0.Focus(input, focus);
            }
            fn HandleKey(
                &self,
                input: TemporalInput<'_>,
                field: u64,
                key: TemporalKey<'_>,
                handled: &dyn Fn(),
            ) {
                // Change the actual digit to distinguish the installed editor from a fallback.
                let key = match key {
                    TemporalKey::Press {
                        code: 53,
                        timestamp,
                        modified,
                    } => {
                        self.1.edits.set(self.1.edits.get() + 1);
                        TemporalKey::Press {
                            code: 50,
                            timestamp,
                            modified,
                        }
                    }
                    other => other,
                };
                self.0.HandleKey(input, field, key, handled);
            }
        }
        let context = crate::BrowserContext::default();
        let create = |calls: Rc<Calls>| {
            let mut page = actions_page(
                &context,
                Box::new(crate::FormDataEngine),
                Box::new(crate::FormResetEngine),
                Box::new(crate::FormHistoryEngine),
                Box::new(Engine(calls)),
                Box::new(crate::SpinButtonEngine),
                Box::new(crate::AnchorEngine),
                Box::new(crate::PopupEngine::default()),
            );
            page.ParseDocumentSource("<!doctype html><form><input type=time name=t id=t></form>")
                .unwrap();
            page.RunTask().unwrap();
            let controller = page.MainDocument().form_controller.get().unwrap().clone();
            (page, controller)
        };
        let source = Rc::new(Calls::default());
        let (mut page, first) = create(source.clone());
        let item = navigation_history::HistoryItemOwner::Create();
        item.SetDocumentStateOwner(first.ControlStates());
        let host = id(&page.state, "t");
        {
            let document = page.MainDocument().engines.document.Handle();
            let minute = {
                let dom = document.borrow();
                let d = dom.GetDocument();
                let i = d.FindNodeById(host).unwrap();
                let (field, _) = d
                    .DateTimeEditFields(i)
                    .into_iter()
                    .find(|(_, pseudo)| pseudo.ends_with("-minute-field"))
                    .unwrap();
                d.Node(field).Id()
            };
            let frame = page.state.RootInteraction().unwrap();
            let clock = frame.Query().EventClock();
            let init = KeyboardEventInit {
                key: "5".into(),
                key_code: 53,
                char_code: 53,
                ..Default::default()
            };
            let key =
                KeyboardEvent::CreateWithInitializer(false, "keypress", &init, clock.as_ref());
            frame.DispatchNativeDOMEvent(EventRef::new(key), minute, &document);
        }
        assert_eq!(source.edits.get(), 1);
        let partial = |page: &mut Page| {
            let result=page.Evaluate(r#"
                if(document.getElementById('t').value !== '' || !document.getElementById('t').validity.badInput)
                    throw new Error('expected a partial time');
            "#,"test:partial-time").unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
        };
        partial(&mut page);
        assert!(source.validated.get());
        let snapshot = item.Snapshot();
        assert!(source.saved.get());
        let target = Rc::new(Calls::default());
        let (mut other, second) = create(target.clone());
        let restored = navigation_history::HistoryItemOwner::Restore(&snapshot);
        second.SetStateForNewControls(&restored.DocumentState());
        second.RestoreImmediately().unwrap();
        assert!(target.restored.get());
        partial(&mut other);
        assert!(target.validated.get());
        assert_eq!(target.edits.get(), 0);
    });
}

#[test]
fn form_history_policy_attaches_per_document_and_restores_live_duplicate_controls() {
    crate::test_thread::run(|| {
        use crate::{
            FormHistoryEngine, IFormHistoryController, IFormHistoryEngine, IFormHistoryFrame,
        };
        use std::{cell::RefCell, rc::Weak};

        #[derive(Default)]
        struct History(Rc<RefCell<Vec<Weak<dyn IFormHistoryController>>>>);
        impl IFormHistoryEngine for History {
            fn Attach(&self, frame: Rc<dyn IFormHistoryFrame>) -> Rc<dyn IFormHistoryController> {
                let controller = FormHistoryEngine.Attach(frame);
                self.0.borrow_mut().push(Rc::downgrade(&controller));
                controller
            }
        }

        let context = crate::BrowserContext::default();
        let attached = History::default().0;
        let create_page = || {
            let mut page = actions_page(
                &context,
                Box::new(crate::FormDataEngine),
                Box::new(crate::FormResetEngine),
                Box::new(History(attached.clone())),
                Box::new(crate::TemporalInputEngine),
                Box::new(crate::SpinButtonEngine),
                Box::new(crate::AnchorEngine),
                Box::new(crate::PopupEngine::default()),
            );
            page.ParseDocumentSource(concat!(
                "<!doctype html><form><input id=a name=repeat><input id=b name=repeat>",
                "<input id=c type=checkbox name=flag><textarea id=d name=note>default</textarea>",
                "<input id=e name=omit autocomplete=off></form>",
            ))
            .unwrap();
            page.RunTask().unwrap();
            let doc = page.MainDocument();
            let controller = doc.form_controller.get().unwrap().clone();
            assert!(attached
                .borrow()
                .iter()
                .any(|weak| weak.ptr_eq(&Rc::downgrade(&controller))));
            let bound = doc.engines
                .document
                .borrow()
                .GetDocument()
                .FormController()
                .unwrap();
            let installed: Rc<dyn dom::form_controller::DocumentFormController> =
                controller.clone();
            assert!(Rc::ptr_eq(&bound, &installed));
            (page, controller)
        };
        let (mut source, first) = create_page();
        let item = navigation_history::HistoryItemOwner::Create();
        item.SetDocumentStateOwner(first.ControlStates());
        let edited = source
            .Evaluate(
                r#"
            document.getElementById('a').value='first';
            document.getElementById('b').value='second';
            document.getElementById('c').checked=true;
            document.getElementById('d').value='edited';
            document.getElementById('e').value='discarded';
        "#,
                "test:history-edit",
            )
            .unwrap();
        assert!(edited.Succeeded(), "{:?}", edited.exception);
        let snapshot = item.Snapshot();
        let (mut target, second) = create_page();
        assert!(!Rc::ptr_eq(&first, &second));
        let restored = navigation_history::HistoryItemOwner::Restore(&snapshot);
        second.SetStateForNewControls(&restored.DocumentState());
        second.RestoreImmediately().unwrap();
        let result = target
            .Evaluate(
                r#"
            const field = id => document.getElementById(id);
            const state = [field('a').value, field('b').value, field('c').checked,
                           field('d').value, field('e').value].join('/');
            if (state !== 'first/second/true/edited/') throw new Error(state);
        "#,
                "test:history-read",
            )
            .unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
    });
}

#[test]
fn form_data_policy_builds_constructor_submission_and_navigation_entries() {
    crate::test_thread::run(|| {
        use crate::{FormData, FormDataEngine, FormDataError, FormDataInput, IFormDataEngine};
        use std::cell::RefCell;

        struct Entries(Rc<RefCell<Vec<(u64, Option<u64>)>>>);
        impl IFormDataEngine for Entries {
            fn Construct(&self, input: &FormDataInput<'_>) -> Result<FormData, FormDataError> {
                let mut data = FormDataEngine.Construct(input)?;
                self.0.borrow_mut().push((input.form, input.submitter));
                data.AppendString("policy".into(), "installed".into());
                Ok(data)
            }
        }
        let calls = Rc::new(RefCell::new(Vec::new()));
        let context = crate::BrowserContext::default();
        let mut page = actions_page(
            &context,
            Box::new(Entries(calls.clone())),
            Box::new(crate::FormResetEngine),
            Box::new(crate::FormHistoryEngine),
            Box::new(crate::TemporalInputEngine),
            Box::new(crate::SpinButtonEngine),
            Box::new(crate::AnchorEngine),
            Box::new(crate::PopupEngine::default()),
        );
        page.ParseDocumentSource(concat!(
            "<!doctype html><form id=post method=post><input name=title value=first>",
            "<input disabled name=hidden value=skip><input type=checkbox name=flag checked value=yes>",
            "<select name=fruit><option selected value=pear>Pear</option></select>",
            "<input type=hidden name=_charset_><input type=image name=photo>",
            "<button name=send value=go id=send type=submit>Send</button></form>",
            "<input form=post name=title value=last>",
            "<form id=nav method=post><textarea name=field>original</textarea></form>",
        )).unwrap();
        page.RunTask().unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let form = id(&page.state, "post");
        let nav = id(&page.state, "nav");
        let send = id(&page.state, "send");
        let document = page.MainDocument().engines.document.Handle();
        let frame = page.state.RootInteraction().unwrap();
        let post = frame
            .ConstructFormEntryList(&document, nav, "UTF-8")
            .unwrap()
            .unwrap();
        assert_eq!(
            post.Read(|data| data.EncodeFormData(false)),
            b"field=original&policy=installed"
        );

        let result = page.Evaluate(r#"
            const f = document.getElementById('post');
            const send = document.getElementById('send');
            let seen = [], retained, blocked = false;
            f.addEventListener('formdata', event => {
                retained = event.formData;
                seen.push(retained.get('policy') + '/' + retained.get('send'));
                retained.append('listener', 'yes');
                if (seen.length === 1) {
                    try { new FormData(f); } catch (error) { blocked = error.name === 'InvalidStateError'; }
                }
            });
            const first = new FormData(f, send);
            if (!blocked || seen.length !== 1) throw new Error('reentry ' + blocked + '/' + seen);
            if (first.get('listener') !== 'yes' || first.get('send') !== 'go')
                throw new Error('lost event or submitter');
            retained.append('late', 'ignored');
            if (first.has('late') || first.has('hidden') || first.has('photo.x'))
                throw new Error('unexpected entry');
            if (first.getAll('title').join('/') !== 'first/last' || first.get('flag') !== 'yes'
                || first.get('fruit') !== 'pear' || first.get('_charset_') !== 'UTF-8')
                throw new Error('control values');
            const second = new FormData(f);
            if (second.has('send') || second.get('policy') !== 'installed')
                throw new Error('submitter leaked');
            // Resolve overrides after submit listeners and before formdata.
            // The dialog branch must skip entry construction. A present
            // empty override on the next submit means GET, even on a dialog form.
            f.setAttribute('method', 'dialog');
            let override = 'dialog';
            send.setAttribute('formmethod', 'post');
            f.addEventListener('submit', () => send.setAttribute('formmethod', override));
            f.requestSubmit(send);
            if (seen.length !== 2) throw new Error('dialog constructed entries');
            override = '';
            f.requestSubmit(send);
            if (seen.join(',') !== 'installed/go,installed/null,installed/go')
                throw new Error('event order ' + seen);
        "#, "test:form-data").unwrap();
        assert!(
            result.Succeeded(),
            "{:?} {:?}",
            result.exception,
            calls.borrow()
        );
        assert_eq!(
            *calls.borrow(),
            [
                (nav, None),
                (form, Some(send)),
                (form, None),
                (form, Some(send))
            ]
        );
    });
}

#[test]
fn form_reset_policy_controls_script_and_both_activation_paths() {
    crate::test_thread::run(|| {
        use crate::{FormResetEngine, FormResetInput, IFormResetEngine};
        use std::cell::RefCell;
        struct Resets(Rc<RefCell<Vec<u64>>>);
        impl IFormResetEngine for Resets {
            fn Reset(&self, input: &FormResetInput<'_>) {
                self.0.borrow_mut().push(input.form);
                if self.0.borrow().len() > 1 {
                    FormResetEngine.Reset(input);
                }
            }
        }

        let calls = Rc::new(RefCell::new(Vec::new()));
        let context = crate::BrowserContext::default();
        let mut page = actions_page(
            &context,
            Box::new(crate::FormDataEngine),
            Box::new(Resets(calls.clone())),
            Box::new(crate::FormHistoryEngine),
            Box::new(crate::TemporalInputEngine),
            Box::new(crate::SpinButtonEngine),
            Box::new(crate::AnchorEngine),
            Box::new(crate::PopupEngine::default()),
        );
        page.ParseDocumentSource(concat!(
            "<!doctype html><form id=f><input id=t value=seed><input id=c type=checkbox checked>",
            "<textarea id=a>initial</textarea><button type=reset id=b>Reset</button>",
            "<input id=r type=reset></form><form id=g><input id=n value=other></form>",
            "<input id=outside value=outer>",
        ))
        .unwrap();
        let f = id(&page.state, "f");
        let g = id(&page.state, "g");
        let result = page.Evaluate(r#"
            const get = id => document.getElementById(id);
            const first = get('f'), other = get('g'), text = get('t');
            let count = 0, nested = 0;
            first.addEventListener('reset', event => {
                count++;
                if (count === 1) { event.preventDefault(); return; }
                if (count === 2) {
                    first.reset();
                    other.reset();
                    get('outside').setAttribute('form', 'f');
                }
            });
            other.addEventListener('reset', () => nested++);
            text.value = 'edited';
            get('c').checked = false;
            get('a').value = 'modified';
            get('n').value = 'nested';
            get('outside').value = 'changed';
            first.reset();
            if (count || text.value !== 'edited') throw new Error('policy bypass');
            get('b').click();
            if (count !== 1 || text.value !== 'edited') throw new Error('cancellation');
            get('r').click();
            if (count !== 2 || nested !== 1 || get('n').value !== 'other')
                throw new Error('reset scope ' + count + '/' + nested);
            if (text.value !== 'seed' || !get('c').checked || get('a').value !== 'initial')
                throw new Error('control defaults ' + [text.value, get('c').checked, get('a').value]);
            if (get('outside').value !== 'outer') throw new Error('stale control list');
            text.value = 'again';
            first.reset();
            if (count !== 3 || text.value !== 'seed') throw new Error('reset scope leaked');
        "#,"test:form-reset").unwrap();
        assert!(
            result.Succeeded(),
            "{:?} {:?}",
            result.exception,
            calls.borrow()
        );
        assert_eq!(*calls.borrow(), [f, f, f, f, g, f]);
    });
}

#[derive(Default)]
struct MenuSelectionCalls {
    home: Cell<Option<u64>>,
    selected: Cell<Option<u64>>,
    label: Cell<Option<u64>>,
}
struct MenuSelection(Rc<MenuSelectionCalls>);
impl IMenuListSelectionEngine for MenuSelection {
    fn HandleKeydown(&self, input: &crate::MenuListSelectionInput<'_>, key: &str) -> bool {
        if key == "Home" {
            self.0.home.set(Some(input.node));
            return true;
        }
        crate::MenuListSelectionEngine.HandleKeydown(input, key)
    }
    fn DidSelectOption(
        &self,
        input: &crate::MenuListSelectionInput<'_>,
        option: Option<u64>,
        dispatch_events: bool,
        update_popup: bool,
    ) {
        self.0.selected.set(Some(input.node));
        crate::MenuListSelectionEngine.DidSelectOption(input, option, dispatch_events, update_popup);
    }
    fn UpdateTextStyleAndContent(&self, input: &crate::MenuListSelectionInput<'_>) {
        self.0.label.set(Some(input.node));
        crate::MenuListSelectionEngine.UpdateTextStyleAndContent(input);
    }
}

#[test]
fn select_popup_policy_owns_native_open_reply_cancel_and_blur() {
    crate::test_thread::run(|| {
        use crate::{
            ISelectPopupEngine, ISelectPopupHost, SelectPopupEngine, SelectPopupEvent,
            SelectPopupInput,
        };
        use interaction::embedder::popup::{PopupMenuClose, PopupMenuItemType, PopupMenuRequest};
        use interaction::events::{
            KeyboardEvent, KeyboardEventInit, MenuSourceType, MouseEvent, MouseEventInit,
            SyntheticEventType,
        };

        #[derive(Default)]
        struct Client {
            request: Option<PopupMenuRequest>,
            closed: Vec<(u128, u64)>,
            refuse: bool,
        }
        impl WebLocalFrameClient for Client {}
        impl WebViewClient for Client {
            fn DidEventHandlerChromeEffect(&mut self, _: EventHandlerChromeEffect) {}
            fn OpenPopupMenu(&mut self, request: &PopupMenuRequest) -> bool {
                assert!(self.request.replace(request.clone()).is_none());
                !self.refuse
            }
            fn ClosePopupMenu(&mut self, document: u128, select: u64) {
                self.closed.push((document, select));
            }
        }

        #[derive(Default)]
        struct Trace {
            opens: RefCell<Vec<&'static str>>,
            refreshes: Cell<u32>,
            replies: RefCell<Vec<PopupMenuClose>>,
            blurred: Cell<Option<u64>>,
            selection: Rc<MenuSelectionCalls>,
        }
        struct Menu(Rc<Trace>);
        impl ISelectPopupEngine for Menu {
            fn HidePopup(&self, input: &SelectPopupInput<'_>) {
                SelectPopupEngine.HidePopup(input);
            }
            fn HandleEvent(
                &self,
                input: &SelectPopupInput<'_>,
                event: SelectPopupEvent<'_>,
            ) -> Option<bool> {
                self.0.opens.borrow_mut().push(match &event {
                    SelectPopupEvent::KeyDown { .. } => "keydown",
                    SelectPopupEvent::KeyPress { .. } => "keypress",
                    SelectPopupEvent::PrimaryMouseDown { .. } => "mousedown",
                });
                SelectPopupEngine.HandleEvent(input, event)
            }
            fn UpdatePopup(
                &self,
                input: &SelectPopupInput<'_>,
                previous: &PopupMenuRequest,
            ) -> Option<PopupMenuRequest> {
                self.0.refreshes.set(self.0.refreshes.get() + 1);
                SelectPopupEngine.UpdatePopup(input, previous)
            }
            fn PopupDidClose(&self, input: &SelectPopupInput<'_>, close: PopupMenuClose) {
                self.0.replies.borrow_mut().push(close);
                // Redirect one real result. Choosing the last option proves
                // the host completion ran this child before DOM dispatch.
                let close = match close {
                    PopupMenuClose::SetValue {
                        list_index: 2,
                        is_keyboard_event,
                    } => PopupMenuClose::SetValue {
                        list_index: 3,
                        is_keyboard_event,
                    },
                    other => other,
                };
                SelectPopupEngine.PopupDidClose(input, close);
            }
            fn DidBlur(
                &self,
                document: &RefCell<dom::DOM>,
                node: u64,
                host: Option<&dyn ISelectPopupHost>,
            ) {
                self.0.blurred.set(Some(node));
                SelectPopupEngine.DidBlur(document, node, host);
            }
        }

        let context = crate::BrowserContext::default();
        let client = Rc::new(RefCell::new(Client::default()));
        let trace = Rc::new(Trace::default());
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        config.client = Some(client.clone());
        config.scripts = ScriptConfig::Enabled;
        config.rendering.interaction = Some(
            InteractionComponents {
                default_actions: Some(Rc::new(crate::DefaultActionEngine::new(
                    Box::new(crate::ActivationEngine::default()),
                    Box::new(crate::FormValidationEngine),
                    Box::new(crate::FormSubmissionEngine),
                    Box::new(crate::FormDataEngine),
                    Box::new(crate::FormResetEngine),
                    Box::new(crate::FormHistoryEngine),
                    Box::new(crate::TemporalInputEngine),
                    Box::new(crate::SpinButtonEngine),
                    Box::new(crate::RangeInputEngine),
                    Box::new(crate::KeyboardDefaultEngine),
                    Box::new(crate::AnchorEngine),
                    Box::new(crate::PickerEngine::default()),
                    Box::new(crate::PopupEngine::default()),
                    Box::new(crate::SelectControlEngine::new(
                        Box::new(Menu(trace.clone())),
                        Box::new(MenuSelection(trace.selection.clone())),
                        Box::new(crate::ListBoxSelectionEngine),
                        Box::new(crate::OptionSelectionEngine),
                    )),
                    Box::new(crate::ValidationMessageEngine::default()),
                ))),
                ..Default::default()
            }
            .into(),
        );
        let mut page = Page::new(config).unwrap();
        crate::test_thread::InstallInteractionTextSettings(&mut page);
        page.ParseDocumentSource(concat!(
            "<!doctype html><select id=fruit style='width:160px;height:36px'>",
            "<option selected>Apple</option><optgroup label='  More   fruit  '>",
            "<option>Cherry</option><option>Date</option><option disabled>Pear</option></optgroup></select>",
            "<script>var fruit = document.getElementById('fruit'), menuLog = [];",
            "['input','change','mouseup','click'].forEach(function(kind) {",
            "fruit.addEventListener(kind, function(){menuLog.push(kind)});});</script>"
        )).unwrap();
        page.RunTask().unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        page.SetActive(true).unwrap();
        let node = id(&page.state, "fruit");
        let document = page.MainDocument().engines.document.Handle();
        let identity = document.borrow().GetDocument().RootHandle().Identity();
        let state = || {
            let owner = document.borrow();
            let d = owner.GetDocument();
            let i = d.FindNodeById(node).unwrap();
            let selected = d
                .SelectCollection(i)
                .ListItemNodeIds()
                .iter()
                .position(|id| {
                    let i = d.FindNodeById(*id).unwrap();
                    d.Node(i).IsHTMLElement("option") && d.OptionSelected(i)
                });
            (d.SelectNativePopupIsVisible(i), selected)
        };
        let dispatch = |page: &Page, kind: &str| {
            let frame = page.state.RootInteraction().unwrap();
            let clock = frame.Query().EventClock();
            let event = if kind == "mousedown" {
                EventRef::new(MouseEvent::new(
                    kind,
                    &MouseEventInit::default(),
                    clock.Now(),
                    SyntheticEventType::kRealOrIndistinguishable,
                    MenuSourceType::kMouse,
                    None,
                    Default::default(),
                ))
            } else {
                let init = if kind == "keypress" {
                    KeyboardEventInit {
                        key: " ".into(),
                        char_code: 32,
                        key_code: 32,
                        ..Default::default()
                    }
                } else {
                    KeyboardEventInit {
                        key: "F4".into(),
                        key_code: 115,
                        ..Default::default()
                    }
                };
                EventRef::new(KeyboardEvent::CreateWithInitializer(
                    false,
                    kind,
                    &init,
                    clock.as_ref(),
                ))
            };
            frame.DispatchNativeDOMEvent(event, node, &document);
        };
        let open = |page: &Page, kind: &str| {
            dispatch(page, kind);
            client
                .borrow_mut()
                .request
                .take()
                .expect("native select menu request")
        };
        let request = open(&page, "keydown");
        assert_eq!((request.document, request.select), (identity, node));
        assert_eq!(request.selected_index, 0);
        assert_eq!(request.items[1].item_type, PopupMenuItemType::OptGroup);
        assert_eq!(request.items[1].label, "More fruit");
        assert!(request.items[2].in_group && request.items[4].disabled);
        assert!(request.anchor.width > 0. && request.anchor.height > 0.);
        let pick = PopupMenuClose::SetValue {
            list_index: 2,
            is_keyboard_event: false,
        };
        trace.selection.selected.take();
        page.PopupMenuDidClose(identity.wrapping_add(1), node, pick)
            .unwrap();
        assert_eq!(state(), (true, Some(0)));
        assert!(trace.replies.borrow().is_empty());
        assert_eq!(trace.selection.selected.get(), None);
        trace.selection.label.take();
        page.PopupMenuDidClose(identity, node, pick).unwrap();
        assert_eq!(trace.selection.selected.take(), Some(node));
        assert_eq!(trace.selection.label.take(), Some(node));
        assert_eq!(state(), (false, Some(3)));
        page.PopupMenuDidClose(identity, node, pick).unwrap();
        let request = open(&page, "mousedown");
        assert_eq!(request.selected_index, 3);
        page.PopupMenuDidClose(identity, node, PopupMenuClose::Cancel)
            .unwrap();
        assert_eq!(state(), (false, Some(3)));
        open(&page, "keypress");
        let key_pick = PopupMenuClose::SetValue {
            list_index: 0,
            is_keyboard_event: true,
        };
        page.PopupMenuDidClose(identity, node, key_pick).unwrap();
        assert_eq!(state(), (false, Some(0)));
        open(&page, "keydown");
        let result = page.Evaluate("fruit.blur(); if (menuLog.join(',') !== 'input,change,mouseup,click,input,change,click') throw new Error(menuLog.join(','))", "test:select-events").unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(trace.blurred.get(), Some(node));
        assert_eq!(client.borrow().closed, [(identity, node)]);
        page.PopupMenuDidClose(identity, node, pick).unwrap();
        assert_eq!(state(), (false, Some(0)));
        client.borrow_mut().refuse = true;
        open(&page, "keydown");
        assert_eq!(state(), (false, Some(0)));
        assert_eq!(
            trace.replies.take(),
            [pick, PopupMenuClose::Cancel, key_pick]
        );
        assert_eq!(
            trace.opens.take(),
            ["keydown", "mousedown", "keypress", "keydown", "keydown"]
        );

        client.borrow_mut().refuse = false;
        // A receiver that declines the popup must not reach the widget,
        // even though the widget itself would accept the request.
        use interaction::output::{HostMutation, IInteractionOutput, OutputMutation, PageOutputSink};
        struct DeclineMenu(PageOutputSink, Cell<usize>);
        impl IInteractionOutput for DeclineMenu {
            fn Apply(&self, output: OutputMutation<'_>) {
                if matches!(&output, OutputMutation::Host(call)
                    if matches!(&call.mutation, HostMutation::OpenPopupMenu(..)))
                {
                    self.1.set(self.1.get() + 1);
                    return;
                }
                self.0.Apply(output);
            }
        }
        let engine = page.state.InteractionEngine().unwrap();
        let decline = Rc::new(DeclineMenu(engine.Output().unwrap(), Cell::new(0)));
        engine.SetOutput(decline.clone());
        dispatch(&page, "keydown");
        engine.SetOutput(decline.0.clone());
        assert_eq!(decline.1.get(), 1);
        assert!(client.borrow().request.is_none());
        assert_eq!(state(), (false, Some(0)));

        let initial = open(&page, "keydown");
        let before = trace.refreshes.get();
        let result = page.Evaluate(
            "fruit.children[0].textContent = 'Lime'; fruit.selectedIndex = 1;",
            "test:select-refresh",
        ).unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert!(trace.refreshes.get() > before);
        let refreshed = client.borrow_mut().request.take().expect("updated menu");
        assert_eq!(refreshed.show_type, initial.show_type);
        assert_eq!(refreshed.items[0].label, "Lime");
        assert_eq!(refreshed.selected_index, 2);
        assert_eq!(state(), (true, Some(2)));
        assert!(trace.replies.borrow().is_empty());
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert!(client.borrow().request.is_none());

        // Detach the layout object while the DOM node remains addressable.
        let count = client.borrow().closed.len();
        let result = page.Evaluate(
            "fruit.style.display = 'none';",
            "test:select-detach",
        ).unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(client.borrow().closed.len(), count + 1);
        assert_eq!(state(), (false, Some(2)));
        page.PopupMenuDidClose(identity, node, key_pick).unwrap();
        assert_eq!(state(), (false, Some(2)));
        assert!(trace.replies.borrow().is_empty());
    });
}

#[test]
fn list_box_selection_uses_the_installed_child_for_ranges_and_type_ahead() {
    crate::test_thread::run(|| {
        use crate::{
            IListBoxSelectionEngine, ListBoxKey, ListBoxSelectionEngine, ListBoxSelectionInput,
            SelectMouseEvent,
        };
        use interaction::events::{KeyboardEvent, KeyboardEventInit};

        #[derive(Default)]
        struct Trace {
            keys: RefCell<Vec<u64>>,
            mouse: RefCell<Vec<SelectMouseEvent>>,
            removed: RefCell<Vec<u64>>,
            cleared: Cell<u32>,
            taps: RefCell<Vec<(Option<u64>, bool)>>,
            block_click: Cell<bool>,
            blocked: Cell<Option<(u64, u64)>>,
            changed: Cell<u32>,
            selected: Cell<Option<u64>>,
        }
        struct Options(Rc<Trace>);
        impl crate::IOptionSelectionEngine for Options {
            fn HandleEvent(&self, input: &crate::OptionSelectionInput<'_>, event: crate::OptionEvent<'_>) -> bool {
                assert!(input.in_page);
                if matches!(event, crate::OptionEvent::Click) && self.0.block_click.take() {
                    self.0.blocked.set(Some((input.select, input.option)));
                    return true;
                }
                crate::IOptionSelectionEngine::HandleEvent(&crate::OptionSelectionEngine, input, event)
            }
        }
        struct ListBox(Rc<Trace>);
        impl IListBoxSelectionEngine for ListBox {
            fn HandleGestureTap(
                &self,
                input: &ListBoxSelectionInput<'_>,
                target: Option<u64>,
                shift: bool,
            ) -> bool {
                self.0.taps.borrow_mut().push((target, shift));
                ListBoxSelectionEngine.HandleGestureTap(input, target, shift)
            }
            fn HandleMouse(
                &self,
                input: &ListBoxSelectionInput<'_>,
                event: SelectMouseEvent,
            ) -> bool {
                self.0.mouse.borrow_mut().push(event);
                ListBoxSelectionEngine.HandleMouse(input, event)
            }
            fn HandleKeyboard(
                &self,
                input: &ListBoxSelectionInput<'_>,
                key: ListBoxKey<'_>,
            ) -> bool {
                self.0.keys.borrow_mut().push(input.node);
                // Redirect Home to End to prove the installed policy controls
                // the live selection rather than merely receiving a callback.
                let key = match key {
                    ListBoxKey::Down {
                        key: "Home",
                        shift,
                        accelerator,
                        ..
                    } => ListBoxKey::Down {
                        key: "End",
                        code: 35,
                        shift,
                        accelerator,
                    },
                    other => other,
                };
                ListBoxSelectionEngine.HandleKeyboard(input, key)
            }
            fn SelectAll(&self, input: &ListBoxSelectionInput<'_>) {
                ListBoxSelectionEngine.SelectAll(input);
            }
            fn HandleMouseRelease(&self, input: &ListBoxSelectionInput<'_>) {
                ListBoxSelectionEngine.HandleMouseRelease(input);
            }
            fn ListBoxOnChange(&self, input: &ListBoxSelectionInput<'_>) {
                self.0.changed.set(self.0.changed.get() + 1);
                ListBoxSelectionEngine.ListBoxOnChange(input);
            }
            fn DidSelectOption(
                &self,
                input: &ListBoxSelectionInput<'_>,
                option: Option<u64>,
                deselect: bool,
            ) {
                self.0.selected.set(option);
                ListBoxSelectionEngine.DidSelectOption(input, option, deselect);
            }
            fn OptionRemoved(&self, state: &crate::ListBoxSelectionState, option: u64) {
                self.0.removed.borrow_mut().push(option);
                ListBoxSelectionEngine.OptionRemoved(state, option);
            }
            fn ClearLastOnChangeSelection(&self, state: &crate::ListBoxSelectionState) {
                self.0.cleared.set(self.0.cleared.get() + 1);
                ListBoxSelectionEngine.ClearLastOnChangeSelection(state);
            }
            fn FinishParsingChildren(&self, input: &ListBoxSelectionInput<'_>) {
                ListBoxSelectionEngine.FinishParsingChildren(input);
            }
        }
        let context = crate::BrowserContext::default();
        let trace = Rc::new(Trace::default());
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        config.scripts = ScriptConfig::Enabled;
        config.rendering.interaction = Some(
            InteractionComponents {
                default_actions: Some(Rc::new(crate::DefaultActionEngine::new(
                    Box::new(crate::ActivationEngine::default()),
                    Box::new(crate::FormValidationEngine),
                    Box::new(crate::FormSubmissionEngine),
                    Box::new(crate::FormDataEngine),
                    Box::new(crate::FormResetEngine),
                    Box::new(crate::FormHistoryEngine),
                    Box::new(crate::TemporalInputEngine),
                    Box::new(crate::SpinButtonEngine),
                    Box::new(crate::RangeInputEngine),
                    Box::new(crate::KeyboardDefaultEngine),
                    Box::new(crate::AnchorEngine),
                    Box::new(crate::PickerEngine::default()),
                    Box::new(crate::PopupEngine::default()),
                    Box::new(crate::SelectControlEngine::new(
                        Box::new(crate::SelectPopupEngine),
                        Box::new(crate::MenuListSelectionEngine),
                        Box::new(ListBox(trace.clone())),
                        Box::new(Options(trace.clone())),
                    )),
                    Box::new(crate::ValidationMessageEngine::default()),
                ))),
                ..Default::default()
            }
            .into(),
        );
        let mut page = Page::new(config).unwrap();
        crate::test_thread::InstallInteractionTextSettings(&mut page);
        page.SetSystemCursorSize(0., 0.).unwrap();

        page.ParseDocumentSource(concat!(
            "<!doctype html><style>body{margin:0}option{display:block;height:24px}</style>",
            "<select multiple size=5 id=fruit style='width:180px;height:150px'>",
            "<option selected id=apple>Apple</option><option>Banana</option>",
            "<option disabled>Cherry</option><option>Date</option></select>",
            "<select id=inlineList size=4 style='appearance:base-select'>",
            "<option selected>One</option><option id=second>Two</option></select>",
            "<script>var changes = []; ['input', 'change'].forEach(function(kind) {",
            "document.getElementById('fruit').addEventListener(kind,function(){changes.push(kind)});});</script>",
        ))
        .unwrap();
        page.RunTask().unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        page.SetActive(true).unwrap();
        let select = id(&page.state, "fruit");
        let apple = id(&page.state, "apple");
        let document = page.MainDocument().engines.document.Handle();
        let frame = page.state.RootInteraction().unwrap();
        let clock = frame.Query().EventClock();
        let key = |name: &str, code: u32, shift: bool, press: bool| {
            let mut init = KeyboardEventInit {
                key: name.into(),
                key_code: code,
                char_code: if press { code } else { 0 },
                ..Default::default()
            };
            init.event_modifier_init.shift_key = shift;
            let kind = if press { "keypress" } else { "keydown" };
            let event = KeyboardEvent::CreateWithInitializer(false, kind, &init, clock.as_ref());
            frame.DispatchNativeDOMEvent(EventRef::new(event), select, &document);
        };
        let selected = || {
            let dom = document.borrow();
            let doc = dom.GetDocument();
            let i = doc.FindNodeById(select).unwrap();
            assert!(!doc.SelectUsesMenuList(i));
            doc.SelectCollection(i)
                .OptionNodeIds()
                .iter()
                .enumerate()
                .filter_map(|(i, id)| {
                    doc.OptionSelected(doc.FindNodeById(*id).unwrap())
                        .then_some(i)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(selected(), [0]);
        key("Home", 36, false, false);
        assert_eq!(trace.keys.take(), [select]);
        assert_eq!(selected(), [3]);
        key("ArrowUp", 38, true, false);
        assert_eq!(selected(), [1, 3]);
        key("ArrowDown", 40, true, false);
        assert_eq!(selected(), [3]);
        key("a", 97, false, true);
        assert_eq!(trace.selected.get(), Some(apple));
        assert_eq!(trace.changed.get(), 1);
        assert_eq!(selected(), [0]);

        // Deliver through widget hit testing and the frame's real mouse turn.
        // Selection changes on press and move. Only release commits events.
        drop(frame);
        use interaction::input_events::{
            InputEvent, MouseButton, MouseEvent, MouseEventType, Offset,
        };
        let mouse = |page: &mut Page, kind, y| {
            page.Dispatch(&InputEvent::Mouse(MouseEvent {
                r#type: kind,
                position: Offset { x: 26., y },
                button: if kind == MouseEventType::kMove {
                    MouseButton::kNone
                } else {
                    MouseButton::kPrimary
                },
                buttons: if kind == MouseEventType::kUp {
                    0
                } else {
                    MouseButton::kPrimary.ButtonsMask()
                },
                click_count: i32::from(kind != MouseEventType::kMove),
                ..Default::default()
            }))
            .unwrap();
        };
        assert!(page
            .Evaluate("changes.length = 0", "test:list-box")
            .unwrap()
            .Succeeded());
        mouse(&mut page, MouseEventType::kDown, 36.);
        assert_eq!(selected(), [1], "press {:?}", trace.mouse.borrow());
        mouse(&mut page, MouseEventType::kMove, 84.);
        assert_eq!(selected(), [1, 3], "drag {:?}", trace.mouse.borrow());
        assert!(page
            .state
            .InteractionEngine()
            .unwrap()
            .AutoscrollAnimationFrame()
            .is_some());
        let result = page
            .Evaluate(
                "if (changes.length) throw new Error(changes.join(','))",
                "test:before-release",
            )
            .unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        mouse(&mut page, MouseEventType::kUp, 84.);
        assert!(page
            .state
            .InteractionEngine()
            .unwrap()
            .AutoscrollAnimationFrame()
            .is_none());
        assert_eq!(selected(), [1, 3]);
        let result = page
            .Evaluate(
                "if (changes.join(',') !== 'input,change') throw new Error(changes.join(','))",
                "test:after-release",
            )
            .unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);

        // A handled tap never reaches the compatibility mouse path.
        use interaction::input_events::web::{GestureDevice, Type, WebGestureEvent, WebInputEvent};
        let tap = |page: &mut Page, y, shift| {
            let modifiers = if shift { WebInputEvent::kShiftKey } else { 0 };
            let mut event = WebGestureEvent::new(
                Type::kGestureTap,
                modifiers,
                Default::default(),
                GestureDevice::kTouchscreen,
            );
            event.data.tap.tap_count = 1;
            let point = gfx::PointF::new(26., y);
            event.SetPositionInWidget(point);
            event.SetPositionInScreen(point);
            page.Dispatch(&InputEvent::Gesture(event)).unwrap();
        };
        trace.mouse.take();
        assert!(page
            .Evaluate("changes.length = 0", "test:before-tap")
            .unwrap()
            .Succeeded());
        tap(&mut page, 12., false);
        // A gesture can land on the option text itself. Verify that the
        // child received the real hit and still selected the right option.
        let taps = trace.taps.take();
        assert_eq!(taps.len(), 1);
        let (target, shift) = taps[0];
        assert!(!shift);
        {
            let dom = document.borrow();
            let doc = dom.GetDocument();
            let hit = doc.FindNodeById(target.unwrap()).unwrap();
            let option = doc.FindNodeById(apple).unwrap();
            assert!(
                hit == option
                    || doc.Node(option).Children().contains(&hit)
                    || doc.OwnerShadowHost(hit) == Some(option),
                "unexpected tap target {target:?} of type {:?}, parent {:?}, selection {:?}",
                doc.Node(hit).Type(),
                doc.Node(hit).Parent().map(|i| doc.Node(i).Id()),
                selected(),
            );
        }
        assert_eq!(selected(), [0, 1, 3]);
        tap(&mut page, 36., false);
        assert_eq!(selected(), [0, 3]);
        tap(&mut page, 84., true);
        assert_eq!(selected(), [1, 3]);
        assert!(
            trace.mouse.borrow().is_empty(),
            "{:?}",
            trace.mouse.borrow()
        );
        let result = page
            .Evaluate(
                concat!(
                    "if (changes.join(',') !== 'input,change,input,change,input,change') ",
                    "throw new Error(changes.join(','));",
                    "document.getElementById('fruit').addEventListener('gesturetap', ",
                    "function(e) {e.preventDefault()});"
                ),
                "test:cancel-next-tap",
            )
            .unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        trace.taps.take();
        tap(&mut page, 12., false);
        assert!(trace.taps.borrow().is_empty());
        assert!(trace.mouse.borrow().is_empty());
        assert_eq!(selected(), [1, 3]);

        // A removal followed by reinsertion has the same IDs and indices
        // at release, but the press snapshot is no longer valid.
        mouse(&mut page, MouseEventType::kDown, 12.);
        assert_eq!(selected(), [0]);
        let before = trace.cleared.get();
        let result = page
            .Evaluate(
                concat!(
                    "changes.length = 0; var list = document.getElementById('fruit');",
                    "var item = list.removeChild(document.getElementById('apple'));",
                    "list.insertBefore(item, list.firstChild);"
                ),
                "test:list-box-reinsert",
            )
            .unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(trace.removed.take(), [apple]);
        assert!(trace.cleared.get() > before);
        mouse(&mut page, MouseEventType::kUp, 12.);
        assert_eq!(selected(), [0]);
        let before = trace.cleared.get();
        let result = page
            .Evaluate(
                "if (changes.length) throw new Error(changes.join(',')); list.focus(); list.blur()",
                "test:list-box-blur",
            )
            .unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert!(trace.cleared.get() > before);
        assert!(trace.removed.borrow().is_empty());

        // Suppress a real option click through the injected leaf. The parent
        // must not fall back to the list-box range algorithm.
        trace.block_click.set(true);
        let inline = id(&page.state, "inlineList");
        let second = id(&page.state, "second");
        let result = page.Evaluate(concat!(
            "var inlineList = document.getElementById('inlineList'), second = document.getElementById('second');",
            "second.click(); if (inlineList.selectedIndex !== 0) throw new Error('blocked');",
            "second.click(); if (inlineList.selectedIndex !== 1) throw new Error('choose');",
            "second.click(); if (inlineList.selectedIndex !== -1) throw new Error('toggle');"
        ), "test:custom-list").unwrap();
        assert_eq!(trace.blocked.get(), Some((inline, second)));
        assert!(result.Succeeded(), "{:?}", result.exception);
    });
}

#[test]
fn select_control_routes_keys_blur_reset_and_history_through_the_installed_engine() {
    crate::test_thread::run(|| {
        use crate::{
            ISelectControlEngine, SelectControlEngine, SelectControlEvent, SelectControlInput,
            SelectControlState,
        };
        use interaction::events::{KeyboardEvent, KeyboardEventInit};
        use interaction::mutation::PopupMenuClose;

        #[derive(Default)]
        struct Trace {
            keys: std::cell::RefCell<Vec<(u64, String)>>,
            blur: Cell<Option<u64>>,
            reset: Cell<Option<u64>>,
            saved: Cell<Option<u64>>,
            restored: Cell<Option<u64>>,
            selection: Rc<MenuSelectionCalls>,
        }
        struct Controls(Rc<Trace>, SelectControlEngine);
        impl ISelectControlEngine for Controls {
            fn HandleEvent(
                &self,
                input: &SelectControlInput<'_>,
                event: SelectControlEvent<'_>,
            ) -> bool {
                if let SelectControlEvent::Keyboard(key) = &event {
                    self.0.keys.borrow_mut().push((input.node, key.key.clone()));
                    // Swallow one real navigation key. A fallback would move selection.
                    if key.key == "End" {
                        return true;
                    }
                }
                self.1.HandleEvent(input, event)
            }
            fn SelectAll(&self, input: &SelectControlInput<'_>) -> bool {
                self.1.SelectAll(input)
            }
            fn StopAutoscroll(&self, input: &SelectControlInput<'_>) {
                self.1.StopAutoscroll(input);
            }
            fn ListItemsChanged(
                &self,
                state: &SelectControlState,
                node: u64,
                removed_option: Option<u64>,
            ) {
                self.1.ListItemsChanged(state, node, removed_option);
            }
            fn DidBlur(
                &self,
                state: &SelectControlState,
                document: &InteractionDocument,
                node: u64,
            ) {
                self.0.blur.set(Some(node));
                self.1.DidBlur(state, document, node);
            }
            fn UpdatePopup(
                &self,
                input: &SelectControlInput<'_>,
                previous: &interaction::embedder::popup::PopupMenuRequest,
            ) -> Option<interaction::embedder::popup::PopupMenuRequest> {
                self.1.UpdatePopup(input, previous)
            }
            fn PopupDidClose(&self, input: &SelectControlInput<'_>, close: PopupMenuClose) {
                self.1.PopupDidClose(input, close);
            }
            fn RefreshTextStyleAndContent(&self, input: &SelectControlInput<'_>) {
                self.1.RefreshTextStyleAndContent(input);
            }
            fn FinishParsingChildren(&self, input: &SelectControlInput<'_>) {
                self.1.FinishParsingChildren(input);
            }
            fn Reset(&self, input: &SelectControlInput<'_>) {
                self.0.reset.set(Some(input.node));
                self.1.Reset(input);
            }
            fn SaveFormControlState(&self, input: &SelectControlInput<'_>) -> Vec<Rc<[u16]>> {
                self.0.saved.set(Some(input.node));
                self.1.SaveFormControlState(input)
            }
            fn RestoreFormControlState(&self, input: &SelectControlInput<'_>, state: &[Rc<[u16]>]) {
                self.0.restored.set(Some(input.node));
                self.1.RestoreFormControlState(input, state);
            }
        }

        let context = crate::BrowserContext::default();
        let trace = Rc::new(Trace::default());
        let create_page = || {
            let mut config = PageConfig::new(
                &context,
                320.,
                200.,
                PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
            );
            config.scripts = ScriptConfig::Enabled;
            config.rendering.interaction = Some(
                InteractionComponents {
                    default_actions: Some(Rc::new(crate::DefaultActionEngine::new(
                        Box::new(crate::ActivationEngine::default()),
                        Box::new(crate::FormValidationEngine),
                        Box::new(crate::FormSubmissionEngine),
                        Box::new(crate::FormDataEngine),
                        Box::new(crate::FormResetEngine),
                        Box::new(crate::FormHistoryEngine),
                        Box::new(crate::TemporalInputEngine),
                        Box::new(crate::SpinButtonEngine),
                        Box::new(crate::RangeInputEngine),
                        Box::new(crate::KeyboardDefaultEngine),
                        Box::new(crate::AnchorEngine),
                        Box::new(crate::PickerEngine::default()),
                        Box::new(crate::PopupEngine::default()),
                        Box::new(Controls(
                            trace.clone(),
                            SelectControlEngine::new(
                                Box::new(crate::SelectPopupEngine),
                                Box::new(MenuSelection(trace.selection.clone())),
                                Box::new(crate::ListBoxSelectionEngine),
                                Box::new(crate::OptionSelectionEngine),
                            ),
                        )),
                        Box::new(crate::ValidationMessageEngine::default()),
                    ))),
                    ..Default::default()
                }
                .into(),
            );
            let mut page = Page::new(config).unwrap();
            page.ParseDocumentSource(concat!(
                "<!doctype html><form><select id=fruit name=fruit>",
                "<option selected>Apple</option><option disabled>Banana</option>",
                "<option>Cherry</option><option>Date</option></select>",
                "<button type=reset id=reset>Reset</button></form>",
            ))
            .unwrap();
            page.RunTask().unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            page
        };
        let mut page = create_page();
        let focus = page
            .Evaluate(
                "document.getElementById('fruit').focus()",
                "test:focus-select",
            )
            .unwrap();
        assert!(focus.Succeeded(), "{:?}", focus.exception);
        let select = id(&page.state, "fruit");
        let document = page.MainDocument().engines.document.Handle();
        let frame = page.state.RootInteraction().unwrap();
        let clock = frame.Query().EventClock();
        let key = |kind: &str, name: &str, key_code: u32, char_code: u32| {
            let init = KeyboardEventInit {
                key: name.into(),
                key_code,
                char_code,
                ..Default::default()
            };
            let event = KeyboardEvent::CreateWithInitializer(false, kind, &init, clock.as_ref());
            frame.DispatchNativeDOMEvent(EventRef::new(event), select, &document);
        };
        let selected = || {
            let owner = document.borrow();
            let d = owner.GetDocument();
            let index = d.FindNodeById(select).unwrap();
            d.SelectCollection(index)
                .OptionNodeIds()
                .iter()
                .position(|id| d.OptionSelected(d.FindNodeById(*id).unwrap()))
        };
        key("keydown", "End", 35, 0);
        assert_eq!(selected(), Some(0));
        trace.selection.selected.take();
        trace.selection.label.take();
        key("keydown", "ArrowDown", 40, 0);
        assert_eq!(selected(), Some(2));
        assert_eq!(trace.selection.selected.take(), Some(select));
        assert_eq!(trace.selection.label.take(), Some(select));
        // Only the menu child consumes Home. A concrete fallback selects Apple.
        key("keydown", "Home", 36, 0);
        assert_eq!(trace.selection.home.take(), Some(select));
        assert_eq!(selected(), Some(2));
        assert_eq!(trace.selection.selected.get(), None);
        key("keypress", "d", 100, 100);
        assert_eq!(trace.selection.selected.take(), Some(select));
        assert_eq!(selected(), Some(3));
        assert_eq!(
            trace.keys.take(),
            [
                (select, "End".into()),
                (select, "ArrowDown".into()),
                (select, "Home".into()),
                (select, "d".into()),
            ]
        );
        let history = navigation_history::HistoryItemOwner::Create();
        let source = page.MainDocument();
        history.SetDocumentStateOwner(source.form_controller.get().unwrap().ControlStates());
        trace.saved.take();
        let snapshot = history.Snapshot();
        assert_eq!(trace.saved.take(), Some(select));

        let result = page
            .Evaluate(
                "document.getElementById('fruit').blur();document.getElementById('reset').click()",
                "test:reset-select",
            )
            .unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(trace.blur.take(), Some(select));
        assert_eq!(trace.reset.take(), Some(select));
        assert_eq!(selected(), Some(0));

        // Restore into another Document. Only the serialized option value
        // and list index survive. The old select has already been reset.
        let restored = create_page();
        let target = restored.MainDocument();
        let controller = target.form_controller.get().unwrap();
        let item = navigation_history::HistoryItemOwner::Restore(&snapshot);
        controller.SetStateForNewControls(&item.DocumentState());
        trace.selection.label.take();
        controller.RestoreImmediately().unwrap();
        let fruit = id(&restored.state, "fruit");
        assert_eq!(trace.restored.take(), Some(fruit));
        assert_eq!(trace.selection.label.take(), Some(fruit));
        let owner = target.engines.document.borrow();
        let d = owner.GetDocument();
        let options = d.SelectCollection(d.FindNodeById(fruit).unwrap());
        assert!(d.OptionSelected(d.FindNodeById(options.OptionNodeIds()[3]).unwrap()));
        assert_eq!(selected(), Some(0));
    });
}

#[test]
fn summary_activation_and_details_toggle_share_the_live_document() {
    crate::test_thread::run(|| {
        use crate::{
            DetailsOpenChange, DetailsToggleEngine, IDetailsToggleEngine, ISummaryActivationEngine,
            PopupContext, SummaryAction, SummaryActivationEngine, SummaryActivationInput,
        };
        use interaction::embedder::popup::PointerDomError;
        #[derive(Default)]
        struct Trace {
            skip_summary: Cell<bool>,
            skip_queue: Cell<bool>,
            skipped: Cell<Option<u64>>,
            writes: RefCell<Vec<DetailsOpenChange>>,
            deliveries: RefCell<Vec<(u64, bool)>>,
        }
        struct Summaries(Rc<Trace>);
        impl ISummaryActivationEngine for Summaries {
            fn Action(&self, input: &SummaryActivationInput<'_>) -> SummaryAction {
                if self.0.skip_summary.take() {
                    self.0.skipped.set(Some(input.summary));
                    return SummaryAction::Ignore;
                }
                SummaryActivationEngine.Action(input)
            }
        }
        struct Details(Rc<Trace>);
        impl IDetailsToggleEngine for Details {
            fn OpenChanged(
                &self,
                frame: &PopupContext<'_>,
                change: DetailsOpenChange,
            ) -> Result<(), PointerDomError> {
                self.0.writes.borrow_mut().push(change);
                if self.0.skip_queue.take() {
                    return Ok(());
                }
                DetailsToggleEngine.OpenChanged(frame, change)
            }
            fn DispatchPending(&self, frame: &PopupContext<'_>, node: u64, by_parser: bool) {
                self.0.deliveries.borrow_mut().push((node, by_parser));
                DetailsToggleEngine.DispatchPending(frame, node, by_parser);
            }
        }
        let context = crate::BrowserContext::default();
        let trace = Rc::new(Trace::default());
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        config.scripts = ScriptConfig::Enabled;
        config.rendering.interaction = Some(
            InteractionComponents {
                default_actions: Some(Rc::new(crate::DefaultActionEngine::new(
                    Box::new(crate::ActivationEngine::new(
                        Box::new(crate::CheckableActivationEngine),
                        Box::new(crate::LabelActivationEngine),
                        Box::new(crate::KeyboardActivationEngine::default()),
                        Box::new(Summaries(trace.clone())),
                    )),
                    Box::new(crate::FormValidationEngine),
                    Box::new(crate::FormSubmissionEngine),
                    Box::new(crate::FormDataEngine),
                    Box::new(crate::FormResetEngine),
                    Box::new(crate::FormHistoryEngine),
                    Box::new(crate::TemporalInputEngine),
                    Box::new(crate::SpinButtonEngine),
                    Box::new(crate::RangeInputEngine),
                    Box::new(crate::KeyboardDefaultEngine),
                    Box::new(crate::AnchorEngine),
                    Box::new(crate::PickerEngine::default()),
                    Box::new(crate::PopupEngine::new(
                        Box::new(crate::CloseWatcherEngine),
                        Box::new(crate::DialogEngine),
                        Box::new(crate::PopoverEngine),
                        Box::new(crate::InterestEngine),
                        Box::new(crate::MenuTriangleEngine),
                        Box::new(Details(trace.clone())),
                        Box::new(crate::PopoverInvokerEngine),
                    )),
                    Box::new(crate::SelectControlEngine::default()),
                    Box::new(crate::ValidationMessageEngine::default()),
                ))),
                ..Default::default()
            }
            .into(),
        );
        let mut page = Page::new(config).unwrap();
        page.ParseDocumentSource(concat!(
            "<!doctype html><details id=box><summary id=heading>",
            "<span id=word>Heading</span><button id=button type=button>Button</button>",
            "<label><span id=inner>Label</span></label></summary>",
            "<summary id=other>Other</summary>Content</details>",
            "<details open id=initial><summary>Parsed</summary></details>",
            "<script>var parsedToggles = [];",
            "document.getElementById('initial').addEventListener('toggle', function(e) {",
            "parsedToggles.push(e.oldState + '-' + e.newState);",
            "if (parsedToggles.length === 1) this.removeAttribute('open');",
            "});</script>",
        ))
        .unwrap();
        page.RunTask().unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let node = id(&page.state, "box");
        let heading = id(&page.state, "heading");
        let run = |page: &mut Page, script: &str| {
            let result = page.Evaluate(script, "test:details").unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
        };
        let drain = |page: &mut Page| {
            for _ in 0..4 {
                page.RunTask().unwrap();
            }
        };
        // The parser opens this element before insertion. Its listener
        // closes it through a script mutation, which posts a separate task.
        let initial = id(&page.state, "initial");
        drain(&mut page);
        assert_eq!(
            trace.writes.take(),
            [
                DetailsOpenChange {
                    node: initial,
                    was_open: false,
                    open: true,
                    by_parser: true,
                },
                DetailsOpenChange {
                    node: initial,
                    was_open: true,
                    open: false,
                    by_parser: false,
                },
            ]
        );
        assert_eq!(trace.deliveries.take(), [(initial, true), (initial, false)]);
        run(
            &mut page,
            "if (parsedToggles.join() !== 'closed-open,open-closed') throw new Error(parsedToggles)",
        );
        assert!(!page.MainDocument().engines.document.Handle().borrow()
            .GetDocument().DetailsToggleDuringParsing());

        trace.skip_summary.set(true);
        run(
            &mut page,
            r#"
            var box = document.getElementById('box'), toggles = [];
            var clickPart = id => document.getElementById(id).click();
            box.addEventListener('toggle', event => {
                toggles.push(event.oldState + '-' + event.newState);
                if (toggles.length === 1) box.removeAttribute('open');
            });
            clickPart('heading');
            if (box.hasAttribute('open')) throw new Error('summary policy bypass');
            clickPart('other');
            clickPart('button');
            clickPart('inner');
        "#,
        );
        assert_eq!(trace.skipped.get(), Some(heading));
        assert!(
            trace.writes.borrow().is_empty(),
            "{:?}",
            trace.writes.borrow()
        );

        // A rejected notification must leave the synchronous DOM change intact.
        trace.skip_queue.set(true);
        run(
            &mut page,
            "clickPart('word'); if (!box.hasAttribute('open')) throw new Error('descendant')",
        );
        assert_eq!(
            trace.writes.take(),
            [DetailsOpenChange {
                node,
                was_open: false,
                open: true,
                by_parser: false,
            }]
        );
        drain(&mut page);
        assert!(trace.deliveries.borrow().is_empty());
        run(
            &mut page,
            r#"
            box.removeAttribute('open');
            clickPart('heading');
            if (!box.hasAttribute('open') || toggles.length) throw new Error('early toggle');
        "#,
        );
        assert_eq!(
            trace
                .writes
                .take()
                .iter()
                .map(|change| change.open)
                .collect::<Vec<_>>(),
            [false, true]
        );
        drain(&mut page);
        run(
            &mut page,
            r#"
            if (toggles.join() !== 'open-open,open-closed' || box.hasAttribute('open'))
                throw new Error('coalesced and reentrant toggle ' + toggles);
        "#,
        );
        assert_eq!(trace.deliveries.take(), [(node, false), (node, false)]);
        let document = page.MainDocument().engines.document.Handle();
        assert!(!document
            .borrow()
            .GetDocument()
            .PopupLifecycleState()
            .details
            .contains_key(&node));
    });
}

#[test]
fn activation_retains_each_click_and_handles_text_input_before_listeners() {
    crate::test_thread::run(|| {
        use crate::{
            ActivationEngine, ActivationInput, ActivationTarget, ClickHandlingState,
            CheckableActivationEngine, CheckableInput, ICheckableActivationEngine,
            ILabelActivationEngine, LabelActivationEngine, LabelActivationInput,
            IKeyboardActivationEngine, KeyboardActivationEngine, KeyboardActivationInput,
            KeyboardActivationResult, KeyboardActivationTarget, IRadioNavigationEngine,
            RadioNavigationEngine, RadioNavigationInput,
            FormSubmissionEngine, FormSubmissionTrigger, IActivationEngine, IFormSubmissionEngine,
        };
        use interaction::events::TextEvent;
        #[derive(Default)]
        struct Trace {
            before: std::cell::RefCell<Vec<u64>>,
            after: std::cell::RefCell<Vec<u64>>,
            completed: RefCell<Vec<u64>>,
            skip_toggle: Cell<bool>,
            consume_label: Cell<bool>,
            blocked_label: Cell<Option<u64>>,
            block_key: Cell<bool>,
            block_arrow: Cell<bool>,
            targets: RefCell<Vec<KeyboardActivationTarget>>,
            radios: RefCell<Vec<u64>>,
            submits: std::cell::RefCell<Vec<(FormSubmissionTrigger, Option<u64>)>>,
        }
        struct Activation(Rc<Trace>, ActivationEngine);
        impl IActivationEngine for Activation {
            fn HasActivationBehavior(&self, node: u64, target: ActivationTarget) -> bool {
                self.1.HasActivationBehavior(node, target)
            }
            fn LegacyPreActivationBehavior(&self, input: &ActivationInput<'_>) -> Option<ClickHandlingState> {
                self.0.before.borrow_mut().push(input.node);
                self.1.LegacyPreActivationBehavior(input)
            }
            fn RunActivationBehavior(&self, input: &ActivationInput<'_>, state: &ClickHandlingState) {
                self.0.after.borrow_mut().push(input.node);
                self.1.RunActivationBehavior(input, state);
            }
            fn HandleSummary(&self, input: &crate::SummaryActivationInput<'_>) -> bool {
                self.1.HandleSummary(input)
            }
            fn HandleLabelClick(&self, input: &LabelActivationInput<'_>) -> bool {
                self.1.HandleLabelClick(input)
            }
            fn HandleKey(&self, input: &KeyboardActivationInput<'_>) -> KeyboardActivationResult {
                self.1.HandleKey(input)
            }
        }
        struct Keys(Rc<Trace>, KeyboardActivationEngine);
        impl IKeyboardActivationEngine for Keys {
            fn HandleKey(&self, input: &KeyboardActivationInput<'_>) -> KeyboardActivationResult {
                self.0.targets.borrow_mut().push(input.target);
                if self.0.block_key.take() {
                    return KeyboardActivationResult::Handled;
                }
                self.1.HandleKey(input)
            }
        }
        struct Radios(Rc<Trace>);
        impl IRadioNavigationEngine for Radios {
            fn Destination(&self, input: &RadioNavigationInput<'_>) -> Option<u64> {
                self.0.radios.borrow_mut().push(input.node);
                if self.0.block_arrow.take() {
                    return None;
                }
                RadioNavigationEngine.Destination(input)
            }
        }
        struct Checks(Rc<Trace>);
        impl ICheckableActivationEngine for Checks {
            fn WillDispatchClick(&self, input: &CheckableInput<'_>) -> Option<ClickHandlingState> {
                if self.0.skip_toggle.take() {
                    return None;
                }
                CheckableActivationEngine.WillDispatchClick(input)
            }
            fn DidDispatchClick(&self, input: &CheckableInput<'_>, state: &ClickHandlingState) {
                self.0.completed.borrow_mut().push(input.node);
                CheckableActivationEngine.DidDispatchClick(input, state);
            }
        }
        struct Labels(Rc<Trace>);
        impl ILabelActivationEngine for Labels {
            fn HandleClick(&self, input: &LabelActivationInput<'_>) -> bool {
                if self.0.consume_label.take() {
                    self.0.blocked_label.set(Some(input.label));
                    return true;
                }
                LabelActivationEngine.HandleClick(input)
            }
        }
        struct Submission(Rc<Trace>);
        impl IFormSubmissionEngine for Submission {
            fn Submit(&self, input: &crate::FormSubmissionInput<'_>) -> Result<(), crate::RequestSubmitError> {
                self.0.submits.borrow_mut().push((input.trigger, input.submitter));
                FormSubmissionEngine.Submit(input)
            }
        }
        let trace = Rc::new(Trace::default());
        let context = crate::BrowserContext::default();
        let mut config = PageConfig::new(
            &context, 320., 200., PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        config.scripts = ScriptConfig::Enabled;
        config.rendering.interaction = Some(InteractionComponents {
            default_actions: Some(Rc::new(crate::DefaultActionEngine::new(
                Box::new(Activation(trace.clone(), ActivationEngine::new(
                    Box::new(Checks(trace.clone())),
                    Box::new(Labels(trace.clone())),
                    Box::new(Keys(trace.clone(), KeyboardActivationEngine::new(
                        Box::new(Radios(trace.clone())),
                    ))),
                    Box::new(crate::SummaryActivationEngine),
                ))),
                Box::new(crate::FormValidationEngine),
                Box::new(Submission(trace.clone())),
                Box::new(crate::FormDataEngine),
                Box::new(crate::FormResetEngine),
                Box::new(crate::FormHistoryEngine),
                Box::new(crate::TemporalInputEngine),
                Box::new(crate::SpinButtonEngine),
                Box::new(crate::RangeInputEngine),
                Box::new(crate::KeyboardDefaultEngine),
                Box::new(crate::AnchorEngine),
                Box::new(crate::PickerEngine::default()),
                Box::new(crate::PopupEngine::default()),
                Box::new(crate::SelectControlEngine::default()),
                Box::new(crate::ValidationMessageEngine::default()),
            ))),
            ..Default::default()
        }.into());
        let mut page = Page::new(config).unwrap();
        page.ParseDocumentSource(concat!(
            "<!doctype html><input id=outer type=checkbox><input id=inner type=checkbox>",
            "<input id=first type=radio name=g checked><input id=second type=radio name=g>",
            "<label id=caption for=flag><span id=word>Flag</span>",
            "<button type=button id=nested>Nested</button></label>",
            "<input id=flag type=checkbox><input id=next type=checkbox>",
            "<label id=wrap><input id=wrapped type=checkbox></label>",
            "<button id=push type=button>Push</button><input type=button id=buttonInput>",
            "<details id=box><summary id=heading>Heading</summary>Content</details>",
            "<input type=checkbox id=checkKey>",
            "<div id=group><input type=radio name=arrows id=from checked>",
            "<input type=radio name=arrows disabled><input type=radio name=arrows hidden>",
            "<form><input type=radio name=arrows></form><input type=radio name=other>",
            "<input type=radio name=arrows id=middle><input type=radio name=arrows id=last dir=rtl></div>",
            "<form method=dialog><input id=query><button commandfor=outer>Skip</button>",
            "<button id=go>Go</button></form>",
        )).unwrap();
        page.RunTask().unwrap();
        let result = page.Evaluate(r#"
            const outerBox = document.getElementById('outer');
            const innerBox = document.getElementById('inner');
            let during = false;
            outerBox.indeterminate = true;
            outerBox.addEventListener('click', event => {
                during = outerBox.checked && !outerBox.indeterminate;
                innerBox.click();
                event.preventDefault();
            });
            outerBox.click();
            if (!during || outerBox.checked || !outerBox.indeterminate || !innerBox.checked)
                throw new Error('nested click lost the outer rollback state');
            const firstRadio = document.getElementById('first');
            const secondRadio = document.getElementById('second');
            secondRadio.addEventListener('click', event => event.preventDefault());
            secondRadio.click();
            if (!firstRadio.checked || secondRadio.checked)
                throw new Error('canceled radio did not restore its group');
        "#, "test:input-activation").unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        let outer = id(&page.state, "outer");
        let inner = id(&page.state, "inner");
        let radio = id(&page.state, "second");
        assert_eq!(trace.before.take(), [outer, inner, radio]);
        assert_eq!(trace.after.take(), [inner, outer, radio]);
        assert_eq!(trace.completed.take(), [inner, outer, radio]);

        // Each child can independently suppress its part of a real click.
        trace.consume_label.set(true);
        trace.skip_toggle.set(true);
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let result = page.Evaluate(r#"
            const caption = document.getElementById('caption');
            const flagBox = document.getElementById('flag');
            const nextBox = document.getElementById('next');
            const nestedButton = document.getElementById('nested');
            const wrappedBox = document.getElementById('wrapped');
            let flagClicks = 0;
            flagBox.addEventListener('click', () => flagClicks++);
            caption.click();
            if (flagClicks || flagBox.checked) throw new Error('label bypass');
            flagBox.click();
            if (flagClicks !== 1 || flagBox.checked) throw new Error('checkable bypass');
        "#, "test:activation-replacements").unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(trace.blocked_label.take(), Some(id(&page.state, "caption")));
        assert!(trace.completed.take().is_empty());

        let result = page.Evaluate(r#"
            nestedButton.addEventListener('click', () => document.body.appendChild(nestedButton));
            nestedButton.click();
            if (flagClicks !== 1) throw new Error('lost interactive path');
            document.getElementById('word').click();
            if (!flagBox.checked || flagClicks !== 2) throw new Error('label did not forward');
            if (document.activeElement !== flagBox) throw new Error('label did not focus');
            wrappedBox.click();
            if (!wrappedBox.checked) throw new Error('control click forwarded twice');
            caption.addEventListener('click', () => caption.setAttribute('for', 'next'));
            caption.click();
            if (!nextBox.checked || flagClicks !== 2) throw new Error('stale label control');
        "#, "test:label-activation").unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(trace.completed.take(), [
            id(&page.state, "flag"), id(&page.state, "wrapped"), id(&page.state, "next"),
        ]);
        trace.before.take();
        trace.after.take();

        // The native newline TextEvent used to skip the input activation
        // hook entirely. Its default then re-enters via the form's button.
        let query = id(&page.state, "query");
        let go = id(&page.state, "go");
        let frame = page.state.RootInteraction().unwrap();
        let document = page.MainDocument().engines.document.Handle();
        let mut text = TextEvent::Create(frame.Query().EventClock().as_ref());
        text.initTextEvent("textInput", true, true, None, &[10]);
        frame.DispatchNativeDOMEvent(EventRef::new(text), query, &document);
        assert_eq!(trace.before.take(), [query]);
        assert!(trace.after.take().is_empty());
        assert_eq!(trace.submits.take(), [
            (FormSubmissionTrigger::Implicit { from_trigger: true }, None),
            (FormSubmissionTrigger::Activation, Some(go)),
        ]);

        // The same injected key policy serves HTMLElement and InputTypeView.
        // A new Window invocation scope allows the simulated clicks to run JS.
        use interaction::events::{KeyboardEvent, KeyboardEventInit};
        use KeyboardActivationTarget::*;
        let run = |page: &mut Page, script: &str| {
            let result = page.Evaluate(script, "test:keyboard-activation").unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
        };
        run(&mut page, r#"
            var activationClicks = [];
            for (const name of ['push','buttonInput','heading','checkKey','from','middle','last']) {
                document.getElementById(name).addEventListener('click', () => activationClicks.push(name));
            }
        "#);
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let key = |page: &Page, tag: &str, kind: &str, name: &str, code: u32, ctrl: bool| {
            let mut init = KeyboardEventInit {
                key: name.into(),
                key_code: code,
                char_code: if kind == "keypress" { code } else { 0 },
                ..Default::default()
            };
            init.event_modifier_init.ctrl_key = ctrl;
            let event = EventRef::new(KeyboardEvent::CreateWithInitializer(
                false, kind, &init, frame.Query().EventClock().as_ref(),
            ));
            let node = id(&page.state, tag);
            let window = page.MainWindow().unwrap();
            window.WithHostRuntime(&mut |host| {
                window.interaction.WithScriptRuntime(host, |engine| {
                    engine.DispatchNativeDOMEvent(event.clone(), node, &document);
                });
            }).unwrap();
            let handled = event.borrow().BaseEvent().DefaultHandled();
            handled
        };
        trace.block_key.set(true);
        assert!(key(&page, "push", "keypress", "Enter", 13, false));
        run(&mut page, "if (activationClicks.length) throw new Error('key bypass')");
        assert!(key(&page, "push", "keypress", "Enter", 13, false));
        assert!(key(&page, "buttonInput", "keypress", "Enter", 13, false));
        assert!(key(&page, "heading", "keypress", "Enter", 13, false));
        assert!(!key(&page, "checkKey", "keydown", " ", 32, false));
        assert!(key(&page, "checkKey", "keypress", " ", 32, false));
        assert!(key(&page, "checkKey", "keyup", " ", 32, false));
        assert_eq!(trace.targets.take(), [Button, Button, ClickableInput, Summary, Checkbox, Checkbox, Checkbox]);
        run(&mut page, r#"
            if (activationClicks.join() !== 'push,buttonInput,heading,checkKey')
                throw new Error('keyboard clicks ' + activationClicks);
            if (!document.getElementById('box').hasAttribute('open') || !document.getElementById('checkKey').checked)
                throw new Error('keyboard effects');
            activationClicks.length = 0;
            var group = document.getElementById('group');
            var lastRadio = document.getElementById('last');
            var middleRadio = document.getElementById('middle');
            group.insertBefore(lastRadio, middleRadio);
        "#);
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();

        // DOM order is now from, last, middle. Ctrl bypasses navigation.
        // Reject the first unmodified arrow in the installed radio child.
        let from = id(&page.state, "from");
        let last = id(&page.state, "last");
        let middle = id(&page.state, "middle");
        key(&page, "from", "keydown", "ArrowRight", 39, true);
        assert!(trace.radios.borrow().is_empty());
        trace.block_arrow.set(true);
        key(&page, "from", "keydown", "ArrowRight", 39, false);
        assert_eq!(trace.radios.take(), [from]);
        run(&mut page, "if (activationClicks.length) throw new Error('radio bypass')");
        assert!(key(&page, "from", "keydown", "ArrowRight", 39, false));
        run(&mut page, "if (!lastRadio.checked || document.activeElement !== lastRadio) throw new Error('radio order ' + activationClicks)");
        assert!(key(&page, "last", "keydown", "ArrowLeft", 37, false));
        run(&mut page, "if (!middleRadio.checked) throw new Error('RTL navigation ' + activationClicks)");
        assert!(key(&page, "middle", "keydown", "ArrowDown", 40, false));
        assert!(key(&page, "from", "keydown", "ArrowUp", 38, false));
        key(&page, "middle", "keydown", " ", 32, false);
        key(&page, "middle", "keyup", " ", 32, false);
        assert_eq!(trace.radios.take(), [from, last, middle, from]);
        run(&mut page, r#"
            if (!middleRadio.checked || document.activeElement !== middleRadio ||
                activationClicks.join() !== 'last,middle,from,middle')
                throw new Error('radio wrap ' + activationClicks);
        "#);
    });
}

#[test]
fn request_submit_reports_the_installed_engines_decision_to_script() {
    crate::test_thread::run(|| {
        use crate::{FormSubmissionTrigger, IFormSubmissionEngine, RequestSubmitError};
        struct Submissions(Rc<std::cell::RefCell<Vec<(FormSubmissionTrigger, Option<u64>)>>>);
        impl IFormSubmissionEngine for Submissions {
            fn Submit(&self, input: &crate::FormSubmissionInput<'_>) -> Result<(), RequestSubmitError> {
                self.0.borrow_mut().push((input.trigger, input.submitter));
                crate::FormSubmissionEngine.Submit(input)
            }
        }

        let calls = Rc::new(std::cell::RefCell::new(Vec::new()));
        let context = crate::BrowserContext::default();
        let mut config = PageConfig::new(
            &context, 320., 200., PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        config.scripts = ScriptConfig::Enabled;
        config.rendering.interaction = Some(InteractionComponents {
            default_actions: Some(Rc::new(crate::DefaultActionEngine::new(
                Box::new(crate::ActivationEngine::default()),
                Box::new(crate::FormValidationEngine),
                Box::new(Submissions(calls.clone())),
                Box::new(crate::FormDataEngine),
                Box::new(crate::FormResetEngine),
                Box::new(crate::FormHistoryEngine),
                Box::new(crate::TemporalInputEngine),
                Box::new(crate::SpinButtonEngine),
                Box::new(crate::RangeInputEngine),
                Box::new(crate::KeyboardDefaultEngine),
                Box::new(crate::AnchorEngine),
                Box::new(crate::PickerEngine::default()),
                Box::new(crate::PopupEngine::default()),
                Box::new(crate::SelectControlEngine::default()),
                Box::new(crate::ValidationMessageEngine::default()),
            ))),
            ..Default::default()
        }.into());
        let mut page = Page::new(config).unwrap();
        page.ParseDocumentSource(concat!(
            "<!doctype html><form id=order method=dialog>",
            "<button id=cmd command='--edit'>Edit</button>",
            "<button id=target commandfor=order>Command</button>",
            "<button id=send type=submit>Send</button></form>",
            "<button id=outside type=submit>Other</button>",
        )).unwrap();
        page.RunTask().unwrap();
        let result = page.Evaluate(r#"
            const form = document.getElementById('order');
            function expectError(id, name) {
                try { form.requestSubmit(document.getElementById(id)); }
                catch (error) {
                    if (error.name === name) return;
                    throw error;
                }
                throw new Error(id + ' should have thrown ' + name);
            }
            const target = document.getElementById('target');
            const send = document.getElementById('send');
            if (target.type !== 'button' || target.willValidate || !send.matches(':default'))
                throw new Error('commandfor selected as the default submit button');
            expectError('cmd', 'TypeError');
            expectError('target', 'TypeError');
            expectError('outside', 'NotFoundError');
            let submits = 0;
            form.addEventListener('submit', event => { submits++; event.preventDefault(); });
            target.type = 'SuBmIt';
            if (target.type !== 'submit' || !target.willValidate || !target.matches(':default'))
                throw new Error('explicit submit type ignored');
            form.requestSubmit(target);
            target.removeAttribute('type');
            if (target.type !== 'button' || !send.matches(':default'))
                throw new Error('removing type did not restore the command button');
            send.setAttribute('commandfor', 'order');
            form.requestSubmit(send);
            form.submit(document.getElementById('cmd'));
            if (submits !== 2) throw new Error('submit count ' + submits);
        "#, "test:request-submit").unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(calls.take(), [
            (FormSubmissionTrigger::Request, Some(id(&page.state, "cmd"))),
            (FormSubmissionTrigger::Request, Some(id(&page.state, "target"))),
            (FormSubmissionTrigger::Request, Some(id(&page.state, "outside"))),
            (FormSubmissionTrigger::Request, Some(id(&page.state, "target"))),
            (FormSubmissionTrigger::Request, Some(id(&page.state, "send"))),
            (FormSubmissionTrigger::Script, None),
        ]);
    });
}

struct Selection(Rc<Calls>);
impl ISelectionEngine for Selection {
    fn SetControlRange(
        &self,
        ctx: &crate::ControlSelectionContext<'_>,
        _range: interaction::queries::TextControlSelectionSnapshot,
    ) -> bool {
        self.0.control.set(Some((ctx.node, ctx.source)));
        true
    }
    fn PositionForPoint(
        &self,
        geometry: &crate::SelectionGeometry<'_>,
        hit: crate::SelectionHit<'_>,
    ) -> Option<HitTestPositionData> {
        assert!(geometry.FrameId().is_some());
        self.0.hit.set(hit.Node());
        self.0.position.get()
    }
    fn CaretPosition(
        &self,
        geometry: &crate::SelectionGeometry<'_>,
        node: dom::Node,
        _query: CaretPositionQuery,
    ) -> Option<HitTestPositionData> {
        assert!(geometry.FrameId().is_some());
        self.0.boundary.set(Some(node));
        None
    }

    fn WithLayoutSelection(
        &self,
        _frame: &Interaction<'_>,
        document: &dom::Document,
        read: &mut crate::LayoutSelectionVisitor<'_>,
    ) {
        self.0.prepaint.set(std::ptr::from_ref(document));
        read(None);
    }
    fn DidUpdateCharacterData(
        &self,
        ctx: &ObservedDocument<'_>,
        _node: usize,
        _offset: usize,
        _old_length: usize,
        _new_length: usize,
    ) {
        self.0.observed.set(std::ptr::from_ref(ctx.document));
    }
    fn Attach(&self, _ctx: AttachedFrame<'_>) {
        self.0.attached.set(self.0.attached.get() + 1);
    }
    fn Detach(&self, _id: InteractionFrameId) {
        self.0.detached.set(self.0.detached.get() + 1);
    }
    fn MoveHandle(&self, _frame: &Interaction<'_>, _edit: SelectionEdit) {
        self.0.moves.set(self.0.moves.get() + 1);
    }
    fn Text(&self, _frame: &Interaction<'_>) -> Vec<u16> {
        vec![self.0.moves.get() as u16]
    }
}

struct Scroll(Rc<Calls>);
impl IScrollingEngine for Scroll {
    fn SetProgrammaticScrollOffset(
        &self,
        _frame: InteractionFrameId,
        _node: u64,
        _offset: gfx::Vector2dF,
        _smooth: bool,
        _source: ScrollSourceType,
    ) {
        self.0.scrolls.set(self.0.scrolls.get() + 1);
    }
}

#[test]
fn reduced_interaction_binds_patterns_before_and_after_a_validity_query() {
    use interaction::forms::{ScriptRegexp, ScriptRegexpFactory};
    use interaction::mutation::InteractionBinding;

    // A compiled pattern captures its engine's decision. Replacing the engine
    // must invalidate cached patterns even for a retained Window query.
    struct Pattern(bool);
    impl ScriptRegexp for Pattern {
        fn IsValid(&self) -> bool {
            true
        }
        fn ExceptionMessage(&self) -> String {
            String::new()
        }
        fn Match(&self, value: &[u16], _: usize) -> (i32, usize) {
            if self.0 { (0, value.len()) } else { (-1, 0) }
        }
    }
    impl ScriptRegexpFactory for Pattern {
        fn CreateUnicodeSetsCaseSensitive(&self, _: &[u16]) -> Rc<dyn ScriptRegexp> {
            Rc::new(Pattern(self.0))
        }
        fn InvalidPatternConsoleMessage(&self, _: &[u16], _: &str) {
            panic!("expected a valid pattern");
        }
        fn EnsureEmailRegexp(&self) -> Rc<dyn ScriptRegexp> {
            panic!("text input must not compile an email pattern");
        }
    }

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let components = InteractionComponents {
            gesture_detection: None,
            handling: None,
            hit_testing: None,
            scrolling: None,
            focus: None,
            selection: None,
            editing: None,
            default_actions: None,
        };
        let config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(
                &context.memory_allocator,
                context.options.fonts.render,
                Some(components.into()),
            ),
        );
        let mut page = Page::new(config).unwrap();
        page.ParseDocumentSource("<!doctype html><input id=code pattern=x value=x>").unwrap();
        page.RunTask().unwrap();
        let frame = page.state.RootInteraction().unwrap();
        let document = page.MainDocument().engines.document.Handle();
        let input = id(&page.state, "code");
        let bind = |accept| {
            assert!(frame.Bind(InteractionBinding::ValidationPatternEngine(Rc::new(Pattern(accept)))));
        };
        bind(false);
        let query = frame.Query().FormValidation();
        let mismatch = || query.ControlValidity(&document, input).unwrap().validity.pattern_mismatch;
        assert!(mismatch());
        bind(true);
        assert!(!mismatch());
        assert!(page.MainDocument().form_controller.get().is_none());
    });
}

#[test]
fn reduced_interaction_reuses_components_across_document_turns() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Rc::new(Calls::default());
        let components = InteractionComponents {
            gesture_detection: None,
            handling: None,
            hit_testing: Some(Box::new(crate::HitTestingEngine::default())),
            scrolling: Some(Box::new(Scroll(calls.clone()))),
            focus: None,
            selection: Some(Box::new(Selection(calls.clone()))),
            editing: None,
            default_actions: None,
        };
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, Some(components.into())),
        );
        config.rendering.document_events = Some(crate::DocumentEventEngine::new(
            Box::new(Dispatch(calls.clone())),
        ));
        let mut page = Page::new(config).unwrap();
        for color in ["red", "blue"] {
            let previous = calls.attached.get();
            page.ParseDocumentSource(&format!(
                "<!doctype html><body style='background:{color}'>Hello</body>"
            ))
            .unwrap();
            page.RunTask().unwrap();
            assert!(calls.attached.get() > previous);
            let frame = page.state.RootInteraction().unwrap();
            let document = page.MainDocument().engines.document.Handle();
            assert!(page.MainDocument().form_controller.get().is_none());
            {
                let mut owner = document.borrow_mut();
                let live = owner.GetDocumentMut();
                let body = live.BodyElement().unwrap();
                let text = live.CreateText("abc".into());
                live.AppendChild(body, text);
                calls.observed.set(std::ptr::null());
                live.ReplaceData(text, 1, 1, "x").unwrap();
                assert_eq!(calls.observed.get(), std::ptr::from_ref(live));
            }
            let mut pixels = vec![0u32; 320 * 200];
            page.PaintInto(320, 200, 1., &mut pixels, PixelFormat::Rgba8888, 320)
                .unwrap();
            let doc = page.MainDocument();
            let pending = &doc.editing.selections;
            calls.prepaint.set(std::ptr::null());
            pending.SetHasPendingSelection();
            crate::page::lifecycle::UpdateLifecycleToPrePaintClean(&page.state);
            assert_eq!(calls.prepaint.get(), calls.observed.get());
            assert!(!pending.LayoutSelection().HasPendingSelection());
            let engine = page.state.InteractionEngine().unwrap();
            let root = page.state.FrameTree().root;
            let scrolls = calls.scrolls.get();
            engine.ApplyPage(PageInteractionMutation::SetProgrammaticScrollOffset {
                frame: root,
                node: 1,
                offset: gfx::Vector2dF::default(),
                smooth: false,
                source_type: ScrollSourceType::kAbsoluteScroll,
            });
            assert_eq!(calls.scrolls.get(), scrolls + 1);
            let events = calls.events.get();
            let moves = calls.moves.get();
            let clock = frame.Query().EventClock();
            frame.DispatchNativeDOMEvent(
                EventRef::new(Event::CreateWithType("example", clock.as_ref())),
                0,
                &document,
            );
            assert_eq!(calls.events.get(), events + 1);
            assert_eq!(calls.moves.get(), moves + 1);
            assert_eq!(frame.Query().DOMSelectionText(), vec![(moves + 1) as u16]);
            assert!(!engine.NeedsAppearanceUpdate(root));
            assert!(frame.Query().TextInputState(&document).is_none());
            let binding =
                crate::page::frame_view_host::FrameViewHost::Binding(page.state.MainFrame())
                    .unwrap();
            calls.hit.set(None);
            assert!(engine
                .Query()
                .CaretPositionAtPoint(&binding, layout::values::Offset { x: 14., y: 14. })
                .unwrap()
                .is_none());
            let node = calls.hit.get().expect("point reaches injected selection");
            assert!(node.Index(document.borrow().GetDocument()).is_some());
            // The first page has no answer. On the second page the same
            // provider still returns the previous Document's anchor. Neither
            // case may resolve to a local caret, even when the ids coincide.
            if let Some(previous) = calls.position.get() {
                assert_eq!(previous.node.Id(), node.Id());
                assert_ne!(previous.node.ArenaId(), node.ArenaId());
            }
            use interaction::embedder::hit_test::{HitTestPositionAnchor, HitTestTextAffinity};
            calls.position.set(Some(HitTestPositionData {
                node,
                offset: 1,
                anchor: HitTestPositionAnchor::OffsetInAnchor,
                affinity: HitTestTextAffinity::Upstream,
            }));
            assert_eq!(
                engine
                    .Query()
                    .CaretPositionAtPoint(&binding, layout::values::Offset { x: 14., y: 14. })
                    .unwrap(),
                Some((node.Id(), 1))
            );
            calls.boundary.set(None);
            assert!(frame
                .EditingPositions()
                .CaretPosition(node, CaretPositionQuery::FirstInOrBefore)
                .is_none());
            assert_eq!(calls.boundary.get(), Some(node));
        }
        assert!(calls.detached.get() > 0);
        assert_eq!(calls.attached.get(), calls.detached.get() + 1);
    });
}

// The native owners still exist when the installed source declines a bind.
// Reaching around it would incorrectly dispatch the packet to those owners.
#[derive(Default)]
struct ScrollProbe {
    source: std::cell::RefCell<Option<std::rc::Weak<dyn crate::IFrameScrollInput>>>,
    bindings: Cell<usize>,
    withheld: Cell<bool>,
}

struct ProbeSource {
    native: Rc<dyn crate::IFrameScrollInput>,
    probe: Rc<ScrollProbe>,
}

impl crate::IFrameScrollInput for ProbeSource {
    fn Bind(&self) -> Option<Rc<crate::FrameScrollInput>> {
        self.probe.bindings.set(self.probe.bindings.get() + 1);
        if self.probe.withheld.get() {
            return None;
        }
        self.native.Bind()
    }
}

struct ProbeScrolling(crate::ScrollingEngine, Rc<ScrollProbe>);

impl IScrollingEngine for ProbeScrolling {
    fn Attach(&self, ctx: AttachedFrame<'_>) -> Option<Rc<dyn crate::IFrameScrollInput>> {
        let native = self.0.Attach(ctx)?;
        let source: Rc<dyn crate::IFrameScrollInput> = Rc::new(ProbeSource {
            native,
            probe: self.1.clone(),
        });
        self.1.source.replace(Some(Rc::downgrade(&source)));
        Some(source)
    }
    fn Detach(&self, id: InteractionFrameId) {
        self.0.Detach(id);
    }
    fn EnsureFrameScroll(&self, frame: crate::ScrollFrame<'_>) {
        self.0.EnsureFrameScroll(frame);
    }
    fn SetProgrammaticScrollOffset(
        &self,
        frame: InteractionFrameId,
        node: u64,
        offset: gfx::Vector2dF,
        smooth: bool,
        source: ScrollSourceType,
    ) {
        self.0
            .SetProgrammaticScrollOffset(frame, node, offset, smooth, source);
    }
    fn AnimatorLiveness(&self, frame: InteractionFrameId) -> Option<Box<dyn Fn() -> bool>> {
        self.0.AnimatorLiveness(frame)
    }
}

#[test]
fn key_scroll_command_keeps_the_viewport_bound_before_dom_dispatch() {
    struct OnKey(Rc<ScrollProbe>);
    impl IEventDispatchEngine for OnKey {
        fn Dispatch(
            &self,
            turn: &crate::DispatchContext<'_, '_, '_>,
            dispatch: crate::EventDispatch<'_>,
        ) -> DispatchEventResult {
            if dispatch.event.borrow().BaseEvent().r#type() == "keydown" {
                self.0.withheld.set(true);
            }
            crate::EventDispatchEngine.Dispatch(turn, dispatch)
        }
    }

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::default();
        let probe = Rc::new(ScrollProbe::default());
        let engines = InteractionComponents {
            scrolling: Some(Box::new(ProbeScrolling(
                crate::ScrollingEngine::default(),
                probe.clone(),
            ))),
            ..Default::default()
        };
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(
                &context.memory_allocator,
                context.options.fonts.render,
                Some(engines.into()),
            ),
        );
        config.scripts = crate::page::ScriptConfig::Enabled;
        config.rendering.document_events = Some(crate::DocumentEventEngine::new(
            Box::new(OnKey(probe.clone())),
        ));
        let mut page = Page::new(config).unwrap();
        page.Apply(crate::page::PageHostInput::ScrollAnimatorEnabled(false))
            .unwrap();
        page.ParseDocumentSource("<!doctype html><body style='height:2000px'>scroll</body>")
            .unwrap();
        page.RunTask().unwrap();
        page.PaintInto(
            320,
            200,
            1.,
            &mut vec![0; 320 * 200],
            PixelFormat::Rgba8888,
            320,
        )
        .unwrap();
        page.SetActive(true).unwrap();

        // The injected source declines new bindings between keydown and
        // the native default action. The in-flight command still owns its pair.
        editor_commands::send(&mut page, "ScrollPageForward");
        assert!(probe.withheld.replace(false));
        page.RunTask().unwrap();
        editor_commands::eval(
            &mut page,
            "if (!(document.documentElement.scrollTop > 0)) throw Error('page did not scroll')",
        );
    });
}

#[test]
fn pointer_resize_applies_both_dimensions_to_the_current_inline_style() {
    use interaction::input_events::{InputEvent, MouseButton, MouseEvent, MouseEventType, Offset};

    crate::test_thread::run(|| {
        editor_commands::with_command_page(
            crate::EditingEngine::default(),
            None,
            "<!doctype html><body style='margin:0'><div id='box' style='width:100px;height:60px;overflow:scroll;resize:both;opacity:0.5'></div>",
            |page| {
                page.SetSystemCursorSize(0., 0.).unwrap();
                for (kind, x, y) in [
                    (MouseEventType::kDown, 95., 55.),
                    (MouseEventType::kMove, 125., 75.),
                    (MouseEventType::kUp, 125., 75.),
                ] {
                    page.Dispatch(&InputEvent::Mouse(MouseEvent {
                        r#type: kind,
                        position: Offset { x, y },
                        button: if kind == MouseEventType::kMove {
                            MouseButton::kNone
                        } else {
                            MouseButton::kPrimary
                        },
                        buttons: if kind == MouseEventType::kUp {
                            0
                        } else {
                            MouseButton::kPrimary.ButtonsMask()
                        },
                        click_count: i32::from(kind != MouseEventType::kMove),
                        ..Default::default()
                    }))
                    .unwrap();
                }
                editor_commands::eval(
                    page,
                    "const style = document.getElementById('box').style;
                    if (style.width !== '130px' || style.height !== '80px' || style.opacity !== '0.5')
                        throw Error('resize lost a declaration: ' + style.cssText);",
                );
            },
        );
    });
}

#[test]
fn native_scroll_owners_work_without_focus_selection_or_editor() {
    // A wheel widget needs no implementation of the pointer/resize surface.
    #[derive(Default)]
    struct Bars {
        cleared: Cell<bool>,
    }

    impl crate::IFrameScrollbars for Bars {
        fn Clear(&self) {
            self.cleared.set(true);
        }
        fn RunTimer(&self, _: interaction::mutation::ScrollbarTimerTask) -> std::io::Result<()> {
            Ok(())
        }
        fn HandleNativeActivities(
            &self,
            _: Vec<layout::values::NativeScrollbarActivity>,
        ) -> std::io::Result<()> {
            Ok(())
        }
    }

    struct WheelControls(Rc<std::cell::RefCell<Option<Rc<Bars>>>>);
    impl crate::IScrollControlsEngine<dyn crate::IFrameScrollbars> for WheelControls {
        fn Attach(
            &self,
            client: Box<dyn crate::IScrollControlsClient>,
        ) -> Rc<dyn crate::IFrameScrollbars> {
            assert!(client.Host().is_some());
            let bars = Rc::new(Bars::default());
            self.0.replace(Some(bars.clone()));
            bars
        }
    }

    struct WheelOnly;
    impl crate::IWheelInputEngine for WheelOnly {
        fn HandleInput(&self, input: &crate::WheelInput<'_>) -> interaction::output::WebInputEventResult {
            let result = crate::WheelInputEngine.HandleInput(input);
            if input.HasTarget() {
                return interaction::output::WebInputEventResult::kHandledApplication;
            }
            result
        }
    }
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let probe = Rc::new(ScrollProbe::default());
        let controls = Rc::new(std::cell::RefCell::new(None));
        let interaction = Some(
            InteractionComponents {
                gesture_detection: None,
                handling: Some(Box::new(crate::WheelEventHandlingEngine::new(
                    Box::new(WheelOnly),
                    Box::new(WheelControls(controls.clone())),
                ))),
                hit_testing: Some(Box::new(crate::HitTestingEngine::default())),
                scrolling: Some(Box::new(ProbeScrolling(
                    crate::ScrollingEngine::default(),
                    probe.clone(),
                ))),
                focus: None,
                selection: None,
                editing: None,
                default_actions: None,
            }
            .into(),
        );
        let config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, interaction),
        );
        let mut page = Page::new(config).unwrap();
        page.ParseDocumentSource("<!doctype html><div style='height:2000px'>scroll</div>")
            .unwrap();
        page.RunTask().unwrap();
        let mut pixels = vec![0u32; 320 * 200];
        page.PaintInto(320, 200, 1., &mut pixels, PixelFormat::Rgba8888, 320)
            .unwrap();
        page.EnsureInteractionScrollOwners();
        let root = page.state.FrameTree().root;
        let attached = || controls.borrow().as_ref().unwrap().clone();
        let first = attached();
        let alive = page
            .state
            .InteractionEngine()
            .unwrap()
            .Query()
            .ControllerLivenessForTesting(root)
            .expect("scroll owners");
        assert_eq!(alive(), (true, true));
        // Capture must reject inactive pointers before resolving an element.
        {
            let frame = page.state.RootInteraction().unwrap();
            let document = page.MainDocument().engines.document.Handle();
            let inactive = Err(interaction::pointer::PointerCaptureError::NoActivePointer);
            assert_eq!(frame.SetPointerCapture(&document, 1, 0), inactive);
            assert_eq!(frame.ReleasePointerCapture(&document, 1, 0), inactive);
            assert!(!frame.Query().HasPointerCapture(&document, 1, 0));
        }
        let mut wheel = interaction::input_events::WheelEvent::default();
        wheel.position.x = 16.;
        wheel.position.y = 16.;
        wheel.delta.y = -64.;
        wheel.phase = interaction::input_events::WheelPhase::kBegan;
        probe.withheld.set(true);
        let failure = page
            .Dispatch(&interaction::input_events::InputEvent::Wheel(wheel.clone()))
            .err()
            .expect("wheel input must use the installed source");
        assert!(
            failure
                .to_string()
                .contains("MouseWheelEventManager is not bound"),
            "{failure}"
        );
        probe.withheld.set(false);
        let result = page.Dispatch(&interaction::input_events::InputEvent::Wheel(wheel.clone()))
            .unwrap();
        assert_eq!(
            result.input_result,
            Some(interaction::output::WebInputEventResult::kHandledApplication)
        );
        let frame = page.state.RootInteraction().unwrap();
        assert!(frame.Query().HasRetainedWheelTarget());
        // Withholding a viewport must hide the latch and leave it intact.
        // Restoring the binding exposes the same target to query and clear.
        let source = || probe.source.borrow().as_ref().unwrap().upgrade().unwrap();
        probe.withheld.set(true);
        assert!(!frame.Query().HasRetainedWheelTarget());
        source().ClearRetainedWheelTarget();
        probe.withheld.set(false);
        assert!(frame.Query().HasRetainedWheelTarget());
        source().ClearRetainedWheelTarget();
        assert!(!frame.Query().HasRetainedWheelTarget());
        page.Dispatch(&interaction::input_events::InputEvent::Wheel(wheel.clone()))
            .unwrap();
        assert!(frame.Query().HasRetainedWheelTarget());
        let binding =
            crate::page::frame_view_host::FrameViewHost::Binding(page.state.MainFrame()).unwrap();
        let engine = page.state.InteractionEngine().unwrap();
        let point = layout::values::Offset { x: 16., y: 16. };
        assert!(!engine
            .Query()
            .NodesAtPoint(&binding, point, false)
            .unwrap()
            .is_empty());
        assert!(engine
            .Query()
            .CaretPositionAtPoint(&binding, point)
            .unwrap()
            .is_none());
        assert!(frame.Query().AbsoluteSelectionBounds().is_none());
        let mut visited = false;
        frame.Query().WithLayoutSelection(
            page.MainDocument().engines.document.borrow().GetDocument(),
            &mut |range| {
                assert!(range.is_none());
                visited = true;
            },
        );
        assert!(visited);
        assert!(!frame.SetDOMSelectionFromRange(None));
        assert!(frame.Query().DOMSelectionText().is_empty());
        assert!(!frame
            .Query()
            .HasTextInputState(&page.MainDocument().engines.document.Handle()));
        drop(frame);
        wheel.phase = interaction::input_events::WheelPhase::kEnded;
        wheel.delta.y = 0.;
        page.Dispatch(&interaction::input_events::InputEvent::Wheel(wheel))
            .unwrap();
        assert!(!page
            .state
            .RootInteraction()
            .unwrap()
            .Query()
            .HasRetainedWheelTarget());

        // Reusing the root frame must not let its old source bind the new
        // viewport. A turn that already acquired the pair may still finish.
        assert!(Rc::ptr_eq(&first, &attached()));
        assert!(!first.cleared.get());
        let previous = source();
        let pinned = previous.Bind().unwrap();
        page.ParseDocumentSource("<!doctype html><div style='height:1000px'>new</div>")
            .unwrap();
        page.RunTask().unwrap();
        page.PaintInto(320, 200, 1., &mut pixels, PixelFormat::Rgba8888, 320)
            .unwrap();
        page.EnsureInteractionScrollOwners();
        assert_eq!(page.state.FrameTree().root, root);
        assert!(first.cleared.get());
        assert!(!Rc::ptr_eq(&first, &attached()));
        assert!(previous.Bind().is_none());
        assert!(!Rc::ptr_eq(&pinned, &source().Bind().unwrap()));
        drop(pinned);
        drop(previous);
        drop(page);
        assert_eq!(alive(), (false, false));
    });
}

fn text_drag_data() -> std::sync::Arc<interaction::embedder::drag::WebDragData> {
    std::sync::Arc::new(interaction::embedder::drag::WebDragData {
        strings: vec![("text/plain".into(), "sample".into())],
        utf16_strings: vec![],
        source_effect_allowed: Some("copy".into()),
        html_base_url: None,
        url_title: None,
        files: vec![],
        file_items: vec![],
        file_system_files: vec![],
    })
}

#[test]
fn keyboard_and_mouse_reach_the_document_without_native_selection_or_editor() {
    crate::test_thread::run(|| {
        use interaction::embedder::hit_test::{
            HitTestLocation, ResidentQueryError, TraversalHitResult,
        };
        use interaction::input_events::{
            InputEvent, KeyEvent, KeyEventType, MouseButton, MouseEvent, MouseEventType, Offset,
            TouchEvent, TouchEventType, TouchPoint, TouchPointState,
        };

        // Page queries and the retained EventHandler must reach the very
        // same traversal, including touch adjustment's list request.
        #[derive(Default)]
        struct ObservedTraversal {
            page: Cell<bool>,
            mouse: Cell<bool>,
            touch: Cell<bool>,
            adjusted: Cell<bool>,
            adjusted_hit: Cell<bool>,
            packets: Cell<usize>,
            fail_cursor: Cell<bool>,
            selections: Cell<usize>,
            fail_selection: Cell<bool>,
            hover_positions: Cell<Option<(f32, f32)>>,
            converted_keys: Cell<usize>,
            controls: std::cell::RefCell<Option<std::rc::Weak<dyn crate::FrameScrollControls>>>,
            packet_key_seen: Cell<bool>,
            synthetic_moves: Cell<usize>,
            hover_timers: Cell<usize>,
            decline_drag: Cell<bool>,
            source_calls: std::cell::RefCell<Vec<crate::DragAndDropToolType>>,
            drag_starts: Cell<usize>,
            drag_phases: std::cell::RefCell<Vec<crate::DragTargetPhase>>,
            drag_events: std::cell::RefCell<Vec<String>>,
        }
        struct Observe(Rc<ObservedTraversal>);
        impl crate::IDragSourceEngine for Observe {
            fn EndDrag(&self, input: crate::DragSourceEnd<'_, '_>) {
                crate::DragSourceEngine.EndDrag(input);
            }
            fn HandleInput(&self, input: &crate::DragSourceInput<'_, '_>) -> crate::DragHandlingResult {
                self.0.source_calls.borrow_mut().push(input.initiator);
                if self.0.decline_drag.get() {
                    assert!(!input.frame.HasSource());
                    return crate::DragHandlingResult::kNotHandled;
                }
                crate::DragSourceEngine.HandleInput(input)
            }
        }
        impl crate::IDragTargetEngine for Observe {
            fn HandleInput(
                &self, input: &crate::DragTargetInput<'_>,
            ) -> interaction::output::WebInputEventResult {
                self.0.drag_phases.borrow_mut().push(input.phase);
                crate::DragTargetEngine.HandleInput(input)
            }
        }
        impl IEventDispatchEngine for Observe {
            fn Dispatch(
                &self,
                turn: &crate::DispatchContext<'_, '_, '_>,
                dispatch: crate::EventDispatch<'_>,
            ) -> DispatchEventResult {
                {
                    let event = dispatch.event.borrow();
                    let kind = event.BaseEvent().r#type();
                    if matches!(kind, "dragenter" | "dragleave" | "dragover" | "drop") {
                        self.0.drag_events.borrow_mut().push(kind.to_owned());
                    }
                }
                if dispatch.event.borrow().BaseEvent().r#type() == "dragstart" {
                    self.0.drag_starts.set(self.0.drag_starts.get() + 1);
                    dispatch.event.borrow_mut().BaseEventMut().preventDefault();
                }
                if matches!(dispatch.event.borrow().BaseEvent().r#type(), "dragover" | "drop") {
                    dispatch.event.borrow_mut().BaseEventMut().preventDefault();
                }
                crate::EventDispatchEngine.Dispatch(turn, dispatch)
            }
        }
        impl crate::IHoverEngine for Observe {
            fn RecomputeMouseHoverState(
                &self,
                input: &crate::HoverInput<'_>,
            ) -> Option<interaction::input_events::web::WebMouseEvent> {
                use interaction::input_events::web::{Type, WebInputEvent};
                let point = input.position?;
                self.0.hover_positions.set(Some((point.x(), point.y())));
                let event = crate::HoverEngine.RecomputeMouseHoverState(input)?;
                assert_eq!(event.GetType(), Type::kMouseMove);
                assert_ne!(event.GetModifiers() & WebInputEvent::kRelativeMotionEvent, 0);
                Some(event)
            }
            fn HoverTimerFired(&self, frame: &dyn crate::IHoverTimerFrame) {
                self.0.hover_timers.set(self.0.hover_timers.get() + 1);
                crate::HoverEngine.HoverTimerFired(frame);
            }
        }
        impl crate::ICursorEngine for Observe {
            fn SelectCursor(&self, input: crate::CursorInput<'_>) -> crate::CursorSelection {
                self.0.selections.set(self.0.selections.get() + 1);
                assert!(input.result.InnerPossiblyPseudoNode().is_some());
                if self.0.fail_selection.replace(false) {
                    return Err(interaction::embedder::hit_test::ResidentCursorError::MissingSourceCursor);
                }
                Ok(Some(crate::Cursor::Standard(crate::CursorType::kCross)))
            }
        }
        impl crate::IScrollControlsEngine for Observe {
            fn Attach(
                &self,
                client: Box<dyn crate::IScrollControlsClient>,
            ) -> Rc<dyn crate::FrameScrollControls> {
                let controls: Rc<dyn crate::FrameScrollControls> =
                    crate::ScrollControlsEngine.Attach(client);
                self.0.controls.replace(Some(Rc::downgrade(&controls)));
                controls
            }
        }

        impl crate::IKeyboardInputEngine for Observe {
            fn ConvertKey(
                &self,
                key: &interaction::input_events::KeyEvent,
                time: interaction::events::TimeTicks,
            ) -> Result<
                interaction::input_events::web::WebKeyboardEvent,
                interaction::input_events::WebInputConversionError,
            > {
                let mut event = crate::KeyboardInputEngine.ConvertKey(key, time)?;
                self.0.converted_keys.set(self.0.converted_keys.get() + 1);
                event.native_key_code = 0x1e; // physical A on a PC keyboard
                Ok(event)
            }

            fn HandleInput(
                &self,
                event: &interaction::input_events::web::WebKeyboardEvent,
                state: &crate::WidgetKeyboardState,
                preferences: &interaction::embedder::InputPreferences,
                client: &dyn crate::IKeyboardInputClient,
            ) -> interaction::output::WebInputEventResult {
                use interaction::input_events::web::Type;
                if event.native_key_code == 0x30 {
                    assert_eq!(event.TimeStamp(), interaction::events::TimeTicks::FromInternalValue(12345));
                    self.0.packet_key_seen.set(true);
                } else {
                    assert_eq!(event.native_key_code, 0x1e);
                }
                // A consumed key suppresses exactly the next Char. The same
                // widget must lend the bit across separate input turns.
                assert_eq!(
                    state.suppress_next_keypress_event.get(),
                    event.GetType() == Type::kChar
                );
                let result =
                    crate::KeyboardInputEngine.HandleInput(event, state, preferences, client);
                if event.GetType() == Type::kRawKeyDown {
                    state.suppress_next_keypress_event.set(true);
                    return interaction::output::WebInputEventResult::kHandledApplication;
                }
                result
            }
        }
        impl crate::IMouseInputEngine for Observe {
            fn HandleInput(
                &self,
                input: crate::MouseInput<'_>,
                frame: crate::InputFrame<'_, '_>,
            ) -> Result<interaction::output::WebInputEventResult, &'static str> {
                use interaction::input_events::web::Type;
                let moving = match &input {
                    crate::MouseInput::Widget { event, .. } => event.GetType() == Type::kMouseMove,
                    crate::MouseInput::Hover(event) => {
                        assert_eq!(event.GetType(), Type::kMouseMove);
                        self.0.synthetic_moves.set(self.0.synthetic_moves.get() + 1);
                        false
                    }
                };
                let result = crate::MouseInputEngine.HandleInput(input, frame)?;
                if moving {
                    // Preserve the actual target and override the widget ack.
                    return Ok(interaction::output::WebInputEventResult::kHandledApplication);
                }
                Ok(result)
            }
        }
        impl crate::IPointerInputEngine for Observe {
            fn HandleInput(
                &self,
                packet: interaction::input_events::BorrowedInputPacket<'_>,
                client: &crate::PointerInput<'_, '_>,
            ) -> Result<interaction::output::WebInputEventResult, &'static str> {
                self.0.packets.set(self.0.packets.get() + 1);
                if packet.Event().AsAny().is::<interaction::input_events::web::WebPointerEvent>() {
                    return Ok(interaction::output::WebInputEventResult::kHandledApplication);
                }
                crate::PointerInputEngine.HandleInput(packet, client)
            }
        }
        impl crate::IHitTestTraversalEngine for Observe {
            fn HitTest(
                &self,
                context: &crate::HitTestTraversal<'_>,
                location: &HitTestLocation,
                result: &mut TraversalHitResult<'_>,
            ) -> Result<bool, ResidentQueryError> {
                assert!(interaction::embedder::frame::IsFrameViewOpen());
                if self.0.fail_cursor.replace(false) {
                    return Err(ResidentQueryError::LayerIdentityMismatch);
                }
                let request = result.GetHitTestRequest();
                if request.PenetratingList() {
                    self.0.page.set(true);
                }
                if request.Move() && !request.TouchEvent() {
                    self.0.mouse.set(true);
                }
                if request.TouchEvent() && request.ListBased() {
                    self.0.touch.set(true);
                }
                if request.TouchEvent()
                    && !request.ListBased()
                    && location.RoundedPoint() == gfx::Point::new(24, 16)
                {
                    self.0.adjusted_hit.set(true);
                }
                crate::HitTestTraversalEngine.HitTest(context, location, result)
            }
        }
        // A distinct contact size and landing point prove that both steps
        // use the installation, including the subsequent point hit test.
        impl crate::ITouchAdjustmentEngine for Observe {
            fn GetHitTestRectForAdjustment(
                &self,
                _: foundation::PhysicalSize,
                _: f32,
                _: f32,
                _: f32,
            ) -> foundation::PhysicalSize {
                let side = foundation::LayoutUnit::from_signed(26);
                foundation::PhysicalSize::new(side, side)
            }

            fn FindBestTouchAdjustmentCandidate(
                &self,
                query: &crate::TouchAdjustmentQuery<'_>,
            ) -> Option<(dom::Node, gfx::Point)> {
                assert!(interaction::embedder::frame::IsFrameViewOpen());
                assert_eq!(query.touch.width(), 26);
                assert_eq!(query.hotspot, gfx::Point::new(16, 16));
                let node = *query.nodes.iter().next().expect("touch hit button");
                self.0.adjusted.set(true);
                Some((node, gfx::Point::new(24, 16)))
            }
        }
        let traversal = Rc::new(ObservedTraversal::default());
        let mut context = crate::BrowserContext::with_script_provider(None);
        context.options.input.touch_drag_drop_enabled = true;
        context.options.input.drag_threshold = 4;
        let probe = Rc::new(ScrollProbe::default());
        let interaction = Some(
            InteractionComponents {
                gesture_detection: None,
                handling: Some(Box::new(crate::EventHandlingEngine::new(
                    Box::new(Observe(traversal.clone())),
                    Box::new(Observe(traversal.clone())),
                    Box::new(Observe(traversal.clone())),
                    Box::new(crate::GestureInputEngine),
                    Box::new(crate::WheelInputEngine),
                    Box::new(Observe(traversal.clone())),
                    Box::new(Observe(traversal.clone())),
                    Box::new(Observe(traversal.clone())),
                    Box::new(Observe(traversal.clone())),
                    Box::new(Observe(traversal.clone())),
                    Box::new(crate::AutoscrollEngine::default()),
                ))),
                hit_testing: Some(Box::new(crate::HitTestingEngine::new(
                    Box::new(Observe(traversal.clone())),
                    Box::new(crate::FragmentHitTestEngine),
                    Box::new(Observe(traversal.clone())),
                ))),
                scrolling: Some(Box::new(ProbeScrolling(
                    crate::ScrollingEngine::default(),
                    probe.clone(),
                ))),
                focus: None,
                selection: None,
                editing: None,
                default_actions: None,
            }
            .into(),
        );
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, interaction),
        );
        config.rendering.document_events = Some(crate::DocumentEventEngine::new(
            Box::new(Observe(traversal.clone())),
        ));
        let mut page = Page::new(config).unwrap();
        page.SetSystemCursorSize(0., 0.).unwrap();
        page.ParseDocumentSource(concat!(
            "<!doctype html><body style='margin:0'>",
            "<div id='outer'><button id='hit' style='width:100px;height:50px'>Target</button></div>",
            "<div><button id='next' style='width:100px;height:50px'>Next</button></div>",
            "<button id='last' style='width:100px;height:50px'>Last</button>",
            "<div draggable='true' style='position:absolute;left:140px;top:0;width:100px;",
            "height:50px;-webkit-user-drag:element;background:red'></div></body>",
        ))
        .unwrap();
        page.RunTask().unwrap();
        page.PaintInto(
            320,
            200,
            1.,
            &mut vec![0; 320 * 200],
            PixelFormat::Rgba8888,
            320,
        )
        .unwrap();
        let body = {
            let doc = page.Document();
            let tree = doc.GetDocument();
            tree.Node(tree.BodyElement().unwrap()).Id()
        };
        let current_controls = || traversal.controls.borrow().as_ref().unwrap().upgrade().unwrap();
        let controls = current_controls();
        let binds = probe.bindings.get();
        for kind in [KeyEventType::kDown, KeyEventType::kChar, KeyEventType::kUp] {
            let result = page
                .Dispatch(&InputEvent::Key(KeyEvent {
                    r#type: kind,
                    key: "a".into(),
                    code: "KeyA".into(),
                    key_code: 65,
                    text: if kind == KeyEventType::kChar {
                        "a".into()
                    } else {
                        Default::default()
                    },
                    ..Default::default()
                }))
                .unwrap();
            use interaction::output::WebInputEventResult;
            if kind == KeyEventType::kChar {
                assert_eq!(
                    result.input_result,
                    Some(WebInputEventResult::kHandledSuppressed)
                );
                assert_eq!(result.target_node_id, None);
                continue;
            }
            if kind == KeyEventType::kDown {
                assert_eq!(
                    result.input_result,
                    Some(WebInputEventResult::kHandledApplication)
                );
            }
            assert!(result.input_result.is_some());
            assert_eq!(result.target_node_id, Some(body));
            assert!(!result.default_prevented);
        }
        // A producer can also supply a canonical packet. Its native code
        // and timestamp must survive even when the host projection lacks both.
        let host = KeyEvent {
            r#type: KeyEventType::kUp,
            key: "b".into(),
            code: "KeyB".into(),
            key_code: 66,
            ..Default::default()
        };
        let mut canonical = host
            .ToWebEvent(interaction::events::TimeTicks::FromInternalValue(12345))
            .unwrap();
        canonical.native_key_code = 0x30;
        let packet = interaction::input_events::OwnedInputPacket::FromCanonical(
            interaction::input_events::ConvertedWebInputEvent::Keyboard(canonical),
        );
        page.Lifecycle()
            .Input()
            .unwrap()
            .HandleInputEvent(&InputEvent::Key(host), Some(packet.Borrow()), false)
            .unwrap();
        assert!(traversal.packet_key_seen.get());
        assert_eq!(traversal.converted_keys.get(), 3);
        assert!(Rc::ptr_eq(&controls, &current_controls()));
        assert!(
            probe.bindings.get() > binds,
            "keyboard must use the installed source"
        );
        let button = {
            let doc = page.Document();
            let tree = doc.GetDocument();
            tree.Node(tree.FindElementByIdInTreeScope(tree.Root(), "hit").unwrap())
                .Id()
        };
        let binding =
            crate::page::frame_view_host::FrameViewHost::Binding(page.state.MainFrame()).unwrap();
        let ids = page
            .state
            .InteractionEngine()
            .unwrap()
            .Query()
            .NodesAtPoint(&binding, layout::values::Offset { x: 16., y: 16. }, true)
            .unwrap();
        assert!(ids.contains(&button));
        assert!(traversal.page.get());
        let binds = probe.bindings.get();
        traversal.mouse.set(false);
        for kind in [
            MouseEventType::kMove,
            MouseEventType::kDown,
            MouseEventType::kUp,
        ] {
            let result = page
                .Dispatch(&InputEvent::Mouse(MouseEvent {
                    r#type: kind,
                    position: Offset { x: 16., y: 16. },
                    click_count: i32::from(kind != MouseEventType::kMove),
                    button: if kind == MouseEventType::kMove {
                        MouseButton::kNone
                    } else {
                        MouseButton::kPrimary
                    },
                    buttons: if kind == MouseEventType::kDown {
                        MouseButton::kPrimary.ButtonsMask()
                    } else {
                        0
                    },
                    ..Default::default()
                }))
                .unwrap();
            if kind == MouseEventType::kMove {
                assert_eq!(
                    result.input_result,
                    Some(interaction::output::WebInputEventResult::kHandledApplication)
                );
            } else {
                assert!(result.input_result.is_some(), "{kind:?}");
            }
            assert_eq!(result.target_node_id, Some(button), "{kind:?}");
        }
        assert!(
            probe.bindings.get() > binds,
            "mouse must use the installed source"
        );
        assert!(traversal.mouse.get());
        assert!(traversal.selections.get() > 0);
        assert!(matches!(page.Cursor(), crate::Cursor::Standard(crate::CursorType::kCross)));
        // A failed refresh at an unchanged point cannot certify that point.
        // Only the successful retry may suppress the next traversal.
        page.PaintInto(
            320,
            200,
            1.,
            &mut vec![0; 320 * 200],
            PixelFormat::Rgba8888,
            320,
        )
        .unwrap();
        use interaction::embedder::event_handler::CursorUpdate;
        let engine = page.state.InteractionEngine().unwrap();
        let cursor = |force| engine.UpdateCursor(binding.frame, force, &mut Vec::new());
        let selections = traversal.selections.get();
        traversal.fail_cursor.set(true);
        assert!(matches!(cursor(true), CursorUpdate::Failed(_)));
        assert!(!traversal.fail_cursor.get());
        assert_eq!(traversal.selections.get(), selections);
        assert_eq!(cursor(false), CursorUpdate::Updated);
        assert_eq!(traversal.selections.get(), selections + 1);
        assert_eq!(cursor(false), CursorUpdate::Coalesced);
        assert_eq!(traversal.selections.get(), selections + 1);
        // A failed injected selection must also invalidate a previous hit.
        traversal.fail_selection.set(true);
        assert!(matches!(cursor(true), CursorUpdate::Failed(_)));
        assert_eq!(cursor(false), CursorUpdate::Updated);
        assert_eq!(traversal.selections.get(), selections + 3);
        assert_eq!(cursor(false), CursorUpdate::Coalesced);
        // A stationary pointer goes through the selected hover engine
        // during BeginFrame, without a physical widget packet.
        traversal.hover_positions.set(None);
        let moves = traversal.synthetic_moves.get();
        assert!(engine.MayUpdateHoverWhenContentUnderMouseChanged(binding.frame));
        let now = std::time::Instant::now();
        page.UpdateRendering(foundation::begin_frame::BeginFrameArgs {
            source_id: 1,
            sequence_number: 1,
            frame_time: now,
            deadline: now + std::time::Duration::from_millis(16),
            interval: std::time::Duration::from_millis(16),
        })
        .unwrap();
        assert_eq!(traversal.hover_positions.get(), Some((16., 16.)));
        assert_eq!(traversal.synthetic_moves.get(), moves + 1);
        // Detaching a hovered subtree posts the frame's own one-shot
        // timer during a DOM write. No listener or hit may run in that borrow.
        let frame = page.state.RootInteraction().unwrap();
        let timer_count = traversal.hover_timers.get();
        assert_eq!(frame.Query().State().hover_element.map(dom::Element::Id), Some(button));
        let document = page.MainDocument().engines.document.Handle();
        let next = {
            let mut owner = document.borrow_mut();
            let doc = owner.GetDocumentMut();
            let outer = doc.FindElementByIdInTreeScope(doc.Root(), "outer").unwrap();
            let next = doc.FindElementByIdInTreeScope(doc.Root(), "next").unwrap();
            doc.Remove(outer);
            assert_ne!(frame.Query().State().hover_element.map(dom::Element::Id), Some(button));
            assert_eq!(traversal.hover_timers.get(), timer_count);
            doc.ElementHandle(next)
        };
        page.RunTask().unwrap();
        assert_eq!(traversal.hover_timers.get(), timer_count + 1);
        assert_eq!(frame.Query().State().hover_element, next);
        // A real mouse move updates hover synchronously and cancels the
        // replacement timer before it can hit again.
        {
            let mut owner = document.borrow_mut();
            let doc = owner.GetDocumentMut();
            doc.Remove(next.unwrap().Index(doc).unwrap());
        }
        page.Dispatch(&InputEvent::Mouse(MouseEvent {
            r#type: MouseEventType::kMove,
            position: Offset { x: 16., y: 16. },
            ..Default::default()
        }))
        .unwrap();
        page.RunTask().unwrap();
        assert_eq!(traversal.hover_timers.get(), timer_count + 1);
        // Only pointer and touch packets reach the installed child. A pen
        // can be consumed here while touch still runs the native path.
        use interaction::input_events::{PointerEvent, PointerType};
        assert_eq!(traversal.packets.get(), 0);
        let binds = probe.bindings.get();
        let pen = page.Dispatch(&InputEvent::Pointer(PointerEvent {
            pointer_id: 7,
            pointer_type: PointerType::kPen,
            position: Offset { x: 16., y: 16. },
            ..Default::default()
        })).unwrap();
        assert_eq!(
            pen.input_result,
            Some(interaction::output::WebInputEventResult::kHandledApplication)
        );
        assert!(
            probe.bindings.get() > binds,
            "pen must use the installed source"
        );
        for (kind, state, id) in [
            (TouchEventType::kStart, TouchPointState::kPressed, 1),
            (TouchEventType::kEnd, TouchPointState::kReleased, 2),
        ] {
            page.Dispatch(&InputEvent::Touch(TouchEvent {
                r#type: kind,
                points: vec![TouchPoint {
                    pointer_id: 1,
                    state,
                    position: Offset { x: 16., y: 16. },
                    radius_x: 8.,
                    radius_y: 8.,
                    ..Default::default()
                }],
                touch_start_or_first_touch_move: id == 1,
                unique_touch_event_id: id,
                ..Default::default()
            }))
            .unwrap();
        }
        assert_eq!(traversal.packets.get(), 3);
        assert!(traversal.touch.get());
        assert!(traversal.adjusted.get());
        assert!(traversal.adjusted_hit.get());

        // An external drag needs neither a selection nor an editor. Leave
        // clears the retained target, so re-entering it fires dragenter again.
        use crate::DragTargetPhase;
        use interaction::mutation::{DragOperation, DragTargetAction};
        let source_operations = DragOperation::Copy as u32;
        let enter = DragTargetAction::Enter { data: text_drag_data(), source_operations };
        let state = page.state.clone();
        let active_frame = || state.InteractionEngine().unwrap().AutoscrollAnimationFrame();
        assert_eq!(active_frame(), None);
        let mut drag = |action| {
            page.TargetSystemDrag(
                action, (16., 16.), Some((16., 16.)), 0, std::time::Instant::now(),
            ).unwrap()
        };
        assert!(!drag(enter.clone()).document_is_handling_drag);
        drag(DragTargetAction::Leave);
        assert!(!drag(enter).document_is_handling_drag);
        let over = drag(DragTargetAction::Update { source_operations });
        assert!(over.document_is_handling_drag);
        assert_eq!(over.operation, DragOperation::Copy);
        drag(DragTargetAction::Drop { operation: over.operation });
        assert_eq!(traversal.drag_phases.borrow().as_slice(), &[
            DragTargetPhase::Update, DragTargetPhase::Cancel, DragTargetPhase::Update,
            DragTargetPhase::Update, DragTargetPhase::Drop,
        ]);
        assert_eq!(traversal.drag_events.borrow().as_slice(),
            &["dragenter", "dragleave", "dragenter", "dragover", "drop"]);
        // A plain draggable element needs no selection bindings. The
        // threshold is per axis. Canceling dragstart must allow a new press.
        use crate::DragAndDropToolType::{kFinger, kMouse};
        use interaction::input_events::web::{GestureDevice, Type, WebGestureEvent};
        let mut mouse = |kind, x| {
            page.Dispatch(&InputEvent::Mouse(MouseEvent {
                r#type: kind,
                position: Offset { x, y: 16. },
                button: if kind == MouseEventType::kMove {
                    MouseButton::kNone
                } else {
                    MouseButton::kPrimary
                },
                buttons: if kind == MouseEventType::kUp {
                    0
                } else {
                    MouseButton::kPrimary.ButtonsMask()
                },
                click_count: i32::from(kind != MouseEventType::kMove),
                ..Default::default()
            })).unwrap();
        };
        // A replacement can decline without resolving the default source
        // or starting a transfer. The next press still uses the same frame.
        traversal.source_calls.borrow_mut().clear();
        traversal.decline_drag.set(true);
        mouse(MouseEventType::kDown, 160.);
        mouse(MouseEventType::kMove, 168.);
        mouse(MouseEventType::kUp, 168.);
        assert_eq!(traversal.source_calls.take(), [kMouse]);
        assert_eq!(traversal.drag_starts.get(), 0);
        traversal.decline_drag.set(false);
        for attempt in 0..2 {
            mouse(MouseEventType::kDown, 160.);
            mouse(MouseEventType::kMove, 163.);
            assert_eq!(traversal.drag_starts.get(), attempt);
            mouse(MouseEventType::kMove, 164.);
            assert_eq!(traversal.drag_starts.get(), attempt + 1);
            mouse(MouseEventType::kUp, 164.);
        }
        assert_eq!(traversal.source_calls.take(), [kMouse; 4]);

        // A long press uses the same child without a mouse distance threshold.
        let mut press = WebGestureEvent::new(
            Type::kGestureLongPress, 0, Default::default(), GestureDevice::kTouchscreen,
        );
        press.SetPositionInWidget(gfx::PointF::new(160., 16.));
        press.SetPositionInScreen(gfx::PointF::new(160., 16.));
        page.Dispatch(&InputEvent::Gesture(press)).unwrap();
        assert_eq!(traversal.source_calls.take(), [kFinger]);
        assert_eq!(traversal.drag_starts.get(), 3);
        assert!(!interaction::embedder::frame::IsFrameViewOpen());
    });
}

#[test]
fn focus_works_without_widget_input_selection_editor_or_default_actions() {
    crate::test_thread::run(|| {
        use interaction::input_events::{FocusEvent, FocusEventType, InputEvent};
        let context = crate::BrowserContext::with_script_provider(None);
        let interaction = Some(
            InteractionComponents {
                gesture_detection: None,
                handling: None,
                hit_testing: None,
                scrolling: None,
                focus: Some(Box::new(crate::FocusEngine::default())),
                selection: None,
                editing: None,
                default_actions: None,
            }
            .into(),
        );
        let config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, interaction),
        );
        let mut page = Page::new(config).unwrap();
        let mut pixels = vec![0u32; 320 * 200];
        for tag in ["input", "textarea"] {
            page.ParseDocumentSource(&format!(
                "<!doctype html><button id='first'>Button</button><{tag} id='second'>"
            ))
            .unwrap();
            page.RunTask().unwrap();
            page.PaintInto(320, 200, 1., &mut pixels, PixelFormat::Rgba8888, 320)
                .unwrap();
            page.SetActive(true).unwrap();
            assert!(page.state.IsPageFocused());
            assert_eq!(page.FocusedNodeId(), None);
            for id in ["first", "second"] {
                let target_node_id = {
                    let doc = page.Document();
                    let tree = doc.GetDocument();
                    tree.Node(tree.FindElementByIdInTreeScope(tree.Root(), id).unwrap())
                        .Id()
                };
                page.Dispatch(&InputEvent::Focus(FocusEvent {
                    target_node_id,
                    ..Default::default()
                }))
                .unwrap();
                assert_eq!(page.FocusedNodeId(), Some(target_node_id));
            }
            let frame = page.state.RootInteraction().unwrap();
            assert!(frame.Query().DOMSelectionText().is_empty());
            assert!(!frame
                .Query()
                .HasTextInputState(&page.MainDocument().engines.document.Handle()));
            page.Dispatch(&InputEvent::Focus(FocusEvent {
                r#type: FocusEventType::kBlur,
                ..Default::default()
            }))
            .unwrap();
            assert_eq!(page.FocusedNodeId(), None);
            page.SetActive(false).unwrap();
            assert!(!page.state.IsPageFocused());
        }
    });
}

#[test]
fn mouse_and_tab_navigation_share_focus_without_selection_or_editor() {
    crate::test_thread::run(|| {
        use interaction::input_events::{
            EventModifiers, InputEvent, KeyEvent, KeyEventType, MouseButton, MouseEvent,
            MouseEventType, Offset,
        };
        let context = crate::BrowserContext::with_script_provider(None);
        let interaction = Some(
            InteractionComponents {
                selection: None,
                editing: None,
                ..InteractionComponents::default()
            }
            .into(),
        );
        let config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, interaction),
        );
        let mut page = Page::new(config).unwrap();
        page.SetSystemCursorSize(0., 0.).unwrap();
        page.ParseDocumentSource(concat!(
            "<!doctype html><body style='margin:0'>",
            "<button id='a' style='width:100px;height:50px'>First</button>",
            "<button id='b'>Second</button></body>",
        ))
        .unwrap();
        page.RunTask().unwrap();
        page.PaintInto(
            320,
            200,
            1.,
            &mut vec![0; 320 * 200],
            PixelFormat::Rgba8888,
            320,
        )
        .unwrap();
        page.SetActive(true).unwrap();
        let [first, second] = {
            let doc = page.Document();
            let tree = doc.GetDocument();
            ["a", "b"].map(|id| {
                tree.Node(tree.FindElementByIdInTreeScope(tree.Root(), id).unwrap())
                    .Id()
            })
        };
        for kind in [MouseEventType::kDown, MouseEventType::kUp] {
            page.Dispatch(&InputEvent::Mouse(MouseEvent {
                r#type: kind,
                position: Offset { x: 16., y: 16. },
                button: MouseButton::kPrimary,
                buttons: if kind == MouseEventType::kDown {
                    MouseButton::kPrimary.ButtonsMask()
                } else {
                    0
                },
                click_count: 1,
                ..Default::default()
            }))
            .unwrap();
        }
        assert_eq!(page.FocusedNodeId(), Some(first));
        for (shift, target) in [(false, second), (true, first)] {
            for kind in [KeyEventType::kDown, KeyEventType::kUp] {
                page.Dispatch(&InputEvent::Key(KeyEvent {
                    r#type: kind,
                    key: "Tab".into(),
                    code: "Tab".into(),
                    key_code: 9,
                    modifiers: EventModifiers {
                        shift,
                        ..Default::default()
                    },
                    ..Default::default()
                }))
                .unwrap();
            }
            assert_eq!(page.FocusedNodeId(), Some(target));
        }
    });
}

#[test]
fn focus_can_detach_during_attachment_without_being_registered_again() {
    struct DetachingFocus {
        page: Rc<Cell<Option<crate::page::frame_api::WeakPage>>>,
        detaches: Rc<Cell<usize>>,
    }

    impl crate::IFocusEngine for DetachingFocus {
        fn Attach(&self, ctx: AttachedFrame<'_>) {
            let Some(page) = self.page.take().and_then(|page| page.upgrade()) else {
                return;
            };
            let before = self.detaches.get();
            page.ApplyPageInteraction(PageInteractionMutation::DetachFocus(ctx.id));
            assert_eq!(self.detaches.get(), before + 1);
        }

        fn Detach(&self, _: InteractionFrameId) {
            self.detaches.set(self.detaches.get() + 1);
        }

        fn IsActive(&self) -> bool {
            false
        }

        fn IsFocused(&self) -> bool {
            false
        }

        fn SetPageActive(&self, _: &Interaction<'_>, _: &InteractionDocument, _: bool) {}
    }

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        let on_attach = Rc::new(Cell::new(None));
        let detaches = Rc::new(Cell::new(0));
        config.rendering.interaction = Some(
            InteractionComponents {
                focus: Some(Box::new(DetachingFocus {
                    page: on_attach.clone(),
                    detaches: detaches.clone(),
                })),
                ..Default::default()
            }
            .into(),
        );
        let mut page = Page::new(config).unwrap();
        on_attach.set(Some(Rc::downgrade(&page.state)));
        page.ParseDocumentSource("<!doctype html><input>").unwrap();
        assert!(on_attach.take().is_none());
        let after = detaches.get();
        page.state.MainFrame().DetachFocus();
        assert_eq!(detaches.get(), after);
    });
}
#[test]
fn nested_frame_and_svg_reenter_the_installed_hit_traversal() {
    use interaction::embedder::hit_test::{
        HitTestLocation, ResidentQueryError, TraversalHitResult,
    };

    #[derive(Default)]
    struct NestedWalk {
        depth: Cell<usize>,
        child: Cell<bool>,
        foreign_object: Cell<bool>,
        skip_foreign_object: Cell<bool>,
        child_fragment: Cell<bool>,
        skip_nested_fragments: Cell<bool>,
        skipped: Cell<bool>,
        owner: Cell<Option<dom::Node>>,
        adjusted_child: Cell<bool>,
        wheel_frames: Cell<usize>,
        wheel_events: Cell<usize>,
        allow_native_drop: Cell<bool>,
        drag_frames: std::cell::RefCell<Vec<(crate::DragTargetPhase, dom::Node)>>,
        drag_events: std::cell::RefCell<Vec<(String, dom::Node)>>,
        local_selection: Cell<bool>,
    }
    // This replacement requests a tick for every drag target, even far from
    // an edge. The Page must see the last frame visited and ScrollManager's stop.
    use crate::autoscroll::{
        AutoscrollFrame, AutoscrollLayout, AutoscrollStopServices, AutoscrollType,
        PointF, SelectionAutoscrollFrame, TimeTicks,
    };
    #[derive(Default)]
    struct DragAutoscroll(Cell<Option<u64>>);
    impl crate::IAutoscrollEngine for DragAutoscroll {
        fn Mode(&self) -> AutoscrollType {
            if self.0.get().is_some() { AutoscrollType::DragAndDrop } else { AutoscrollType::None }
        }
        fn AutoscrollInProgressFor(&self, _: &dyn AutoscrollLayout) -> bool {
            false
        }
        fn AutoscrollFrameIdentity(&self) -> Option<u64> {
            self.0.get()
        }
        fn UpdateDragAndDrop(
            &self,
            _: &dyn SelectionAutoscrollFrame,
            target: Option<Rc<dyn AutoscrollLayout>>,
            _: PointF,
            _: TimeTicks,
        ) {
            self.0.set(target.and_then(|layout| layout.FrameIdentity()));
        }
        fn StopAutoscroll(&self, _: &dyn AutoscrollStopServices) {
            self.0.set(None);
        }
        fn StopAutoscrollIfNeeded(&self, _: usize, _: &dyn AutoscrollStopServices) {}
        fn StopMiddleClickAutoscroll(&self, _: &dyn AutoscrollStopServices) {}
        fn Animate(&self, _: &dyn SelectionAutoscrollFrame, _: TimeTicks) {}
        fn StartAutoscrollForSelection(
            &self, _: &dyn SelectionAutoscrollFrame, _: Rc<dyn AutoscrollLayout>,
        ) {}
        fn StartMiddleClickAutoscroll(
            &self, _: &dyn AutoscrollFrame, _: Rc<dyn AutoscrollLayout>, _: PointF, _: PointF,
        ) {}
        fn HandleMouseMoveForMiddleClickAutoscroll(&self, _: &dyn AutoscrollFrame, _: PointF) {}
        fn HandleMouseReleaseForMiddleClickAutoscroll(&self, _: &dyn AutoscrollFrame, _: bool) {}
    }
    struct FrameInput(Rc<NestedWalk>);
    impl crate::IDragTargetEngine for FrameInput {
        fn HandleInput(
            &self, input: &crate::DragTargetInput<'_>,
        ) -> interaction::output::WebInputEventResult {
            let root = input.frame.GetDocument().ReadDocument(|doc| doc.RootHandle());
            self.0.drag_frames.borrow_mut().push((input.phase, root));
            crate::DragTargetEngine.HandleInput(input)
        }
    }
    impl crate::IWheelInputEngine for FrameInput {
        fn HandleInput(&self, input: &crate::WheelInput<'_>) -> interaction::output::WebInputEventResult {
            self.0.wheel_frames.set(self.0.wheel_frames.get() + 1);
            crate::WheelInputEngine.HandleInput(input)
        }
    }
    impl IEventDispatchEngine for FrameInput {
        fn Dispatch(
            &self,
            turn: &crate::DispatchContext<'_, '_, '_>,
            dispatch: crate::EventDispatch<'_>,
        ) -> DispatchEventResult {
            {
                let event = dispatch.event.borrow();
                let kind = event.BaseEvent().r#type();
                if matches!(kind, "dragenter" | "dragover" | "dragleave" | "drop") {
                    let target = dispatch.target.ToNode().unwrap();
                    assert!(target.Index(turn.Document().borrow().GetDocument()).is_some());
                    self.0.drag_events.borrow_mut().push((kind.to_owned(), target));
                }
            }
            if !self.0.allow_native_drop.get()
                && matches!(dispatch.event.borrow().BaseEvent().r#type(), "dragover" | "drop")
            {
                dispatch.event.borrow_mut().BaseEventMut().preventDefault();
            }
            if dispatch.event.borrow().BaseEvent().r#type() == "wheel" {
                let count = self.0.wheel_events.get();
                self.0.wheel_events.set(count + 1);
                if count == 0 {
                    dispatch.event.borrow_mut().BaseEventMut().preventDefault();
                }
            }
            crate::EventDispatchEngine.Dispatch(turn, dispatch)
        }
    }
    struct Gesture(Rc<NestedWalk>);
    impl crate::IGestureInputEngine for Gesture {
        fn HandleInput(
            &self,
            target: crate::GestureInput<'_, '_>,
        ) -> interaction::output::WebInputEventResult {
            assert!(!self.0.adjusted_child.get());
            crate::GestureInputEngine.HandleInput(target);
            assert!(self.0.adjusted_child.get());
            interaction::output::WebInputEventResult::kHandledApplication
        }
    }
    struct Touch(Rc<NestedWalk>);
    impl crate::ITouchAdjustmentEngine for Touch {
        fn GetHitTestRectForAdjustment(
            &self,
            size: foundation::PhysicalSize,
            device: f32,
            inspector: f32,
            page: f32,
        ) -> foundation::PhysicalSize {
            crate::TouchAdjustmentEngine.GetHitTestRectForAdjustment(size, device, inspector, page)
        }

        fn FindBestTouchAdjustmentCandidate(
            &self,
            query: &crate::TouchAdjustmentQuery<'_>,
        ) -> Option<(dom::Node, gfx::Point)> {
            let owner = self.0.owner.get().unwrap();
            let ctx = query.context;
            let button = *query
                .nodes
                .iter()
                .find(|n| n.ArenaId() != owner.ArenaId())
                .expect("gesture list entered child frame");
            assert!(!ctx.IsIFrameElement(&button));
            assert!(ctx.IsMouseFocusable(&button));
            assert!(ctx.HasLayoutObject(&button));
            assert_eq!(
                ctx.ConvertPointToRootFrame(&button, gfx::Point::new(0, 0)),
                gfx::Point::new(16, 0)
            );
            let mut root = button;
            while let Some(parent) = ctx.ParentOrShadowHost(&root) {
                assert_eq!(parent.ArenaId(), button.ArenaId());
                root = parent;
            }
            assert_eq!(ctx.ParentShadowHostOrOwner(&root), Some(owner));
            let best = crate::TouchAdjustmentEngine.FindBestTouchAdjustmentCandidate(query);
            assert_eq!(best.map(|(node, _)| node), Some(button));
            self.0.adjusted_child.set(true);
            best
        }
    }
    struct Layers(Rc<NestedWalk>);
    struct Fragments(Rc<NestedWalk>);
    impl crate::IFragmentHitTestEngine for Fragments {
        fn HitTest(
            &self,
            query: &crate::FragmentHitTest<'_>,
            result: &mut TraversalHitResult<'_>,
        ) -> bool {
            assert!(interaction::embedder::frame::IsFrameViewOpen());
            if result.GetHitTestRequest().IsChildFrameHitTest() {
                self.0.child_fragment.set(true);
            }
            if self.0.depth.get() > 1 && self.0.skip_nested_fragments.get() {
                self.0.skipped.set(true);
                return false;
            }
            crate::FragmentHitTestEngine.HitTest(query, result)
        }
    }
    impl crate::IHitTestTraversalEngine for Layers {
        fn HitTest(
            &self,
            context: &crate::HitTestTraversal<'_>,
            location: &HitTestLocation,
            result: &mut TraversalHitResult<'_>,
        ) -> Result<bool, ResidentQueryError> {
            let depth = self.0.depth.get();
            let request = result.GetHitTestRequest();
            if depth == 0 && request.ReadOnly() && request.Active()
                && !request.AllowsChildFrameContent()
                && location.RoundedPoint() == gfx::Point::new(32, 34)
            {
                self.0.local_selection.set(true);
            }
            if depth > 0 {
                if result.GetHitTestRequest().IsChildFrameHitTest() {
                    self.0.child.set(true);
                }
                if !context.Layer().Facts().root {
                    self.0.foreign_object.set(true);
                    if self.0.skip_foreign_object.get() {
                        return Ok(false);
                    }
                }
            }
            self.0.depth.set(depth + 1);
            let hit = crate::HitTestTraversalEngine.HitTest(context, location, result);
            self.0.depth.set(depth);
            hit
        }
    }

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let walk = Rc::new(NestedWalk::default());
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        config.rendering.interaction = Some(
            InteractionComponents {
                handling: Some(Box::new(crate::EventHandlingEngine::new(
                    Box::new(crate::PointerInputEngine),
                    Box::new(crate::MouseInputEngine),
                    Box::new(crate::KeyboardInputEngine),
                    Box::new(Gesture(walk.clone())),
                    Box::new(FrameInput(walk.clone())),
                    Box::new(crate::ScrollControlsEngine),
                    Box::new(crate::CursorEngine),
                    Box::new(crate::HoverEngine),
                    Box::new(FrameInput(walk.clone())),
                    Box::new(crate::DragSourceEngine),
                    Box::new(DragAutoscroll::default()),
                ))),
                hit_testing: Some(Box::new(crate::HitTestingEngine::new(
                    Box::new(Layers(walk.clone())),
                    Box::new(Fragments(walk.clone())),
                    Box::new(Touch(walk.clone())),
                ))),
                ..Default::default()
            }
            .into(),
        );
        config.rendering.document_events = Some(crate::DocumentEventEngine::new(
            Box::new(FrameInput(walk.clone())),
        ));
        let mut page = Page::new(config).unwrap();
        crate::test_thread::InstallInteractionTextSettings(&mut page);
        page.Navigate(concat!(
            "data:text/html,%3C!doctype%20html%3E%3Cbody%20style='margin:0'%3E",
            "%3Ciframe%20style='display:block;border:0;margin-left:16px;width:120px;height:70px'%20",
            "srcdoc=%22%3C!doctype%20html%3E%3Cbody%20style='margin:0;height:500px'%3E%3Cbutton%20id='drop'%20style='display:block;width:90px;height:55px'%3E%3C/button%3E",
            "%3Cinput%20type=file%20id=upload%20style='position:absolute;left:0;top:55px;width:100px;height:15px'%3E",
            "%22%3E%3C/iframe%3E",
            "%3Csvg%20width='120'%20height='80'%3E%3CforeignObject%20width='100'%20height='70'%3E",
            "%3Cdiv%20id='inside'%20style='width:80px;height:50px;background:red'%3E%3C/div%3E",
            "%3C/foreignObject%3E%3C/svg%3E",
            "%3Cdiv%20id='range'%3Eselected%3C/div%3E",
        )).unwrap();
        for _ in 0..100 {
            page.RunTask().unwrap();
            if !page.IsLoading() && page.state.FrameTree().FramesInTreeOrder().len() == 2 {
                break;
            }
        }
        assert_eq!(page.state.FrameTree().FramesInTreeOrder().len(), 2);
        page.PaintInto(
            320,
            200,
            1.,
            &mut vec![0; 320 * 200],
            PixelFormat::Rgba8888,
            320,
        )
        .unwrap();
        let binding =
            crate::page::frame_view_host::FrameViewHost::Binding(page.state.MainFrame()).unwrap();
        let engine = page.state.InteractionEngine().unwrap();
        walk.child.set(false);
        walk.child_fragment.set(false);
        let local = layout::values::Offset { x: 32., y: 34. };
        assert!(!engine
            .Query()
            .NodesAtPoint(&binding, local, false)
            .unwrap()
            .is_empty());
        assert!(!walk.child.get(), "TreeScope must stay local");
        assert!(!walk.child_fragment.get());
        let scroller = engine
            .Query()
            .ScrollableContainerAt(&binding, gfx::PointF::new(32., 34.))
            .unwrap();
        assert!(walk.child.get(), "widget reached the child LayoutView");
        assert!(
            walk.child_fragment.get(),
            "child used the installed fragment engine"
        );
        // A hit on the child button must use its scroll chain and its
        // enclosing block. The iframe itself is 120x70 at the same origin.
        let frames = page.state.FrameTree().FramesInTreeOrder();
        let child = crate::page::frame_view_host::FrameViewHost::Binding(&frames[1]).unwrap();
        let child_point = layout::values::Offset { x: 16., y: 34. };
        let child_scroller = engine.ScrollableContainerAt(child.frame, child_point).unwrap();
        assert!(child_scroller.is_some());
        assert_eq!(scroller, child_scroller);
        assert_eq!(
            engine.ScrollableContainerAt(binding.frame, local).unwrap(),
            child_scroller
        );
        let bounds = engine.Query().BlockBoundsAt(&binding, local).unwrap();
        assert_eq!(
            (bounds.x(), bounds.y(), bounds.width(), bounds.height()),
            (16, 0, 90, 55)
        );

        let inside = {
            let doc = page.Document();
            let tree = doc.GetDocument();
            tree.Node(
                tree.FindElementByIdInTreeScope(tree.Root(), "inside")
                    .unwrap(),
            )
            .Id()
        };
        walk.foreign_object.set(false);
        let svg = layout::values::Offset { x: 24., y: 96. };
        let nodes = engine.Query().NodesAtPoint(&binding, svg, false).unwrap();
        assert!(
            walk.foreign_object.get(),
            "foreignObject entered its own layer"
        );
        assert_eq!(nodes, [inside]);
        // Suppress only the inner fragment walk. The outer SVG layer
        // still runs, and no fallback painter may restore the inner div.
        walk.skip_nested_fragments.set(true);
        let missed = engine.Query().NodesAtPoint(&binding, svg, false).unwrap();
        assert!(walk.skipped.get());
        assert!(!missed.contains(&inside));
        walk.skip_nested_fragments.set(false);
        assert_eq!(
            engine.Query().NodesAtPoint(&binding, svg, false).unwrap(),
            [inside]
        );
        // A miss from the injected walk must reach the parent unchanged.
        // Calling the native walk again would resurrect the inner div.
        walk.skip_foreign_object.set(true);
        let missed = engine.Query().NodesAtPoint(&binding, svg, false).unwrap();
        assert!(!missed.contains(&inside));
        assert_eq!(walk.depth.get(), 0);
        // A gesture can merge the child and parent lists. The target
        // lives in the child, while the landing point is in the root.
        use interaction::input_events::{
            web::{GestureDevice, Type, WebGestureEvent},
            InputEvent,
        };
        let owner = frames[1].state.Owner().unwrap();
        walk.owner.set(Some(owner));

        // Capture uses a retained Node, even when a second Document has
        // allocated the same numeric id. Only the iframe owner is offset.
        let other = child
            .ReadView(|view| {
                let doc = view.dom.GetDocument();
                doc.NodeHandle(doc.FindNodeById(owner.Id()).unwrap())
            })
            .unwrap();
        assert_eq!(owner.Id(), other.Id());
        assert_ne!(owner.ArenaId(), other.ArenaId());
        let geometry = interaction::embedder::hit_test::FramePointerGeometry::new(
            binding.clone(), None, None,
        );
        let point = *HitTestLocation::FromPointF(gfx::PointF::new(32., 34.)).Point();
        assert!(geometry.CapturedHit(other, point).unwrap().is_none());
        let (hit, local) = geometry.CapturedHit(owner, point).unwrap().unwrap();
        assert_eq!(hit.node, owner);
        assert_eq!(local.left.ToFloat(), 16.);
        assert_eq!(local.top.ToFloat(), 34.);
        drop(hit);
        let mut tap = WebGestureEvent::new(
            Type::kGestureTapDown,
            0,
            Default::default(),
            GestureDevice::kTouchscreen,
        );
        tap.SetPositionInWidget(gfx::PointF::new(32., 34.));
        tap.SetPositionInScreen(gfx::PointF::new(32., 34.));
        tap.data.tap_down.width = 20.;
        tap.data.tap_down.height = 20.;
        tap.data.tap_down.tap_down_count = 1;
        let result = page.Dispatch(&InputEvent::Gesture(tap)).unwrap();
        assert_eq!(
            result.input_result,
            Some(interaction::output::WebInputEventResult::kHandledApplication)
        );
        assert!(walk.adjusted_child.get());

        // The child cancels its wheel. Chromium clears the entire latched
        // chain, so a Changed packet outside the iframe hits only the root.
        use interaction::input_events::{Offset, WheelEvent, WheelPhase};
        page.EnsureInteractionScrollOwners();
        let mut wheel = WheelEvent {
            compositor_owned: true,
            phase: WheelPhase::kBegan,
            position: Offset { x: 32., y: 34. },
            delta: Offset { x: 0., y: -32. },
            ..Default::default()
        };
        let result = page.Dispatch(&InputEvent::Wheel(wheel.clone())).unwrap();
        assert_eq!(walk.wheel_frames.get(), 2);
        assert_eq!(walk.wheel_events.get(), 1);
        assert!(result.default_prevented);
        assert!(!page.state.RootInteraction().unwrap().Query().HasRetainedWheelTarget());
        wheel.phase = WheelPhase::kChanged;
        wheel.position = Offset { x: 180., y: 24. };
        let result = page.Dispatch(&InputEvent::Wheel(wheel.clone())).unwrap();
        assert_eq!(walk.wheel_frames.get(), 3);
        assert_eq!(walk.wheel_events.get(), 2);
        assert!(!result.default_prevented);
        assert!(page.state.RootInteraction().unwrap().Query().HasRetainedWheelTarget());
        wheel.phase = WheelPhase::kEnded;
        wheel.delta.y = 0.;
        page.Dispatch(&InputEvent::Wheel(wheel)).unwrap();
        assert!(!page.state.RootInteraction().unwrap().Query().HasRetainedWheelTarget());

        // Drag target updates reenter the installed engine once per frame.
        // Even an unhandled child event must not be sent to the iframe owner.
        use crate::DragTargetPhase::{Cancel, Drop, Update};
        use interaction::mutation::{DragOperation, DragTargetAction};
        let root = page.Document().GetDocument().RootHandle();
        let (child_root, button) = child.ReadView(|view| {
            let doc = view.dom.GetDocument();
            let index = doc.FindElementByIdInTreeScope(doc.Root(), "drop").unwrap();
            (doc.RootHandle(), doc.NodeHandle(index))
        }).unwrap();
        let source_operations = DragOperation::Copy as u32;
        let enter = DragTargetAction::Enter { data: text_drag_data(), source_operations };
        let state = page.state.clone();
        let active_frame = || state.InteractionEngine().unwrap().AutoscrollAnimationFrame();
        assert_eq!(active_frame(), None);
        let mut drag = |action, position| {
            page.TargetSystemDrag(
                action, position, Some(position), 0, std::time::Instant::now(),
            ).unwrap()
        };
        let drag_point = (32., 34.);
        assert!(!drag(enter.clone(), drag_point).document_is_handling_drag);
        assert_eq!(active_frame(), Some(child.frame));
        drag(DragTargetAction::Leave, drag_point);
        assert_eq!(active_frame(), None);
        assert!(!drag(enter.clone(), drag_point).document_is_handling_drag);
        let over = drag(DragTargetAction::Update { source_operations }, drag_point);
        assert!(over.document_is_handling_drag);
        assert_eq!(over.operation, DragOperation::Copy);
        assert_eq!(active_frame(), Some(child.frame));
        drag(DragTargetAction::Drop { operation: over.operation }, drag_point);
        assert_eq!(active_frame(), None);
        assert_eq!(walk.drag_frames.take(), [
            (Update, root), (Update, child_root), (Cancel, root), (Cancel, child_root),
            (Update, root), (Update, child_root), (Update, root), (Update, child_root),
            (Drop, root), (Drop, child_root),
        ]);
        assert_eq!(walk.drag_events.take(),
            ["dragenter", "dragleave", "dragenter", "dragover", "drop"]
                .map(|kind| (kind.to_owned(), button)));

        // The new parent target sees dragenter before the previous child
        // processes the same update outside its bounds (event_handler.cc:1416).
        drag(enter, drag_point);
        let outside = (180., 24.);
        drag(DragTargetAction::Update { source_operations }, outside);
        drag(DragTargetAction::Leave, outside);
        let events = walk.drag_events.take();
        assert_eq!(events.iter().map(|(kind, _)| kind.as_str()).collect::<Vec<_>>(),
                   ["dragenter", "dragenter", "dragleave", "dragleave"]);
        assert_eq!(events[0].1, button);
        assert_eq!(events[1].1.ArenaId(), root.ArenaId());
        assert_eq!(events[2].1, button);
        assert_eq!(events[3].1, events[1].1);

        // An uncanceled file drop runs the child Document's default action.
        // The original File must reach that input even through its UA shadow.
        walk.allow_native_drop.set(true);
        let file = fileapi::file::File::CreateForUserProvidedFile(
            "sample.txt".into(), "sample.txt".into(), "text/plain".into(), 0,
            std::sync::Arc::from(&b"sample"[..]),
        );
        let mut data = text_drag_data();
        let payload = std::sync::Arc::make_mut(&mut data);
        payload.strings.clear();
        payload.file_items.push(file.clone());
        let upload = (32., 62.);
        let over = drag(DragTargetAction::Enter { data, source_operations }, upload);
        assert!(over.document_is_handling_drag);
        assert_eq!(over.operation, DragOperation::Copy);
        drag(DragTargetAction::Drop { operation: over.operation }, upload);
        child.ReadView(|view| {
            let doc = view.dom.GetDocument();
            let index = doc.FindElementByIdInTreeScope(doc.Root(), "upload").unwrap();
            let files = doc.InputFiles(index).unwrap();
            assert_eq!(files.length(), 1);
            assert!(std::sync::Arc::ptr_eq(&files.item(0).unwrap(), &file));
        }).unwrap();

        // At the very same point FrameSelection::Contains must query the
        // parent's LayoutView. A collapsed or missing selection would skip
        // traversal entirely, so verify the request reached the engine.
        let text = {
            let doc = page.Document();
            let tree = doc.GetDocument();
            let div = tree.FindElementByIdInTreeScope(tree.Root(), "range").unwrap();
            tree.Node(tree.Node(div).Children()[0]).Id()
        };
        // This direct FrameSelection call runs outside Page::Dispatch.
        // Like input dispatch, it can lazily allocate inline offset mappings.
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        let frame = page.state.RootInteraction().unwrap();
        let boundary = |offset| dom::DOMBoundaryPoint { node_id: text, offset };
        assert!(frame.SetDOMSelectionFromRange(Some(dom::DOMStaticRange {
            start: boundary(0),
            end: boundary(8),
        })));
        walk.local_selection.set(false);
        walk.child.set(false);
        walk.child_fragment.set(false);
        assert!(!frame.EditingPositions().SelectionContains(&point));
        assert!(walk.local_selection.get());
        assert!(!walk.child.get());
        assert!(!walk.child_fragment.get());
        assert!(!interaction::embedder::frame::IsFrameViewOpen());
    });
}

#[test]
fn control_binding_and_spin_button_reach_the_installed_selection_engine() {
    use crate::validation::{
        ValidationMessageFrame, ValidationMessageOutput, ValidationMessageSink,
        ValidationMessageUpdate,
    };
    use crate::{
        ControlSelectionSource, FormSubmissionTrigger, IFormSubmissionEngine,
        IFormValidationEngine, IValidationMessageEngine, RequestSubmitError, ValidationTarget,
    };

    #[derive(Default)]
    struct FormCalls {
        evaluated: Cell<usize>,
        checks: std::cell::RefCell<Vec<(ValidationTarget, bool)>>,
        submissions: std::cell::RefCell<Vec<(FormSubmissionTrigger, Option<u64>)>>,
    }
    struct Forms(Rc<FormCalls>);
    impl IFormValidationEngine for Forms {
        fn EvaluateControl(
            &self, input: crate::ControlValidationInput<'_>,
        ) -> Result<crate::ControlValidation, interaction::forms::ValidationRequired> {
            self.0.evaluated.set(self.0.evaluated.get() + 1);
            crate::FormValidationEngine.EvaluateControl(input)
        }
        fn CheckValidity(
            &self, input: &crate::FormValidationInput<'_>,
        ) -> Result<bool, interaction::forms::ValidationRequired> {
            self.0.checks.borrow_mut().push((input.target, input.report));
            crate::FormValidationEngine.CheckValidity(input)
        }
    }
    impl IFormSubmissionEngine for Forms {
        fn Submit(&self, input: &crate::FormSubmissionInput<'_>) -> Result<(), RequestSubmitError> {
            self.0.submissions.borrow_mut().push((input.trigger, input.submitter));
            crate::FormSubmissionEngine.Submit(input)
        }
    }

    struct Messages {
        inner: crate::ValidationMessageEngine,
        visible: Rc<Cell<Option<u64>>>,
    }
    impl IValidationMessageEngine for Messages {
        fn SetSink(&self, sink: ValidationMessageSink) {
            let visible = self.visible.clone();
            self.inner.SetSink(Rc::new(move |output| {
                assert!(!interaction::embedder::frame::IsFrameViewOpen());
                match &output {
                    ValidationMessageOutput::Update(ValidationMessageUpdate::Show {
                        control, anchor, message,
                    }) => {
                        assert!(anchor.width > 0. && anchor.height > 0.);
                        assert!(!message.is_empty());
                        visible.set(Some(*control));
                    }
                    ValidationMessageOutput::Update(ValidationMessageUpdate::Hide { control, .. }) => {
                        assert_eq!(visible.take(), Some(*control));
                    }
                    ValidationMessageOutput::Visibility(event) => {
                        assert_eq!(event.visible, visible.get() == Some(event.control));
                    }
                }
                sink(output);
            }));
        }
        fn AttachFrame(&self, frame: ValidationMessageFrame) {
            self.inner.AttachFrame(frame);
        }
        fn FrameDetached(&self, frame: InteractionFrameId) {
            self.inner.FrameDetached(frame);
        }
        fn ShowValidationMessage(&self, document: u128, control: u64, text: &[u16], sub: &[u16]) {
            self.inner.ShowValidationMessage(document, control, text, sub);
        }
        fn HideValidationMessage(&self, document: u128, control: u64) {
            self.inner.HideValidationMessage(document, control);
        }
        fn HideValidationMessageImmediately(&self) {
            self.inner.HideValidationMessageImmediately();
        }
        fn DidChangeFocusTo(&self, frame: InteractionFrameId, focused: Option<u64>) {
            self.inner.DidChangeFocusTo(frame, focused);
        }
        fn UpdatePrePaint(&self) {
            self.inner.UpdatePrePaint();
        }
    }
    use interaction::events::MouseEvent;

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Rc::new(Calls::default());
        let visible = Rc::new(Cell::new(None));
        let forms = Rc::new(FormCalls::default());
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        config.rendering.interaction = Some(
            InteractionComponents {
                selection: Some(Box::new(Selection(calls.clone()))),
                default_actions: Some(Rc::new(crate::DefaultActionEngine::new(
                    Box::new(crate::ActivationEngine::default()),
                    Box::new(Forms(forms.clone())),
                    Box::new(Forms(forms.clone())),
                    Box::new(crate::FormDataEngine),
                    Box::new(crate::FormResetEngine),
                    Box::new(crate::FormHistoryEngine),
                    Box::new(crate::TemporalInputEngine),
                    Box::new(crate::SpinButtonEngine),
                    Box::new(crate::RangeInputEngine),
                    Box::new(crate::KeyboardDefaultEngine),
                    Box::new(crate::AnchorEngine),
                    Box::new(crate::PickerEngine::default()),
                    Box::new(crate::PopupEngine::default()),
                    Box::new(crate::SelectControlEngine::default()),
                    Box::new(Messages {
                        inner: crate::ValidationMessageEngine::default(),
                        visible: visible.clone(),
                    }),
                ))),
                ..Default::default()
            }
            .into(),
        );
        let mut page = Page::new(config).unwrap();
        crate::test_thread::InstallInteractionTextSettings(&mut page);
        page.ParseDocumentSource(concat!(
            "<!doctype html><input type=number id=amount value=12>",
            "<form id=order method=dialog><input id=missing required>",
            "<button id=skip formnovalidate>Send</button></form>",
        ))
            .unwrap();
        page.RunTask().unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();

        let frame = page.state.RootInteraction().unwrap();
        let document = page.MainDocument().engines.document.Handle();
        let input = id(&page.state, "amount");
        let spin = {
            let owner = document.borrow();
            let dom = owner.GetDocument();
            let index = dom.FindNodeById(input).unwrap();
            dom.Node(dom.TextFieldSpinButton(index).unwrap()).Id()
        };
        assert!(frame.SetTextControlSelectionRange(&document, input, 0, 1, false));
        assert_eq!(
            calls.control.take(),
            Some((input, ControlSelectionSource::Binding))
        );

        let clock = frame.Query().EventClock();
        for kind in ["mousedown", "mouseup"] {
            let event = MouseEvent::CreateFromScript(
                None,
                kind,
                &Default::default(),
                clock.as_ref(),
                Default::default(),
            );
            frame.DispatchNativeDOMEvent(EventRef::new(event), spin, &document);
        }
        assert_eq!(
            calls.control.take(),
            Some((input, ControlSelectionSource::DefaultAction))
        );

        // A real ListedElement report travels through the Page's ChromeClient
        // and the supplied validation child, including its overlay and AX sink.
        let missing = id(&page.state, "missing");
        forms.evaluated.set(0);
        let value = frame.Query().FormValidation().ControlValidity(&document, missing).unwrap();
        assert!(value.validity.value_missing);
        assert_eq!(forms.evaluated.take(), 1, "script validity must reach the installed evaluator");
        assert!(!frame.CheckValidity(&document, missing, false).unwrap());
        assert!(forms.evaluated.take() > 0, "native checks must use the same evaluator");
        assert_eq!(visible.get(), None);
        let form = id(&page.state, "order");
        let skip = id(&page.state, "skip");
        assert!(!frame.CheckValidity(&document, form, false).unwrap());
        assert_eq!(visible.get(), None);
        assert_eq!(frame.SubmitForm(&document, form, Some(missing), true),
                   Err(RequestSubmitError::NotSubmitButton));
        // Script submit and formnovalidate bypass interactive checks. An
        // ordinary requestSubmit must reach the same child as reportValidity.
        frame.SubmitForm(&document, form, None, false).unwrap();
        frame.SubmitForm(&document, form, Some(skip), true).unwrap();
        frame.SubmitForm(&document, form, None, true).unwrap();
        assert_eq!(forms.submissions.take(), [
            (FormSubmissionTrigger::Request, Some(missing)),
            (FormSubmissionTrigger::Script, None),
            (FormSubmissionTrigger::Request, Some(skip)),
            (FormSubmissionTrigger::Request, None),
        ]);
        assert!(!frame.CheckValidity(&document, missing, true).unwrap());
        assert_eq!(forms.checks.take(), [
            (ValidationTarget::Control(missing), false),
            (ValidationTarget::Form(form), false),
            (ValidationTarget::Form(form), true),
            (ValidationTarget::Control(missing), true),
        ]);
        assert_eq!(visible.get(), Some(missing));
        page.state.InteractionEngine().unwrap().DidUpdateLifecycle(page.state.FrameTree().root);
        assert_eq!(visible.get(), Some(missing));
        page.state.MainFrame().DetachFocus();
        assert_eq!(visible.get(), None);
    });
}

mod clipboard_commands;
mod control_insertion;
mod drop_editing;
mod editor_commands;
mod block_formatting;
mod format_commands;
mod fragment_commands;
mod list_commands;
mod move_commands;
mod selection_commands;
mod delete_commands;
mod typing_commands;
mod history_commands;
mod history_replay;
mod style_commands;
mod apply_style;
mod paragraph_move;
mod whitespace_rebalance;
mod paragraph_break;
mod typing_deletion;
mod text_insertion;
mod selection_deletion;
mod selection_editing;
mod pointer_selection;
mod selection_geometry;
mod selection_handles;
mod caret;
mod selection_ranges;
mod selection_replacement;
mod text_input;
mod trusted_types_exec_command;

#[test]
fn selecting_the_same_endpoints_again_discards_the_previous_api_range() {
    use interaction::editor::{DocumentEditorCommandOperation, DocumentEditorCommandResult};

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        config.rendering.interaction = Some(InteractionComponents::default().into());
        let mut page = Page::new(config).unwrap();
        crate::test_thread::InstallInteractionTextSettings(&mut page);
        page.ParseDocumentSource("<!doctype html><body><p>select this text</p></body>")
            .unwrap();
        page.RunTask().unwrap();
        let mut pixels = vec![0u32; 320 * 200];
        page.PaintInto(320, 200, 1., &mut pixels, PixelFormat::Rgba8888, 320)
            .unwrap();

        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        let frame = page.state.RootInteraction().unwrap();
        let document = page.MainDocument().engines.document.Handle();
        let execute = |name: &str| {
            let result = frame.DocumentEditorCommand(
                &document,
                DocumentEditorCommandOperation::Execute,
                name,
                "",
            );
            assert!(
                matches!(result, Ok(DocumentEditorCommandResult::Boolean(true))),
                "{name}"
            );
        };

        // SelectAll selects the root's children. The API exposes visible
        // positions until a script explicitly supplies an unadjusted Range.
        execute("SelectAll");
        let raw = frame.Query().DOMSelectionSnapshot(&document).unwrap();
        // A different Document may be in the middle of a mutation.
        // Its arena must not be borrowed to project this frame's positions.
        {
            let other = Rc::new(std::cell::RefCell::new(dom::DOM::new()));
            let _write = other.borrow_mut();
            assert!(frame.Query().DOMSelectionSnapshot(&other).is_none());
            assert!(frame.Query().DOMSelectionRangeSnapshot(&other).is_none());
        }
        let visible = frame.Query().DOMSelectionRangeSnapshot(&document).unwrap();
        assert_ne!(raw, visible);
        assert!(frame.SetDOMSelectionFromRange(Some(dom::DOMStaticRange {
            start: raw.anchor,
            end: raw.focus,
        })));
        assert_eq!(
            frame.Query().DOMSelectionRangeSnapshot(&document),
            Some(raw)
        );

        // No intermediate Range read can evict the stale entry for us.
        execute("Unselect");
        assert!(frame.Query().DOMSelectionSnapshot(&document).is_none());
        execute("SelectAll");
        assert_eq!(frame.Query().DOMSelectionSnapshot(&document), Some(raw));
        assert_eq!(
            frame.Query().DOMSelectionRangeSnapshot(&document),
            Some(visible)
        );
    });
}

#[test]
fn frame_mutations_apply_synchronously_and_ignore_detached_frames() {
    use interaction::embedder::frame::{FrameMutation, ScrollOffsetMutation};
    use interaction::output::InteractionOutput;
    use layout_style::style::scroll_enums::mojom::blink::ScrollType;

    crate::test_thread::run(|| {
        let page = state(concat!(
            "<!doctype html><div id=scroller style='width:80px;height:40px;overflow:auto'>",
            "<div style='height:480px'></div></div>"
        ));
        update_style_and_layout(&page);
        let node = id(&page, "scroller");
        let binding = crate::page::frame_view_host::FrameViewHost::Binding(page.MainFrame()).unwrap();
        let offset = || binding.ReadView(|view| {
            view.layout.Scroll().ScrollOffset(node).unwrap().y
        }).unwrap();
        let scroll = |y| FrameMutation::ScrollOffset(ScrollOffsetMutation {
            node_id: node,
            offset: gfx::Vector2dF::new(0., y),
            scroll_type: ScrollType::kProgrammatic,
        });
        binding.Apply(scroll(18.));
        assert_eq!(offset(), 18.);
        binding.host.Apply(u64::MAX, scroll(31.));
        assert_eq!(offset(), 18.);
        let mut activities = None;
        binding.host.Apply(u64::MAX, FrameMutation::TakeScrollbarActivities(&mut activities));
        assert!(activities.is_none());
        binding.Apply(FrameMutation::TakeScrollbarActivities(&mut activities));
        assert!(activities.is_some());

        let attr = DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: node,
            name: "data-test".into(),
            value: "first".into(),
            ..Default::default()
        };
        page.ApplyInteractionOutput(binding.frame, InteractionOutput::DocumentMutation(&attr));
        let doc = main_document(&page);
        let owner = doc.engines.document.borrow();
        let document = owner.GetDocument();
        let index = document.FindNodeById(node).unwrap();
        assert_eq!(
            document
                .Node(index)
                .FindAttribute("data-test")
                .unwrap()
                .value,
            attr.value
        );
    });
}

#[test]
fn interaction_output_reentry_and_replacement_share_one_frame_route() {
    use interaction::output::{
        FrameMutation, IInteractionOutput, InteractionOutput, OutputMutation, PageOutputSink,
    };

    struct Trace {
        next: PageOutputSink,
        calls: Rc<RefCell<Vec<(u64, &'static str)>>>,
    }
    impl IInteractionOutput for Trace {
        fn Apply(&self, output: OutputMutation<'_>) {
            if let OutputMutation::Frame { frame, mutation } = &output {
                let kind = match mutation {
                    InteractionOutput::DocumentState { .. } => "document",
                    InteractionOutput::FrameMutation(_) => "frame",
                    _ => "other",
                };
                self.calls.borrow_mut().push((*frame, kind));
                if let InteractionOutput::DocumentState {
                    owner,
                    mutation:
                        dom::DocumentInteractionMutation::UserAction(
                            dom::UserActionMutation::Keyboard { .. },
                        ),
                } = mutation
                {
                    // Dispatch another change synchronously before forwarding.
                    // Neither the Document nor the sink slot can be borrowed.
                    assert!(owner.try_borrow_mut().is_ok());
                    dom::FocusMutation::SequentialStart(None).Emit(owner);
                }
            }
            self.next.Apply(output);
        }
    }

    crate::test_thread::run(|| {
        let page = state("<!doctype html><input id=target>");
        update_style_and_layout(&page);
        let engine = page.InteractionEngine().unwrap();
        let original = engine.Output().unwrap();
        let calls = Rc::new(RefCell::new(Vec::new()));
        engine.SetOutput(Rc::new(Trace { next: original.clone(), calls: calls.clone() }));
        let binding = crate::page::frame_view_host::FrameViewHost::Binding(page.MainFrame()).unwrap();
        let document = main_document(&page).engines.document.Handle();
        let mut previous = true;
        dom::UserActionMutation::Keyboard { previous: &mut previous }.Emit(&document);
        assert!(!previous);
        assert!(document.borrow().GetDocument().HadKeyboardEvent());
        let mut activities = None;
        binding.Apply(FrameMutation::TakeScrollbarActivities(&mut activities));
        assert!(activities.is_some());
        let frame = binding.frame;
        assert_eq!(
            &*calls.borrow(),
            &[(frame, "document"), (frame, "document"), (frame, "frame")]
        );

        engine.SetOutput(original);
        dom::UserActionMutation::Keyboard { previous: &mut previous }.Emit(&document);
        assert!(previous);
        assert_eq!(calls.borrow().len(), 3);
    });
}

#[test]
fn attached_clients_cannot_write_past_a_replaced_output() {
    use interaction::embedder::frame::doors::{
        FrameAttachment, PrimaryClipboardSnapshot, ScrollbarGesture, SystemDragRequest,
        SystemDragSupport,
    };
    use interaction::input_events::web::{ScrollGranularity, Type};
    use interaction::output::{EditingMutation, HostMutation, IInteractionOutput, OutputMutation};

    // Capture exactly what an injected component receives, before replacing
    // the output. No browser test helper should be needed to route these calls.
    struct Capture(Rc<RefCell<Option<(u64, FrameAttachment)>>>);
    impl crate::IFocusEngine for Capture {
        fn Attach(&self, ctx: AttachedFrame<'_>) {
            self.0.replace(Some((ctx.id, ctx.services.clone())));
        }
        fn IsActive(&self) -> bool { false }
        fn IsFocused(&self) -> bool { false }
        fn SetPageActive(&self, _: &Interaction<'_>, _: &InteractionDocument, _: bool) {}
    }
    #[derive(Default)]
    struct Intercept(RefCell<Vec<(u64, &'static str)>>);
    impl IInteractionOutput for Intercept {
        fn Apply(&self, change: OutputMutation<'_>) {
            let item = match change {
                OutputMutation::Editing { frame, output } => (frame, match output.mutation {
                    EditingMutation::Selection(_) => "selection",
                    EditingMutation::EnableCaret(_, _) => "caret",
                    _ => panic!("unexpected editing output"),
                }),
                OutputMutation::Host(output) => (output.frame, match output.mutation {
                    HostMutation::NavigateDroppedURL { url, .. } => {
                        assert_eq!(url, "https://example.org/");
                        "navigate"
                    }
                    HostMutation::ScrollbarGesture(_, reply) => {
                        *reply = Err(std::io::ErrorKind::Interrupted.into());
                        "scroll"
                    }
                    HostMutation::StartDragging(_, reply) => {
                        *reply = SystemDragSupport::Supported;
                        "drag"
                    }
                    HostMutation::ClosePopupMenu { .. } => "close",
                    HostMutation::WriteClipboard(_, reply) => {
                        *reply = Ok(());
                        "clipboard"
                    }
                    HostMutation::RequestAnimationFrame => "animation",
                    _ => panic!("unexpected host output"),
                }),
                OutputMutation::Frame { frame, .. } => (frame, "frame"),
                _ => panic!("unexpected page output"),
            };
            self.0.borrow_mut().push(item);
        }
    }
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let capture = Rc::new(RefCell::new(None));
        let components = InteractionComponents {
            focus: Some(Box::new(Capture(capture.clone()))),
            ..Default::default()
        };
        let config = PageConfig::new(
            &context, 320., 200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, Some(components.into())),
        );
        let mut page = Page::new(config).unwrap();
        page.ParseDocumentSource("<!doctype html><input>").unwrap();
        let (frame, services) = capture.take().unwrap();
        let engine = page.state.InteractionEngine().unwrap();
        let original = engine.Output().unwrap();
        let intercept = Rc::new(Intercept::default());
        engine.SetOutput(intercept.clone());
        let selection = &services.editing.selections;
        let before = selection.SelectionHandlesVisible();
        selection.SetSelectionHandlesVisible(!before);
        assert_eq!(selection.SelectionHandlesVisible(), before);
        let mut changed = false;
        services.editing.Emit(EditingMutation::EnableCaret(true, &mut changed));
        assert!(!changed);
        services.client.NavigateDroppedURL("https://example.org/", true, true);
        let result = services.scheduler.PostInputToImpl(ScrollbarGesture {
            scroll_element_id: foundation::CompositorElementId::new(1),
            delta: gfx::Vector2dF::default(),
            granularity: ScrollGranularity::kScrollByPixel,
            gesture_type: Type::kGestureScrollBegin,
        });
        assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::Interrupted);
        let drag = services.chrome.StartDragging(frame, SystemDragRequest {
            data: std::sync::Arc::try_unwrap(text_drag_data()).ok().unwrap(),
            source_operations: 1,
            image: None,
            cursor_offset: (0, 0),
            drag_object_rect: gfx::Rect::default(),
            pointer_id: 1,
        });
        assert_eq!(drag, SystemDragSupport::Supported);
        services.chrome.ClosePopupMenu(frame, 1, 2);
        services.chrome.WriteClipboard(&PrimaryClipboardSnapshot::default()).unwrap();
        page.state.animation_begin_frame_requested.set(false);
        services.scheduler.RequestAnimationFrame(frame);
        assert!(!page.state.animation_begin_frame_requested.get());
        let mut activities = None;
        services.host.Apply(frame, interaction::output::FrameMutation::TakeScrollbarActivities(&mut activities));
        assert!(activities.is_none());
        assert_eq!(&*intercept.0.borrow(), &[
            (frame, "selection"), (frame, "caret"), (frame, "navigate"), (frame, "scroll"),
            (frame, "drag"), (frame, "close"), (frame, "clipboard"), (frame, "animation"), (frame, "frame"),
        ]);
        engine.SetOutput(original);
        selection.SetSelectionHandlesVisible(!before);
        assert_eq!(selection.SelectionHandlesVisible(), !before);
        services.scheduler.RequestAnimationFrame(frame);
        assert!(page.state.animation_begin_frame_requested.get());
    });
}
