//! The Web Animations API's facade wiring (group 9c): the Window store lent
//! to the animation area (`webapi_animation::AnimationStore`) and to the
//! DOM area's Animatable members (`webapi_dom::animatable::AnimatableStore`),
//! the routing of their generated calls and the frame hooks
//! (ScriptedAnimationController's animation-frame events,
//! PendingAnimations' posted promise task).
//!
//! The cross-area hand-offs are here: the events area's
//! AnimationPlaybackEvent, the CSS area's computed values (neutral
//! keyframes) and Element.animate / getAnimations / Document.timeline /
//! getAnimations (DOM area members whose objects are the animation
//! area's). The timing model is the Page's AnimationEngine, reached through
//! the `AnimationHost` door of `DOMBindingsHost`.
use super::*;
use webapi_animation::window_animations::{self as animations, WindowAnimationState};

impl WindowWrapperStore {
    fn WebAnimations(&self) -> Option<&WindowAnimationState> {
        self.animation.first()?.as_deref()
    }
}

impl webapi_animation::AnimationStore for WindowWrapperStore {
    fn AnimationState(&self) -> &WindowAnimationState {
        self.WebAnimations().expect("Web Animations installed")
    }
    fn WeakAnimationStore(&self) -> Weak<Self> {
        self.self_.clone()
    }
    fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget> {
        WindowAreaStore::CreateEventTarget(self, id)
    }
    fn EventClock(&self) -> Option<Rc<dyn EventClock>> {
        self.events.Clock()
    }
    fn WithAnimationEventInvocation(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn ScopedEventListenerInvoker),
    ) {
        WindowAreaStore::WithEventInvocation(self, runtime, callback)
    }
    fn CreateAnimationPlaybackEvent(
        &self,
        clock: &dyn EventClock,
        event_type: &str,
        current_time: Option<f64>,
        timeline_time: Option<f64>,
    ) -> EventRef {
        webapi_events::script_event_binding::CreateAnimationPlaybackEvent(
            clock,
            event_type,
            current_time,
            timeline_time,
        )
    }
    /// CSSComputedStyleDeclaration::GetPropertyValue of each property after
    /// the Page's style update (the underlying values of neutral
    /// keyframes).
    fn UnderlyingValues(&self, node: u64, properties: &[String]) -> Vec<cssom::CSSDeclaration> {
        let Some(host) = self.WebAnimations().and_then(WindowAnimationState::Host) else {
            return Vec::new();
        };
        host.UpdateStyle(node);
        let Some(document) = self.events.Document().borrow().upgrade() else {
            return Vec::new();
        };
        let Some(index) = document.borrow().GetDocument().FindNodeById(node) else {
            return Vec::new();
        };
        properties
            .iter()
            .filter_map(|property| {
                let result = webapi_css::computed_style::GetPropertyValue(
                    &document,
                    index,
                    webapi_css::computed_style::ComputedStylePseudo::None,
                    property,
                    None,
                    None,
                    None,
                    None,
                )?;
                match result.value {
                    HostValue::String(value) if !value.is_empty() => Some(cssom::CSSDeclaration {
                        property: property.clone(),
                        value,
                        important: false,
                    }),
                    _ => None,
                }
            })
            .collect()
    }
    fn IsElement(&self, id: u64) -> bool {
        let Some(document) = self.events.Document().borrow().upgrade() else {
            return false;
        };
        let owner = document.borrow();
        let document = owner.GetDocument();
        document
            .FindNodeById(id)
            .is_some_and(|index| document.Node(index).Type() == DOMNodeType::kElement)
    }
    fn PostAnimationTask(&self, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) {
        self.PostWindowTask(task);
    }
    /// The shadow-including tree position of `node` (Node::
    /// compareDocumentPosition's tree order over the Document arena): per
    /// ancestor from the Document down, its child index, a shadow root
    /// (-1) before its host's children.
    fn TreePosition(&self, node: u64) -> Option<Vec<isize>> {
        let document = self.events.Document().borrow().upgrade()?;
        let owner = document.borrow();
        let document = owner.GetDocument();
        let mut index = document.FindNodeById(node)?;
        let mut position = Vec::new();
        loop {
            if let Some(parent) = document.Node(index).Parent() {
                let child = document
                    .Node(parent)
                    .Children()
                    .iter()
                    .position(|child| *child == index)
                    .map_or(isize::MAX, |child| child as isize);
                position.push(child);
                index = parent;
                continue;
            }
            if let Some(host) = document.ShadowHost(index) {
                position.push(-1);
                index = host;
                continue;
            }
            break;
        }
        position.reverse();
        Some(position)
    }
}

impl WindowWrapperStore {
    /// Whether node `target` is `root` or a shadow-including descendant of
    /// it (Animatable::getAnimations with `subtree`), or with `root` None
    /// connected to the Document (DocumentAnimations::getAnimations).
    fn AnimationTargetIn(&self, target: u64, root: Option<u64>) -> bool {
        let Some(document) = self.events.Document().borrow().upgrade() else {
            return false;
        };
        let owner = document.borrow();
        let document = owner.GetDocument();
        let Some(mut index) = document.FindNodeById(target) else {
            return false;
        };
        let root = match root {
            Some(root) => match document.FindNodeById(root) {
                Some(root) => Some(root),
                None => return false,
            },
            None => None,
        };
        loop {
            if Some(index) == root {
                return true;
            }
            if let Some(parent) = document.Node(index).Parent() {
                index = parent;
                continue;
            }
            if let Some(host) = document.ShadowHost(index) {
                index = host;
                continue;
            }
            return root.is_none() && document.Node(index).Type() == DOMNodeType::kDocument;
        }
    }
}

impl webapi_dom::animatable::AnimatableStore for WindowWrapperStore {
    fn Animate(
        &self,
        element: u64,
        keyframes: &HostValue,
        options: &HostValue,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        let Some(store) = self.self_.upgrade() else {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
        };
        animations::Animate(&store, runtime, element, keyframes, options)
    }
    fn ElementAnimations(&self, element: u64, subtree: bool) -> HostResult {
        let Some(store) = self.self_.upgrade() else {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
        };
        animations::GetAnimations(&store, element, &|target| {
            target == element || (subtree && self.AnimationTargetIn(target, Some(element)))
        })
    }
    fn DocumentTimeline(&self, _document: u64) -> HostResult {
        let Some(store) = self.self_.upgrade() else {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
        };
        animations::DocumentTimelineWrapper(&store)
    }
    fn DocumentAnimations(&self, document: u64) -> HostResult {
        let Some(store) = self.self_.upgrade() else {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
        };
        animations::GetAnimations(&store, document, &|target| self.AnimationTargetIn(target, None))
    }
}

impl DOMJavaScriptBindings {
    // Keep the build constant at the dispatch boundary. The per-Window
    // lookup alone may survive cross-unit compilation in a core build.
    pub(crate) fn HasWebAnimations(&self) -> bool {
        crate::modules::WebAnimations::AVAILABLE && self.window_store.WebAnimations().is_some()
    }

    /// A Document replaced in the same Window binds its own animation host.
    fn BindAnimationHost(&self) {
        if let Some(state) = self.window_store.WebAnimations() {
            state.BindHost(&self.services.host.animation);
        }
    }

    /// `PrepareAnimationMember` for a generated attribute getter: `call` is
    /// a raw `__domAttributeGetter(receiver, interface, member, ..)` call
    /// on the global (receiver id 0, `kCall`, no symbol, no
    /// `HostCall::binding`) whose second and third arguments are the
    /// strings `interface` and `member`.
    ///
    /// Equivalent to `PrepareAnimationMember(call, local)`: such a call
    /// reads as `GeneratedCall::Getter { interface, member }`
    /// (`GeneratedCall::Read`: no binding, so `FromWire`). The animation
    /// area's `PrepareAnimationMember` answers a getter only in its arm
    /// guarded by `ANIMATION_INTERFACES.contains(interface)` (its other
    /// arms are Construct / Setter / Operation, and `_` returns `None`);
    /// the DOM area's `PrepareAnimatableMember` answers a getter only for
    /// the literal pair (`Document`, `timeline`) (its other arms are
    /// operations). For any other pair both return `None` without effect,
    /// and the only work left is the animation host binding, run here as
    /// `PrepareAnimationMember` runs it first. Both string tests depend on
    /// the (interface, member) pair alone; the receiver is never read
    /// before them, so the skipped `local` lookups had no effect either.
    pub(in crate::dom_bindings) fn PrepareAnimationGetter(
        &self,
        call: &HostCall<'_>,
        interface: &str,
        member: &str,
        local: &dyn Fn(&HostValue) -> Option<u64>,
    ) -> Option<HostContinuation> {
        if !self.HasWebAnimations() {
            return None;
        }
        if (interface == "Document" && member == "timeline")
            || animations::ANIMATION_INTERFACES.contains(&interface)
        {
            return self.PrepareAnimationMember(call, local);
        }
        self.BindAnimationHost();
        None
    }

    /// The generated Animation / AnimationEffect / KeyframeEffect /
    /// AnimationTimeline / DocumentTimeline members
    /// (`webapi_animation::window_animations`) and Element / Document's
    /// animation members (`webapi_dom::animatable`).
    pub(in crate::dom_bindings) fn PrepareAnimationMember(
        &self,
        call: &HostCall<'_>,
        local: &dyn Fn(&HostValue) -> Option<u64>,
    ) -> Option<HostContinuation> {
        if !self.HasWebAnimations() {
            return None;
        }
        self.BindAnimationHost();
        let store = &self.window_store;
        animations::PrepareAnimationMember(store, call, local).or_else(|| {
            webapi_dom::animatable::PrepareAnimatableMember(
                store,
                call,
                local,
                &|id| self.ImplementsDOMInterface(id, "Element"),
                &|id| self.ImplementsDOMInterface(id, "Document"),
            )
        })
    }

    /// The animation area's receiver brand checks.
    pub(in crate::dom_bindings) fn AnimationImplements(
        &self,
        receiver: HostObjectId,
        interface: &str,
    ) -> Option<bool> {
        if !self.HasWebAnimations() {
            return None;
        }
        animations::Implements(&*self.window_store, receiver, interface)
    }

    /// Whether AnimationPlaybackEvents wait for the next animation frame.
    pub fn HasPendingAnimationEvents(&self) -> bool {
        crate::modules::WebAnimations::AVAILABLE
            && self.window_store.WebAnimations().is_some_and(WindowAnimationState::HasPendingEvents)
    }

    /// The frame's animation step before the requestAnimationFrame
    /// callbacks (the notifications of DocumentAnimations::
    /// UpdateAnimationTimingForAnimationFrame, its microtask checkpoint and
    /// the queued AnimationPlaybackEvents), run without this bindings
    /// borrow.
    pub fn AnimationFrameDispatch(&self) -> Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)> {
        self.BindAnimationHost();
        let owner = self.window_store.clone();
        Box::new(move |runtime| animations::DispatchAnimationFrameEvents(&owner, runtime))
    }

    /// PendingAnimations::Update's notifications settle in a posted task.
    pub fn PostAnimationNotifications(&self) {
        if !self.HasWebAnimations() {
            return;
        }
        self.BindAnimationHost();
        animations::PostPendingNotifications(&self.window_store);
    }
}
