//! Native DateTimeEditElement custom-style dispatch, element.cc:5104-5117 and
//! date_time_edit_element.cc:545-576. Only the live UA node/class aliases are
//! retained here; sizing and font algorithms remain with their source owners.
use super::PersistentDocument;
use layout_style::style::computed_style::ComputedStyle;
use std::collections::HashMap;
#[derive(Clone, Copy, Debug)]
pub enum DateTimeCustomStyleError {
    FontPending,
    FontUnavailable,
    OwnerRetired,
    InvalidNativeTree,
}
pub trait DateTimeCustomStyleTextMetrics {
    fn TextWidth(
        &self,
        text: &[u16],
        original: &ComputedStyle,
    ) -> Result<f32, DateTimeCustomStyleError>;
}
/// Text candidates keyed by stable field identity. Literal children have
/// no entry. Style reads their current text only when measuring the field.
pub struct DateTimeStyleData {
    pub wrapper_node: u64,
    pub candidates: HashMap<u64, Vec<Vec<u16>>>,
}

impl PersistentDocument {
    pub fn HasDateTimeEditCustomStyle(&self, node: usize) -> bool {
        self.DateTimeStyleData(node).is_some()
    }

    pub(crate) fn DateTimeStyleData(&self, node: usize) -> Option<&DateTimeStyleData> {
        self.date_time_custom_styles.get(&self.Node(node).Id())
    }
}
