//! History (history.idl) behind the generated `HistoryImpl`
//! (Chromium core/frame/history.cc at 6c1d401f, lines 67-363).
//!
//! Every algorithm and retained state stays with its Chromium owner:
//! interaction's `History` (history.cc:67-363: the fully-active check, the
//! per-world state cache, SerializedScriptValue storage of pushState /
//! replaceState, CanChangeToUrlForHistoryApi, the navigate event and the URL
//! and history update steps), the current HistoryItem (its state object and
//! scroll restoration) and the Page's `doors::HistoryEnvironment`
//! (LocalFrame / DocumentLoader: back/forward length, traversal, the
//! document URL update). This module converts IDL values only.
//!
//! The binding runs in the facade's current script invocation (Blink's
//! [CallWith=ScriptState]): state reads deserialize in the current world and
//! pushState serializes the author value. Script values cross through
//! [`HistoryScriptValues`], which the facade implements over its native
//! script values (the same `Value` representation its invocation uses).

use crate::idl::{HistoryImpl, ScrollRestoration};
use interaction::default::core::frame::history::History;
use interaction::dispatch::bindings::script_invocation::{ScriptInvocation, Value};
use javascript::javascript_runtime::HostValue;
use navigation_history::ScrollRestorationType;
use std::{cell::RefCell, rc::Rc};
use webapi_bindings::idl::{DOMString, IDLException, IDLResult, ScriptException};

/// The conversion between the host values the generated dispatch carries
/// and the script values the invocation and History retain (the facade's
/// `webapi_fetch::script_value::{value, host}`).
pub trait HistoryScriptValues {
    /// Wrap an argument value (pushState's `data`).
    fn Value(&self, value: HostValue) -> Value;
    /// The live host value behind a script value (`state`, a thrown
    /// exception).
    fn Host(&self, value: &Value) -> HostValue;
}

/// The Window's History owner slot (LocalDOMWindow::history()). The Page
/// creates the interaction History over its HistoryEnvironment and installs
/// it once per Window; the facade roots its wrapper and releases the root
/// on ExecutionContext teardown. Moved here from
/// `webapi_fetch::navigation::NavigationState::{InstallHistory,
/// ContextDestroyed}` once routed.
#[derive(Default)]
pub struct HistoryOwner {
    history: RefCell<Option<Rc<History>>>,
}

impl HistoryOwner {
    /// Install the Window's History (navigation_api.rs builds it over the
    /// frame's HistoryEnvironment). One per Window.
    pub fn Install(&self, history: Rc<History>) {
        assert!(
            self.history.borrow_mut().replace(history).is_none(),
            "one History owner per Window"
        );
    }
    /// The Window's History, for `window.history` and PopStateEvent.state
    /// (pop_state_event.cc: the History's current state when it is the
    /// event's).
    pub fn Current(&self) -> Option<Rc<History>> {
        self.history.borrow().clone()
    }
    /// ExecutionContext teardown: the History released by the Window. The
    /// facade unroots its wrapper.
    pub fn ContextDestroyed(&self) -> Option<Rc<History>> {
        self.history.borrow_mut().take()
    }
}

/// The receiver of one generated History member: the Window's History, the
/// current script invocation and the facade's script value conversion.
pub struct HistoryBinding<'a> {
    pub history: &'a History,
    pub invocation: &'a dyn ScriptInvocation,
    pub values: &'a dyn HistoryScriptValues,
}

impl HistoryBinding<'_> {
    /// A thrown script value (SecurityError DOMException, the serializer's
    /// DataCloneError) becomes the generated dispatch's exception as is.
    fn Thrown(&self, error: Value) -> IDLException {
        IDLException::Script(ScriptException {
            thrown: Some(self.values.Host(&error)),
            exception: None,
        })
    }
    /// History::pushState / replaceState (history.cc:242-293):
    /// StateObjectAdded with kStandard or kReplaceCurrentItem. An empty or
    /// null URL keeps the document URL (History::UrlForState, history.cc:295-300).
    fn StateObjectAdded(
        &mut self,
        data: HostValue,
        title: DOMString,
        url: Option<DOMString>,
        replace: bool,
    ) -> IDLResult<()> {
        // The title is ignored (history.cc:303 `const String& /* title */`); its
        // ToString already ran in the generated wrapper.
        let _ = title;
        let data = self.values.Value(data);
        let url = url.map(|url| url.ToText());
        self.history
            .StateObjectAdded(self.invocation, &data, url.as_deref(), replace)
            .map_err(|error| self.Thrown(error))
    }
}

impl HistoryImpl for HistoryBinding<'_> {
    /// History::length (history.cc:67-76).
    fn length(&self) -> IDLResult<u32> {
        self.history
            .Length(self.invocation)
            .map(|length| length as u32)
            .map_err(|error| self.Thrown(error))
    }
    /// History::scrollRestoration (history.cc:110-123).
    fn scrollRestoration(&self) -> IDLResult<ScrollRestoration> {
        match self.history.ScrollRestoration(self.invocation) {
            Ok(ScrollRestorationType::Manual) => Ok(ScrollRestoration::Manual),
            Ok(ScrollRestorationType::Auto) => Ok(ScrollRestoration::Auto),
            Err(error) => Err(self.Thrown(error)),
        }
    }
    /// History::setScrollRestoration (history.cc:89-108).
    fn setScrollRestoration(&mut self, value: ScrollRestoration) -> IDLResult<()> {
        let value = match value {
            ScrollRestoration::Manual => ScrollRestorationType::Manual,
            ScrollRestoration::Auto => ScrollRestorationType::Auto,
        };
        self.history
            .SetScrollRestoration(self.invocation, value)
            .map_err(|error| self.Thrown(error))
    }
    /// History::state / StateHelper (history.cc:78-81, 140-179): the cached
    /// deserialization of the current item's state in this world.
    fn state(&self) -> IDLResult<HostValue> {
        self.history
            .StateHelper(self.invocation)
            .map(|state| self.values.Host(&state))
            .map_err(|error| self.Thrown(error))
    }
    /// History::go (history.cc:190-240).
    fn go(&mut self, delta: i32) -> IDLResult<()> {
        self.history
            .Go(self.invocation, delta)
            .map_err(|error| self.Thrown(error))
    }
    /// History::back (history.cc:181-183): go(-1).
    fn back(&mut self) -> IDLResult<()> {
        self.go(-1)
    }
    /// History::forward (history.cc:185-188): go(1).
    fn forward(&mut self) -> IDLResult<()> {
        self.go(1)
    }
    fn pushState(
        &mut self,
        data: HostValue,
        title: DOMString,
        url: Option<DOMString>,
    ) -> IDLResult<()> {
        self.StateObjectAdded(data, title, url, false)
    }
    fn replaceState(
        &mut self,
        data: HostValue,
        title: DOMString,
        url: Option<DOMString>,
    ) -> IDLResult<()> {
        self.StateObjectAdded(data, title, url, true)
    }
}
