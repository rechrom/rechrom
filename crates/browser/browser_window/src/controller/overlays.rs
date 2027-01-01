//! Separate HTML Pages above the selected tab. Each overlay owns its
//! layout and interaction state for as long as the window displays it.
use super::{
    chrome::{self, SelectPopupLayout},
    page::{Handle, Patch},
    page_presentation::Document,
    viewport::Viewport,
    views::{BrowserView, Menu, MenuKind},
};
use browser::page::ValidationMessageRect;
use interaction::{
    embedder::popup::{PopupMenuClose, PopupMenuItemType, PopupMenuRequest},
    input_events::{KeyEvent, MouseEvent, MouseEventType, Offset},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) struct Popup {
    pub page: Handle,
    kind: MenuKind,
    x: f64,
    width: f64,
    height: f64,
    actions: Vec<String>,
    selected: Option<usize>,
}

impl Popup {
    pub fn new(page: Handle, kind: MenuKind, menu: Menu) -> Self {
        Self {
            page,
            kind,
            x: menu.x,
            width: menu.width,
            height: menu.rows.len() as f64 * f64::from(menu.row_height) + 18.0,
            actions: menu.rows.into_iter().map(|row| row.0).collect(),
            selected: None,
        }
    }

    /// Move the existing menu with its hit region, preserving focus and scroll.
    pub fn reposition(&mut self, view: &BrowserView, viewport: Viewport) {
        let (x, width) = view.menu_bounds(self.kind, viewport.logical_width());
        if (self.x, self.width) != (x, width) {
            self.x = x;
            self.width = width;
            self.page.patch(Patch::Attribute {
                id: "popup".into(),
                name: "style".into(),
                value: Some(format!("left:{x}px;width:{width}px")),
            });
        }
    }

    pub fn contains(&self, point: Offset, viewport: Viewport) -> bool {
        let y = point.y - viewport.content_top_dip();
        point.x >= self.x
            && point.x < self.x + self.width
            && y >= 0.0
            && y < self.height.min(viewport.content_height())
    }

    pub fn move_focus(&mut self, key: &KeyEvent) -> bool {
        let reverse = match key.key.as_str() {
            "ArrowDown" => false,
            "ArrowUp" => true,
            "Tab" => key.modifiers.shift,
            _ => return false,
        };
        let count = self.actions.len();
        if count == 0 {
            return false;
        }
        let index = match (self.selected, reverse) {
            (None, true) | (Some(0), true) => count - 1,
            (None, false) => 0,
            (Some(i), true) => i - 1,
            (Some(i), false) => (i + 1) % count,
        };
        self.selected = Some(index);
        self.page.patch(Patch::Focus {
            id: self.actions[index].clone(),
        });
        true
    }

    pub fn selected_action(&self) -> Option<&str> {
        self.selected.map(|index| self.actions[index].as_str())
    }
}

/// WebPagePopupImpl for an InternalPopupMenu. The owner's document and
/// select identities travel back with Command::PopupMenuDidClose.
pub(super) struct SelectPopup {
    pub owner: Document,
    pub document: u128,
    pub select: u64,
    pub page: Handle,
    layout: SelectPopupLayout,
    // Indices in the owner's list, in keyboard traversal order. Disabled rows,
    // group labels and separators remain in the HTML but cannot receive focus.
    options: Vec<i32>,
    highlighted: Option<usize>,
    pressed: bool,
}

impl SelectPopup {
    pub fn new(
        owner: Document,
        page: Handle,
        request: &PopupMenuRequest,
        layout: SelectPopupLayout,
    ) -> Self {
        let options: Vec<_> = request
            .items
            .iter()
            .filter(|item| item.item_type == PopupMenuItemType::Option && !item.disabled)
            .map(|item| item.list_index)
            .collect();
        let selected = options
            .iter()
            .position(|&index| index == request.selected_index);
        let mut popup = Self {
            owner,
            document: request.document,
            select: request.select,
            page,
            layout,
            options,
            highlighted: None,
            pressed: false,
        };
        if let Some(index) = selected {
            popup.highlight(index);
        }
        popup
    }

    fn highlight(&mut self, index: usize) {
        self.highlighted = Some(index);
        self.page.patch(Patch::Focus {
            id: chrome::select_popup_option_id(self.options[index]),
        });
    }

    /// ListPicker::_handleKeyDown moves among selectable rows without
    /// wrapping. Accepting a selection returns the original list index.
    pub fn key_down(&mut self, key: &KeyEvent) -> Option<PopupMenuClose> {
        let key_name = key.key.as_str();
        if key_name == "Escape" {
            return Some(PopupMenuClose::Cancel);
        }
        if matches!(key_name, "Enter" | "Tab" | "F4")
            || (key.modifiers.alt && matches!(key_name, "ArrowUp" | "ArrowDown"))
        {
            return Some(self.highlighted.map_or(PopupMenuClose::Cancel, |i| {
                PopupMenuClose::SetValue {
                    list_index: self.options[i],
                    is_keyboard_event: true,
                }
            }));
        }
        let last = self.options.len().checked_sub(1)?;
        let next = match (key_name, self.highlighted) {
            ("ArrowDown", Some(i)) => (i + 1).min(last),
            ("ArrowUp", Some(i)) => i.saturating_sub(1),
            ("PageDown", Some(i)) => (i + 10).min(last),
            ("PageUp", Some(i)) => i.saturating_sub(10),
            ("ArrowDown" | "ArrowUp" | "PageDown" | "PageUp", None) | ("Home", _) => 0,
            ("End", _) => last,
            _ => return None,
        };
        self.highlight(next);
        None
    }

    pub fn contains(&self, point: Offset, viewport: Viewport) -> bool {
        let rect = self.layout;
        let top = viewport.content_top_dip() + rect.y;
        point.x >= rect.x
            && point.x < rect.x + rect.width
            && point.y >= top
            && point.y < top + rect.height
    }

    /// A press begun here keeps its release even outside the popup.
    pub fn route_mouse(&mut self, event: &mut MouseEvent, viewport: Viewport) -> bool {
        let inside = self.contains(event.position, viewport);
        match event.r#type {
            MouseEventType::kDown if inside => self.pressed = true,
            MouseEventType::kUp if self.pressed => self.pressed = false,
            MouseEventType::kDown | MouseEventType::kUp => return false,
            _ if !self.pressed && (!inside || event.buttons != 0) => return false,
            _ => {}
        }
        event.position.y -= viewport.content_top_dip();
        true
    }
}

/// Non-interactive browser UI. Its independent Page never receives author
/// input or shares DOM state with the anchored document.
pub(super) struct ValidationOverlay {
    pub owner: Document,
    control: u64,
    anchor: ValidationMessageRect,
    size: Option<(f64, f64)>,
    pub hiding_deadline: Option<Instant>,
    message: Arc<[u16]>,
    pub page: Handle,
}

impl ValidationOverlay {
    pub fn new(
        owner: Document,
        page: Handle,
        control: u64,
        anchor: ValidationMessageRect,
        message: Arc<[u16]>,
    ) -> Self {
        Self {
            owner,
            page,
            control,
            anchor,
            message,
            size: None,
            hiding_deadline: None,
        }
    }

    pub fn matches(&self, document: Document, control: u64) -> bool {
        self.owner == document && self.control == control
    }

    pub fn update(
        &mut self,
        anchor: ValidationMessageRect,
        message: Arc<[u16]>,
        viewport: Viewport,
    ) {
        self.anchor = anchor;
        let mut patches = self.size.map_or_else(Vec::new, |size| {
            chrome::validation_bubble_position(anchor, size, viewport)
        });
        if self.message != message {
            patches.push(Patch::Text {
                id: "main-message".into(),
                value: String::from_utf16_lossy(&message),
            });
            self.message = message;
        }
        self.page.patches(patches);
    }

    pub fn measured(&mut self, document: Document, size: (f64, f64), viewport: Viewport) {
        if self.page.document != document || self.hiding_deadline.is_some() {
            return;
        }
        self.size = Some(size);
        self.page.patches(chrome::validation_bubble_position(
            self.anchor,
            size,
            viewport,
        ));
    }

    pub fn start_hiding(&mut self, viewport: Viewport) {
        if self.hiding_deadline.is_some() {
            return;
        }
        let height = f64::from(viewport.height) / viewport.scale;
        let bottom = self.size.is_some_and(|(_, bubble_height)| {
            height - self.anchor.y - self.anchor.height < bubble_height
        });
        let class = if bottom {
            "hiding bottom-arrow"
        } else {
            "hiding"
        };
        self.page.patch(Patch::Attribute {
            id: "container".into(),
            name: "class".into(),
            value: Some(class.into()),
        });
        // ValidationMessageClientImpl::HideValidationMessage resets the
        // overlay when the #container.hiding opacity transition finishes.
        self.hiding_deadline = Some(Instant::now() + Duration::from_micros(133_330));
    }
}

/// A detached page can still announce the disappearance of its alert.
/// Preserve its original identity even after a navigation commits.
pub(super) fn announce_validation(
    document: Document,
    event: &browser::page::ValidationMessageVisibility,
) {
    // Shared native/headless semantic accessibility ingress. A
    // platform AX tree can consume this same immutable alert;
    // keep it observable even when that tree is unavailable.
    eprintln!(
        "rechrom-accessibility-event {}",
        serde_json::json!({
            "kind": "validation-message-visibility",
            "role": "alert",
            "tab_id": document.0,
            "document_generation": document.1,
            "sequence": event.sequence,
            "control": event.control,
            "visible": event.visible,
            "message": String::from_utf16_lossy(&event.message),
        })
    );
}
