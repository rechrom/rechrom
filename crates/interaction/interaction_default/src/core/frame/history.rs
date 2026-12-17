//! Chromium core/frame/history.cc:87-197,246-372. Window-scoped History
//! owner; the frame lends its current loader and routes browser traversals.
use crate::core::{
    html::anchor_element_utils::NavigateDispatchResult,
    navigation_api::navigation_api::NavigationApiEnvironment,
    navigation_api::navigate_event_dispatch_params::{
        FrameLoadType, NavigateEventDispatchParams, NavigateEventType,
    },
};
use interaction_event_dispatch::bindings::script_invocation::{
    ScriptInvocation, ScriptNativeObject, Value,
};
use navigation_history::{ScrollRestorationType, SerializedScriptValue};
use std::{cell::RefCell, rc::Rc};

struct CachedState {
    serialized: Option<Rc<dyn SerializedScriptValue>>,
    value: Value,
}
pub struct History {
    environment: Rc<dyn NavigationApiEnvironment>,
    // V8 private History state cache is per wrapper/world. Retain the exact
    // serialization identity, even when a replace reuses its HistoryItem.
    // One entry per world in first-read order, replaced in place: the
    // wrapper store numbers this object's trace slots in visiting order
    // (`VisitScriptValues`), so a world's cached state keeps its slot across
    // traces instead of following a hash map's iteration order.
    states: RefCell<Vec<(u64, CachedState)>>,
}
impl History {
    pub fn new(environment: Rc<dyn NavigationApiEnvironment>) -> Rc<Self> {
        Rc::new(Self {
            environment,
            states: Default::default(),
        })
    }
    fn CheckActive(&self, invocation: &dyn ScriptInvocation) -> Result<(), Value> {
        if self.environment.IsFullyActive() {
            Ok(())
        } else {
            Err(invocation.DOMException(
                "SecurityError",
                "May not use a History object associated with a Document that is not fully active",
            ))
        }
    }
    fn StateInternal(&self) -> Option<Rc<dyn SerializedScriptValue>> {
        if !self.environment.IsFullyActive() {
            return None;
        }
        self.environment
            .GetHistoryItem()
            .and_then(|item| item.StateObject())
    }
    pub fn IsSameAsCurrentState(&self, state: &Option<Rc<dyn SerializedScriptValue>>) -> bool {
        SameState(&self.StateInternal(), state)
    }
    pub fn StateHelper(&self, invocation: &dyn ScriptInvocation) -> Result<Value, Value> {
        let current = self.StateInternal();
        let world = invocation.WorldIdentity();
        if let Some((_, cached)) = self.states.borrow().iter().find(|(w, _)| *w == world) {
            if SameState(&cached.serialized, &current) {
                return Ok(cached.value.clone());
            }
        }
        self.CheckActive(invocation)?;
        let value = current.as_ref().map_or_else(
            || Ok(invocation.Null()),
            |state| invocation.Deserialize(state),
        )?;
        let cached = CachedState {
            serialized: current,
            value: value.clone(),
        };
        let mut states = self.states.borrow_mut();
        match states.iter_mut().find(|(w, _)| *w == world) {
            Some((_, slot)) => *slot = cached,
            None => states.push((world, cached)),
        }
        Ok(value)
    }
    pub fn Length(&self, invocation: &dyn ScriptInvocation) -> Result<usize, Value> {
        self.CheckActive(invocation)?;
        Ok(self.environment.BackForwardLength())
    }
    pub fn ScrollRestoration(
        &self,
        invocation: &dyn ScriptInvocation,
    ) -> Result<ScrollRestorationType, Value> {
        self.CheckActive(invocation)?;
        Ok(self
            .environment
            .GetHistoryItem()
            .map_or(ScrollRestorationType::Auto, |item| {
                item.ScrollRestorationType()
            }))
    }
    pub fn SetScrollRestoration(
        &self,
        invocation: &dyn ScriptInvocation,
        value: ScrollRestorationType,
    ) -> Result<(), Value> {
        self.CheckActive(invocation)?;
        let item = self.environment.GetHistoryItem().ok_or_else(|| {
            invocation.DOMException(
                "SecurityError",
                "May not use a History object associated with a Document that is not fully active",
            )
        })?;
        if item.ScrollRestorationType() != value {
            item.SetScrollRestorationType(value);
            self.environment.NotifyCurrentHistoryItemChanged();
        }
        Ok(())
    }
    pub fn Go(&self, invocation: &dyn ScriptInvocation, delta: i32) -> Result<(), Value> {
        self.CheckActive(invocation)?;
        self.environment.Go(invocation, delta);
        Ok(())
    }
    pub fn StateObjectAdded(
        &self,
        invocation: &dyn ScriptInvocation,
        value: &Value,
        url: Option<&str>,
        replace: bool,
    ) -> Result<(), Value> {
        // Serialization precedes active-document and URL checks in Chromium.
        let state = invocation.SerializeForStorage(value)?;
        self.CheckActive(invocation)?;
        let url = match url.filter(|url| !url.is_empty()) {
            Some(url) => self.environment.CompleteURL(url),
            None => Some(self.environment.URL()),
        }
        .filter(|url| self.environment.CanChangeToURLForHistoryApi(url))
        .ok_or_else(|| {
            invocation.DOMException(
                "SecurityError",
                "A history state object cannot be created with this URL",
            )
        })?;
        let load = if replace {
            FrameLoadType::ReplaceCurrentItem
        } else {
            FrameLoadType::Standard
        };
        let mut params = NavigateEventDispatchParams::new(url, NavigateEventType::HistoryApi, load);
        params.state_object = Some(state);
        let params = Rc::new(params);
        if self
            .environment
            .DispatchNavigateEvent(invocation, params.clone())
            == NavigateDispatchResult::Continue
        {
            self.environment
                .RunURLAndHistoryUpdateStepsForHistoryApi(invocation, &params, load);
        }
        Ok(())
    }
}
fn SameState(
    a: &Option<Rc<dyn SerializedScriptValue>>,
    b: &Option<Rc<dyn SerializedScriptValue>>,
) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        _ => false,
    }
}
impl ScriptNativeObject for History {
    fn AsAny(&self) -> &dyn std::any::Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "History"
    }
    // History::Trace (history.h) traces the per-world state cache; visited
    // in its stable first-read order so each world keeps its trace slot.
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        let values: Vec<Value> = self
            .states
            .borrow()
            .iter()
            .map(|(_, state)| state.value.clone())
            .collect();
        for value in values {
            visit(value);
        }
    }
}
