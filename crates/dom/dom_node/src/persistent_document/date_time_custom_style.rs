//! Native DateTimeEditElement custom-style dispatch, element.cc:5104-5117 and
//! date_time_edit_element.cc:545-576. Only the live UA node/class aliases are
//! retained here; sizing and font algorithms remain with their source owners.
use super::PersistentDocument;
pub use style_contracts::values::{DateTimeCustomStyleError, DateTimeCustomStyleTextMetrics, DateTimeStyleData};
impl PersistentDocument {
    pub fn HasDateTimeEditCustomStyle(&self, node: usize) -> bool {
        self.DateTimeStyleData(node).is_some()
    }

    pub(crate) fn DateTimeStyleData(&self, node: usize) -> Option<&DateTimeStyleData> {
        self.date_time_custom_styles.get(&self.Node(node).Id())
    }
}
