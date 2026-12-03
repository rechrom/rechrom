//! WebAPI topic: Blink core/clipboard DataTransfer and its item list
//! (crate `interaction_event_dispatch`).

pub use interaction_event_dispatch::core::clipboard::data_transfer::{
    DataTransfer, DragImageResource,
};
pub use interaction_event_dispatch::core::clipboard::data_transfer_item::DataTransferItem;
pub use interaction_event_dispatch::core::clipboard::data_transfer_item_list::{
    DataTransferItemList, DataTransferItemListError,
};
