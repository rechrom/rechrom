//! Document wrappers for HTMLMediaElement::textTracks and HTMLTrackElement::track.
//! Membership is read from the HTML area on every access. Moving a track
//! element changes the list it belongs to without replacing its TextTrack.
use super::*;
use javascript::javascript_runtime::HostObjectTraceChange;
use webapi_bindings::host_result::{number, object};
use webapi_html::text_track::{ElementTracks, LoadableTextTrack};

const TEXT_TRACK_ROOT_REASON: u64 = 9;

#[derive(Default)]
pub(super) struct TrackWrappers {
    lists: HashMap<HostObjectId, HostObjectId>,
    tracks: HashMap<HostObjectId, LoadableTextTrack>,
    cues: HashMap<HostObjectId, CueList>,
}

// TextTrack::cues / activeCues (core/html/track/text_track.cc:148-156).
// A list retains its identity when the track is disabled and re-enabled.
struct CueList {
    track: HostObjectId,
    active: bool,
    entries: Vec<(Vec<u16>, HostObjectId)>,
}

fn id_units(arguments: &[HostValue]) -> Vec<u16> {
    match arguments.first() {
        Some(HostValue::String(s)) => s.encode_utf16().collect(),
        Some(HostValue::String16(s)) => s.to_vec(),
        _ => Vec::new(),
    }
}

impl DOMJavaScriptBindings {
    fn RootTrackObject(&self, id: HostObjectId) {
        webapi_fetch::wrapper_store::NativeWrapperStore::PublishChange(
            &*self.native_store,
            HostObjectTraceChange::Root {
                id,
                reason: TEXT_TRACK_ROOT_REASON,
                rooted: true,
            },
        );
    }

    pub(super) fn TrackInterface(&self, id: HostObjectId) -> Option<&'static str> {
        if !crate::modules::HTMLMedia::AVAILABLE {
            return None;
        }
        let wrappers = self.text_tracks.as_ref()?.borrow();
        if wrappers.lists.contains_key(&id) {
            Some("TextTrackList")
        } else if wrappers.tracks.contains_key(&id) {
            Some("TextTrack")
        } else if wrappers.cues.contains_key(&id) {
            Some("TextTrackCueList")
        } else {
            None
        }
    }

    // html_media_element.cc:3740-3747 and html_track_element.cc:129-139.
    fn TrackObject(&self, element: HostObjectId, list: bool) -> HostResult {
        let Some(store) = &self.text_tracks else {
            return Self::type_error("Illegal invocation");
        };
        let mut wrappers = store.borrow_mut();
        let id = if list {
            wrappers
                .lists
                .iter()
                .find_map(|(&id, &owner)| (owner == element).then_some(id))
        } else {
            wrappers
                .tracks
                .iter()
                .find_map(|(&id, track)| (track.element == element).then_some(id))
        };
        if let Some(id) = id {
            return object(id);
        }
        let Some(id) = self.native_store.CreateGenericEventTarget() else {
            return Self::type_error("the Window execution context is destroyed");
        };
        self.RootTrackObject(id);
        if list {
            wrappers.lists.insert(id, element);
        } else {
            wrappers.tracks.insert(id, LoadableTextTrack::new(element));
        }
        object(id)
    }

    pub(super) fn TrackAttribute(
        &self,
        receiver: HostObjectId,
        interface: &str,
        member: &str,
    ) -> Option<HostResult> {
        let store = self.text_tracks.as_ref()?;
        match (interface, member) {
            ("HTMLMediaElement", "textTracks") => Some(self.TrackObject(receiver, true)),
            ("HTMLTrackElement", "track") => Some(self.TrackObject(receiver, false)),
            ("TextTrackList", "length") => {
                let media = *store.borrow().lists.get(&receiver)?;
                let owner = self.document.borrow();
                let doc = owner.GetDocument();
                let length = ElementTracks(doc, doc.FindNodeById(media)?).count();
                Some(number(length as f64))
            }
            ("TextTrackCueList", "length") => Some(number(
                store.borrow().cues.get(&receiver)?.entries.len() as f64,
            )),
            ("TextTrack", "cues" | "activeCues") => {
                let mut wrappers = store.borrow_mut();
                if !wrappers.tracks.get(&receiver)?.Enabled() {
                    return Some(Self::value(HostValue::Null(JavaScriptNull)));
                }
                let active = member == "activeCues";
                if let Some((&id, _)) = wrappers
                    .cues
                    .iter()
                    .find(|(_, list)| list.track == receiver && list.active == active)
                {
                    return Some(object(id));
                }
                let id = self.allocate_collection_id();
                webapi_fetch::wrapper_store::NativeWrapperStore::PublishChange(
                    &*self.native_store,
                    HostObjectTraceChange::Object { id },
                );
                self.RootTrackObject(id);
                wrappers.cues.insert(
                    id,
                    CueList {
                        track: receiver,
                        active,
                        entries: Vec::new(),
                    },
                );
                Some(object(id))
            }
            ("TextTrack", _) => store.borrow_mut().tracks.get_mut(&receiver)?.Dispatch(
                self.document.borrow().GetDocument(),
                IDLOperation::Get,
                member,
                &[],
            ),
            _ => None,
        }
    }

    pub(super) fn SetTrackMode(
        &self,
        receiver: HostObjectId,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        let mut wrappers = self.text_tracks.as_ref()?.borrow_mut();
        let track = wrappers.tracks.get_mut(&receiver)?;
        // Web IDL enumeration attributes ignore unrecognized strings.
        if !matches!(arguments.first(), Some(HostValue::String(s)) if webapi_html::idl::TextTrackMode::VALUES.contains(&s.as_str()))
        {
            return Some(Self::value(HostValue::default()));
        }
        track.Dispatch(
            self.document.borrow().GetDocument(),
            IDLOperation::Set,
            "mode",
            arguments,
        )
    }

    // TextTrackList::AnonymousIndexedGetter and getTrackById
    // (text_track_list.cc:83-117). An index miss falls through to the
    // prototype. An id miss is a Web IDL nullable return.
    pub(super) fn TrackIndex(&self, receiver: HostObjectId, index: usize) -> Option<HostResult> {
        let wrappers = self.text_tracks.as_ref()?.borrow();
        if let Some(list) = wrappers.cues.get(&receiver) {
            return Some(
                list.entries
                    .get(index)
                    .map_or_else(Self::unhandled, |entry| object(entry.1)),
            );
        }
        let media = *wrappers.lists.get(&receiver)?;
        drop(wrappers);
        let owner = self.document.borrow();
        let doc = owner.GetDocument();
        let element = ElementTracks(doc, doc.FindNodeById(media)?).nth(index);
        Some(element.map_or_else(Self::unhandled, |i| {
            self.TrackObject(doc.Node(i).Id(), false)
        }))
    }

    pub(super) fn TrackById(
        &self,
        receiver: HostObjectId,
        member: &str,
        args: &[HostValue],
    ) -> Option<HostResult> {
        let wrappers = self.text_tracks.as_ref()?.borrow();
        let id = id_units(args);
        let miss = || Self::value(HostValue::Null(JavaScriptNull));
        if member == "getCueById" {
            let list = wrappers.cues.get(&receiver)?;
            return Some(
                list.entries
                    .iter()
                    .find(|(key, _)| *key == id)
                    .map_or_else(miss, |entry| object(entry.1)),
            );
        }
        let media = *wrappers.lists.get(&receiver)?;
        drop(wrappers);
        let owner = self.document.borrow();
        let doc = owner.GetDocument();
        let element = ElementTracks(doc, doc.FindNodeById(media)?).find(|&i| {
            doc.Node(i)
                .AttributeValueUTF16Slice("id")
                .unwrap_or_default()
                == id
        });
        Some(element.map_or_else(miss, |i| self.TrackObject(doc.Node(i).Id(), false)))
    }
}
