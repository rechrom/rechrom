//! HTMLMediaElement.textTracks (Chromium core/html/media/
//! html_media_element.cc textTracks: the element's [SameObject]
//! TextTrackList, created on the first read) and the members of that list
//! (core/html/track/text_track_list.cc length / getTrackById). Rechrom has
//! no media pipeline and no TextTrack, so every list is empty: length is 0,
//! getTrackById answers null and an index reads undefined. The list is a
//! generic EventTarget of the Window's store, so addEventListener and the
//! generated onchange / onaddtrack / onremovetrack accessors work on it;
//! no event is ever fired.
use super::*;

/// The root reason of a TextTrackList wrapper: Blink's HTMLMediaElement
/// traces its text_tracks_, so the list lives as long as the Document.
const TEXT_TRACK_LIST_ROOT_REASON: u64 = 9;

impl DOMJavaScriptBindings {
    /// HTMLMediaElement::textTracks of media element `element`: its one
    /// TextTrackList wrapper.
    pub(super) fn TextTracksOf(&self, element: HostObjectId) -> HostResult {
        let Some(lists) = &self.text_track_lists else {
            return Self::type_error("Illegal invocation");
        };
        let existing = lists.borrow().get(&element).copied();
        let id = match existing {
            Some(id) => id,
            None => {
                let Some(id) = self.native_store.CreateGenericEventTarget() else {
                    return Self::type_error("the Window execution context is destroyed");
                };
                webapi_fetch::wrapper_store::NativeWrapperStore::PublishChange(
                    &*self.native_store,
                    javascript::javascript_runtime::HostObjectTraceChange::Root {
                        id,
                        reason: TEXT_TRACK_LIST_ROOT_REASON,
                        rooted: true,
                    },
                );
                lists.borrow_mut().insert(element, id);
                id
            }
        };
        Self::value(HostValue::Object(HostObjectRef { id }))
    }

    /// Whether wrapper `receiver` is a media element's TextTrackList.
    pub(super) fn IsTextTrackList(&self, receiver: HostObjectId) -> bool {
        crate::modules::HTMLMedia::AVAILABLE && self.text_track_lists.as_ref()
            .is_some_and(|lists| lists.borrow().values().any(|&id| id == receiver))
    }
}
