// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// Source select_type.cc:455-591,728-759,773-899,987-989;
// html_select_element.cc:1683-1730; internal_popup_menu.cc:625-704.

use crate::{PopupMenuAnchor, PopupMenuRequest, PopupMenuShowEventType, SelectPopupInput};
impl SelectPopupInput<'_> {
    pub(super) fn Request(
        &self,
        anchor: PopupMenuAnchor,
        show_type: PopupMenuShowEventType,
    ) -> PopupMenuRequest {
        let (selected_index, items) = self.PopupMenuItems();
        let (is_rtl, font_size) = self.PopupMenuStyle();
        PopupMenuRequest {
            document: self.PopupDocumentIdentity(),
            select: self.node,
            selected_index,
            items,
            anchor,
            is_rtl,
            font_size,
            show_type,
        }
    }

    /// InternalPopupMenu::WriteDocument's `selectedIndex` and `children`
    /// (internal_popup_menu.cc:414-442): one entry per list item.
    pub(super) fn PopupMenuItems(
        &self,
    ) -> (
        i32,
        Vec<interaction_output::core::page::popup_menu::PopupMenuItem>,
    ) {
        use interaction_output::core::page::popup_menu::{PopupMenuItem, PopupMenuItemType};
        let Some(collection) = self.Read(|d, index| d.SelectCollection(index)) else {
            return (-1, Vec::new());
        };
        let ids = collection.ListItemNodeIds();
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let mut selected_index = -1;
        let mut items = Vec::with_capacity(ids.len());
        for (list_index, id) in ids.iter().copied().enumerate() {
            let list_index = list_index as i32;
            let Some(index) = document.FindNodeById(id) else {
                continue;
            };
            let node = document.Node(index);
            let item = {
                let attribute = |name: &str| {
                    node.FindAttribute(name)
                        .map_or_else(String::new, |attribute| attribute.value.to_string())
                };
                if node.IsHTMLElement("option") {
                    Some((
                        PopupMenuItem {
                            item_type: PopupMenuItemType::Option,
                            list_index,
                            label: String::from_utf16_lossy(
                                &document.OptionDisplayLabelUTF16(index),
                            ),
                            title: attribute("title"),
                            aria_label: attribute("aria-label"),
                            disabled: document.IsDisabledFormControl(index),
                            in_group: document.OptionOwnerOptgroup(index).is_some(),
                        },
                        document.OptionSelected(index),
                    ))
                } else if node.IsHTMLElement("optgroup") {
                    // HTMLOptGroupElement::GroupLabelText: the label,
                    // whitespace stripped and simplified.
                    let label = attribute("label")
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    Some((
                        PopupMenuItem {
                            item_type: PopupMenuItemType::OptGroup,
                            list_index,
                            label,
                            title: attribute("title"),
                            aria_label: attribute("aria-label"),
                            disabled: document.IsDisabledFormControl(index),
                            in_group: false,
                        },
                        false,
                    ))
                } else if node.IsHTMLElement("hr") {
                    let in_group = node
                        .Parent()
                        .is_some_and(|parent| document.Node(parent).IsHTMLElement("optgroup"));
                    Some((
                        PopupMenuItem {
                            item_type: PopupMenuItemType::Separator,
                            list_index,
                            label: String::new(),
                            title: attribute("title"),
                            aria_label: attribute("aria-label"),
                            disabled: document.IsDisabledFormControl(index),
                            in_group,
                        },
                        false,
                    ))
                } else {
                    None
                }
            };
            if let Some((item, selected)) = item {
                // HTMLSelectElement::SelectedListIndex (cc:891-900).
                if selected && selected_index < 0 {
                    selected_index = list_index;
                }
                items.push(item);
            }
        }
        (selected_index, items)
    }
    /// WriteDocument's `isRTL` (internal_popup_menu.cc:447-448) and the base
    /// font size its ItemIterationContext serializes, in CSS pixels.
    pub(super) fn PopupMenuStyle(&self) -> (bool, f64) {
        self.Read(|d, select| {
            d.ResolvedStyleFor(select)
                .and_then(|s| s.ComputedStyle())
                .map(|s| {
                    let zoom = s.EffectiveZoom().max(f32::MIN_POSITIVE);
                    (
                        !s.IsLeftToRightDirection(),
                        f64::from(s.ComputedFontSize() / zoom),
                    )
                })
        })
        .flatten()
        .unwrap_or((false, 13.0))
    }
}
