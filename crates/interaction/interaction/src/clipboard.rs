//! WebAPI topic: Blink core/clipboard DataTransfer and its item list
//! (crate `interaction_event_dispatch`).

pub use interaction_event_dispatch::core::clipboard::data_transfer::{
    DataTransfer, DragImageResource,
};
pub use interaction_event_dispatch::core::clipboard::data_transfer_item::DataTransferItem;
pub use interaction_event_dispatch::core::clipboard::data_transfer_item_list::{
    DataTransferItemList, DataTransferItemListError,
};
/// modules/clipboard ClipboardHtmlWriter / ClipboardSvgWriter's markup
/// (DOMParser, then CreateMarkup with ResolveUrls::kAll; crate
/// `interaction_editing`).
pub use interaction_editing::core::editing::serializers::clipboard_writer_markup::CreateClipboardWriterMarkup;
/// serialization.cc CreateStrictlyProcessedMarkupWithContext (the async
/// Clipboard HTML and SVG readers' sanitization; crate `interaction_editing`).
pub use interaction_editing::core::editing::serializers::markup_sanitization::CreateStrictlyProcessedMarkupWithContext;
