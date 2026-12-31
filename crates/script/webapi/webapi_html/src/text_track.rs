//! Element-backed tracks in a media element's TextTrackList. The track
//! element owns the metadata and can move between media elements.
use crate::bindings::HTMLElementBinding;
use crate::idl::{self, TextTrackImpl, TextTrackKind, TextTrackMode};
use dom::Document;
use javascript::javascript_runtime::{HostObjectId, HostResult, HostValue};
use webapi_bindings::idl::{DOMString, IDLOperation, IDLResult};

// html_media_element.cc:3749-3760, text_track_list.cc:41-44,83-117.
// Read the current direct children in tree order. The same track wrapper
// follows its element on removal, insertion and reordering.
pub fn ElementTracks(document: &Document, media: usize) -> impl Iterator<Item = usize> + '_ {
    document
        .Node(media)
        .Children()
        .iter()
        .copied()
        .filter(|&node| document.IsHTMLTrackElement(node))
}

pub struct LoadableTextTrack {
    pub element: HostObjectId,
    mode: TextTrackMode,
}

impl LoadableTextTrack {
    pub fn new(element: HostObjectId) -> Self {
        Self {
            element,
            mode: TextTrackMode::Disabled,
        }
    }

    // text_track.cc:148-156, activeCues(): disabled tracks expose neither
    // cue list. The wrapper owner keeps the lists across mode changes.
    pub fn Enabled(&self) -> bool {
        self.mode != TextTrackMode::Disabled
    }

    pub fn Dispatch(
        &mut self,
        document: &Document,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        let index = document.FindNodeById(self.element)?;
        let element = HTMLElementBinding::new(document, index, self.element);
        let mut binding = TextTrackBinding {
            element,
            track: self,
        };
        idl::DispatchTextTrack(&mut binding, operation, member, arguments)
    }
}

struct TextTrackBinding<'a> {
    element: HTMLElementBinding<'a>,
    track: &'a mut LoadableTextTrack,
}

// HTMLTrackElement::ParseAttribute (html_track_element.cc:91-127). Read
// the reflected attributes directly so a mutation is immediately visible.
impl TextTrackImpl for TextTrackBinding<'_> {
    fn kind(&self) -> IDLResult<TextTrackKind> {
        let value = self.element.ReflectEnumerated(
            "kind",
            TextTrackKind::VALUES,
            Some("subtitles"),
            "metadata",
            None,
        );
        Ok(match value.unwrap_or_default().ToText().as_str() {
            "subtitles" => TextTrackKind::Subtitles,
            "captions" => TextTrackKind::Captions,
            "descriptions" => TextTrackKind::Descriptions,
            "chapters" => TextTrackKind::Chapters,
            _ => TextTrackKind::Metadata,
        })
    }
    fn label(&self) -> IDLResult<DOMString> {
        self.element.ReflectString("label")
    }
    fn language(&self) -> IDLResult<DOMString> {
        self.element.ReflectString("srclang")
    }
    fn id(&self) -> IDLResult<DOMString> {
        self.element.ReflectString("id")
    }
    fn mode(&self) -> IDLResult<TextTrackMode> {
        Ok(self.track.mode)
    }
    fn setMode(&mut self, value: TextTrackMode) -> IDLResult<()> {
        self.track.mode = value;
        Ok(())
    }
}
