//! One navigation loop and client per LocalFrame.
#![allow(non_snake_case)]

mod frame_attachment_engine;
mod frame_loader;
mod navigation;

pub use frame_attachment_engine::{
    default_document_loader_engine, default_loader_engine, FrameAttachmentEngine,
};
pub use frame_loader::{AboutDocumentSource, DecodeJavaScriptURL, FrameLoader};
pub use loader_engine::loader_engine_with_document;
pub use loader_engine_base::{FrameLoaderQueries, ILoaderEngine};
pub use loader_frame_base::{
    ChildFrameDocumentRequest, FrameLoaderQuery, IFrameAttachmentEngine, IFrameLoaderEngine,
    LocalFrameClient, ProvisionalFrameOwner, ProvisionalNavigation,
};
pub use navigation::{
    ChildFrameNavigation, HistoryItemRequest, RestoreChildFrameNavigation, RestoreHistoryRequest,
};
