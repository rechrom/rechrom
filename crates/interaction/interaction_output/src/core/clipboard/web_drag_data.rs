// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/public/platform/web_drag_data.h (the serialized
// DataObject packet), core/clipboard/data_object_item.cc:96-112,146-169 (the
// shared-buffer file item), core/page/drag_image.h (the drag image bitmap).
//
// The values ChromeClient::StartDragging carries to the embedder. They live in
// the output leaf so every Interaction package (and the upward ChromeClient
// next to FrameView) can name them; `interaction_event_dispatch`'s
// data_transfer / data_object_item re-export them under their old paths.

use std::sync::Arc;

use fileapi::file::File;

/// Native source image bytes and response metadata supplied by the resource
/// owner. A platform file serialization never refetches the source URL.
pub struct DragDataFile {
    pub bytes: Arc<[u8]>,
    pub is_image_accessible: bool,
    pub source_url: String,
    // KURL::LastPathComponent + DecodeUrlEscapeSequences(kUtf8OrIsomorphic),
    // supplied by the URL/resource owner before encoded bytes cross this edge.
    pub filename: String,
    pub filename_extension: String,
    pub content_disposition: String,
}
impl DragDataFile {
    /// DataObjectItem::CreateFromFileSharedBuffer uses KURL's decoded final
    /// path component; filesystem names and native promises stay host-owned.
    pub fn FromImageResource(
        bytes: Arc<[u8]>,
        is_image_accessible: bool,
        source_url: String,
        filename_extension: String,
        content_disposition: String,
    ) -> Arc<Self> {
        let filename = url::Url::parse(&source_url)
            .ok()
            .and_then(|url| {
                url.path_segments()
                    .and_then(|mut segments| segments.next_back())
                    .map(str::to_owned)
            })
            .map(|component| {
                weborigin::url_escape::DecodeUrlEscapeSequencesUtf8OrIsomorphic(&component)
            })
            .unwrap_or_default();
        Arc::new(Self {
            bytes,
            is_image_accessible,
            source_url,
            filename,
            filename_extension,
            content_disposition,
        })
    }
}

/// Source DataObject::ToWebDragData serialization. The platform receives an
/// immutable value packet and shared byte resources; the live DataObject owner
/// remains on the document sequence with DragEvent/DataTransfer.
#[derive(Clone)]
pub struct WebDragFileSystemFile {
    /// The same canonical File/Blob backing supplied by the source or native
    /// target host. A URL and metadata alone cannot grant file contents.
    pub file: Arc<File>,
    pub url: String,
    pub size: u64,
    pub file_system_id: String,
}
#[derive(Clone)]
pub struct WebDragData {
    pub strings: Vec<(String, String)>,
    pub utf16_strings: Vec<(String, Arc<[u16]>)>,
    pub source_effect_allowed: Option<String>,
    pub html_base_url: Option<String>,
    pub url_title: Option<String>,
    pub files: Vec<Arc<DragDataFile>>,
    /// Source FilenameItem only; Blob/FileSystem branches are admitted below.
    pub file_items: Vec<Arc<File>>,
    pub file_system_files: Vec<WebDragFileSystemFile>,
}
/// Immutable image resource identity; a resource implementation retains its
/// original pixels. Raster or host services must provide the image payload.
pub struct DragImageBitmap {
    pub width: u32,
    pub height: u32,
    pub row_bytes: usize,
    pub rgba8: Arc<image_resource::PixelBuffer>,
}
