//! One navigation loop and client per LocalFrame.
#![allow(non_snake_case)]

mod attachment;
mod loader;
mod navigation;

pub use attachment::{
    default_document_loader_engine, default_loader_engine, FrameAttachmentEngine,
};
pub use frame_contracts::{
    ChildFrameDocumentRequest, FrameLoaderQuery, IFrameAttachmentEngine, IFrameLoaderEngine,
    LocalFrameClient, ProvisionalFrameOwner, ProvisionalNavigation,
};
pub use load_loop::loader_engine_with_document;
pub use loader::{AboutDocumentSource, DecodeJavaScriptURL, FrameLoader};
pub use loader_contracts::{FrameLoaderQueries, ILoaderEngine};
pub use navigation::{
    ChildFrameNavigation, HistoryItemRequest, RestoreChildFrameNavigation, RestoreHistoryRequest,
};
