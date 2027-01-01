//! WebAPI topic: Blink core/clipboard DataTransfer and its item list
//! (crate `interaction_event_dispatch`).

/// modules/clipboard ClipboardHtmlWriter / ClipboardSvgWriter's markup
/// (DOMParser, then CreateMarkup with ResolveUrls::kAll; crate
/// `interaction_editing`).
pub use interaction_editing::CreateClipboardWriterMarkup;
/// serialization.cc CreateStrictlyProcessedMarkupWithContext (the async
/// Clipboard HTML and SVG readers' sanitization; crate `interaction_editing`).
pub use interaction_editing::CreateStrictlyProcessedMarkupWithContext;
pub use interaction_event_dispatch::core::clipboard::data_transfer::{
    DataTransfer, DragImageResource,
};
pub use interaction_event_dispatch::core::clipboard::data_transfer_item::DataTransferItem;
pub use interaction_event_dispatch::core::clipboard::data_transfer_item_list::{
    DataTransferItemList, DataTransferItemListError,
};
