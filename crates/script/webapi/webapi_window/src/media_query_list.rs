//! MediaQueryList behind its generated `MediaQueryListImpl`
//! (idl/media_query_list.idl) and the Window's MediaQueryMatcher.
//! Chromium core/css/media_query_list.cc:35-140 and
//! media_query_matcher.cc (MatchMedia, AddMediaQueryList,
//! MediaFeaturesChanged).
//!
//! A MediaQueryList is a native EventTarget in the Window's wrapper store:
//! its listener records live in the facade's host graph, so the facade
//! creates its EventTarget ([`MediaQueryListStore::CreateEventTarget`]),
//! as it does for `new EventTarget()`. The matcher keeps the Window's
//! lists weakly (Blink's media_lists_ is a weak set). When a media value
//! changes (Page's viewport / preference mutations),
//! [`MediaQueryMatcher::MediaFeaturesChanged`] re-evaluates every list and
//! returns the ones whose `change` event to queue: Blink enqueues a
//! MediaQueryListEvent per list with `change` listeners as a unique
//! animation-frame event (Document::EnqueueUniqueAnimationFrameEvent),
//! dispatched before the next frame's requestAnimationFrame callbacks.
//!
//! Routed: the facade's Window store implements [`MediaQueryListStore`],
//! answers matchMedia (a host member of the generated Window) and queues
//! the change events of [`MediaQueryMatcher::MediaFeaturesChanged`] after
//! Page's viewport / preference mutations, dispatching them before the next
//! animation frame's callbacks.

use crate::idl::MediaQueryListImpl;
use crate::viewport::{MediaQuerySet, WindowViewport};
use interaction::script::ScriptNativeObject;
use interaction::events::EventTarget;
use javascript::javascript_runtime::HostObjectRef;
use std::{
    any::Any,
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

/// The facade's wrapper store as MediaQueryList sees it.
pub trait MediaQueryListStore {
    /// A fresh host object id.
    fn Allocate(&self) -> u64;
    /// Bind `object` to the wrapper `id`.
    fn StoreAt(&self, id: u64, object: Rc<dyn ScriptNativeObject>);
    /// The native object bound to the wrapper `id`.
    fn ScriptObject(&self, id: u64) -> Option<Rc<dyn ScriptNativeObject>>;
    /// A new EventTarget for the native object bound at the allocated
    /// wrapper `id`, whose listener records live in the facade's host
    /// graph (EventTarget::Create).
    fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget>;
}

/// MediaQueryList (media_query_list.h).
pub struct MediaQueryList {
    media: MediaQuerySet,
    matches: Cell<bool>,
    target: Rc<EventTarget>,
}

impl MediaQueryList {
    /// MediaQueryList::media (media_query_list.cc:49-51): the serialized
    /// media query list.
    pub fn Media(&self) -> String {
        self.media.MediaText().to_string()
    }
    /// The last evaluated result.
    pub fn Matches(&self) -> bool {
        self.matches.get()
    }
    /// MediaQueryList::UpdateMatches (media_query_list.cc:94-101): whether
    /// the result changed.
    pub fn UpdateMatches(&self, viewport: &WindowViewport) -> bool {
        let matches = viewport.Evaluate(&self.media);
        if self.matches.get() != matches {
            self.matches.set(matches);
            return true;
        }
        false
    }
    /// The list's EventTarget (the `change` event's target).
    pub fn Target(&self) -> &Rc<EventTarget> {
        &self.target
    }
}

impl ScriptNativeObject for MediaQueryList {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "MediaQueryList"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        Some(self.target.clone())
    }
    /// MediaQueryList is ActiveScriptWrappable (media_query_list.h).
    fn IsActiveScriptWrappable(&self) -> bool {
        true
    }
    /// MediaQueryList::HasPendingActivity (media_query_list.cc:117-121): a
    /// list in a live context with `change` listeners stays alive, so a
    /// `matchMedia(q).addEventListener('change', f)` with no script
    /// reference still reaches `f` when the result flips. Blink's
    /// GetExecutionContext() term is the host graph's context gate, which
    /// asks the Window store without borrowing the Document.
    fn HasPendingActivity(&self) -> bool {
        self.target.HasEventListenersForType("change")
    }
}

/// MediaQueryMatcher (media_query_matcher.h): the Window's lists.
#[derive(Default)]
pub struct MediaQueryMatcher {
    media_lists: RefCell<Vec<Weak<MediaQueryList>>>,
}

impl MediaQueryMatcher {
    /// MediaQueryMatcher::MatchMedia (media_query_matcher.cc): a new list
    /// for `query` bound to a new wrapper, evaluated once
    /// (MediaQueryList::MediaQueryList, media_query_list.cc:35-45).
    pub fn MatchMedia(
        &self,
        store: &dyn MediaQueryListStore,
        viewport: &WindowViewport,
        query: &str,
    ) -> HostObjectRef {
        use style::parser::media_query_parser::ParseMediaQuerySet;
        let id = store.Allocate();
        let list = Rc::new(MediaQueryList {
            media: ParseMediaQuerySet(query),
            matches: Cell::new(false),
            target: store.CreateEventTarget(id),
        });
        list.UpdateMatches(viewport);
        self.media_lists.borrow_mut().push(Rc::downgrade(&list));
        store.StoreAt(id, list);
        HostObjectRef { id }
    }
    /// MediaQueryMatcher::MediaFeaturesChanged (media_query_matcher.cc):
    /// every list re-evaluates (MediaQueryList::MediaFeaturesChanged,
    /// media_query_list.cc:82-92); the lists whose result changed and that
    /// have `change` listeners are returned, in insertion order, for the
    /// facade to queue their MediaQueryListEvent (type `change`, the list's
    /// media and matches) at the next animation frame.
    pub fn MediaFeaturesChanged(&self, viewport: &WindowViewport) -> Vec<Rc<MediaQueryList>> {
        let mut lists = self.media_lists.borrow_mut();
        lists.retain(|list| list.strong_count() > 0);
        lists
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|list| {
                list.UpdateMatches(viewport) && list.target.HasEventListenersForType("change")
            })
            .collect()
    }
}

/// The receiver of one generated MediaQueryList member: wrapper
/// `receiver` of the Window's store.
pub struct MediaQueryListBinding<'a> {
    pub store: &'a dyn MediaQueryListStore,
    pub viewport: &'a WindowViewport,
    pub receiver: u64,
}

impl MediaQueryListBinding<'_> {
    fn List(&self) -> IDLResult<Rc<MediaQueryList>> {
        let object: Rc<dyn Any> = self
            .store
            .ScriptObject(self.receiver)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        object
            .downcast::<MediaQueryList>()
            .map_err(|_| IDLException::TypeError("Illegal invocation".into()))
    }
}

/// Dispatch `member` of MediaQueryList on wrapper `receiver`. addListener
/// / removeListener are host members (`None`): the facade adds or removes
/// the `change` listener on the list's EventTarget
/// (addDeprecatedListener / removeDeprecatedListener,
/// media_query_list.cc:53-59).
pub fn DispatchMediaQueryList(
    store: &dyn MediaQueryListStore,
    viewport: &WindowViewport,
    receiver: u64,
    operation: webapi_bindings::idl::IDLOperation,
    member: &str,
    arguments: &[javascript::javascript_runtime::HostValue],
) -> Option<javascript::javascript_runtime::HostResult> {
    crate::idl::DispatchMediaQueryList(
        &mut MediaQueryListBinding {
            store,
            viewport,
            receiver,
        },
        operation,
        member,
        arguments,
    )
}

impl MediaQueryListImpl for MediaQueryListBinding<'_> {
    fn media(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.List()?.Media()))
    }
    /// MediaQueryList::matches (media_query_list.cc:103-115): evaluated
    /// again on each read.
    fn matches(&self) -> IDLResult<bool> {
        let list = self.List()?;
        list.UpdateMatches(self.viewport);
        Ok(list.Matches())
    }
}
