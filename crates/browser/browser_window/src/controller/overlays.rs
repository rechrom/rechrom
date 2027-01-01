//! Content-owned form UI. These widgets also work in windows without a browser Page.
use super::{
    browser_ui::{self, SelectPopupLayout},
    page::{Command, Handle, Host, Patch},
    page_presentation::Document,
    routing::{InputSurfaceRouting, SurfaceRoute},
    tabs::Tabs,
    viewport::{Viewport, WindowGeometry},
    views::EMBEDDED_VIEWS,
};
use browser::page::{ValidationMessageRect, ValidationMessageUpdate};
use interaction::{
    embedder::popup::{PopupMenuClose, PopupMenuItemType, PopupMenuRequest},
    input_events::{KeyEvent, Offset},
};
use std::{
    io,
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) const VALIDATION: u64 = u64::MAX - 1;
const SELECT: u64 = u64::MAX - 2;

/// Child Pages outlive individual input events. Keep generation counters after
/// dismissal so that late document messages cannot target a reopened widget.
#[derive(Default)]
pub(super) struct Overlays {
    select: Option<SelectPopup>,
    validation: Option<ValidationOverlay>,
    select_generation: u64,
    validation_generation: u64,
}

impl Overlays {
    /// BrowserView paint order, also used for copy fences. A content popup
    /// can only be embedded alongside the document that requested it.
    pub fn child_views<'a>(
        &'a self,
        active: Option<&'a Handle>,
    ) -> [Option<&'a Handle>; EMBEDDED_VIEWS.len()] {
        let owner = active.map(|page| page.document);
        [
            active,
            self.select()
                .filter(|p| Some(p.client.owner) == owner)
                .map(|p| &p.page),
            self.validation
                .as_ref()
                .filter(|p| Some(p.owner) == owner)
                .map(|p| &p.page),
        ]
    }

    pub fn pages(&self) -> impl Iterator<Item = &Handle> {
        [
            self.select().map(|p| &p.page),
            self.validation.as_ref().map(|p| &p.page),
        ]
        .into_iter()
        .flatten()
    }

    // Borrow the live widgets for input. Removing one must release its routes.
    pub fn select(&self) -> Option<&SelectPopup> {
        self.select.as_ref()
    }

    pub fn select_mut(&mut self) -> Option<&mut SelectPopup> {
        self.select.as_mut()
    }

    // Validation bubbles never participate in hit testing or input capture.
    pub fn input_page(&self, document: Document) -> Option<&Handle> {
        let page = &self.select()?.page;
        (page.document == document).then_some(page)
    }

    pub fn route(&self, point: Offset, viewport: Viewport) -> Option<SurfaceRoute> {
        let popup = self.select()?;
        popup.contains(point, viewport).then(|| SurfaceRoute {
            document: popup.page.document,
            origin: viewport.overlay_origin(),
        })
    }

    pub fn open_select(
        &mut self,
        pages: &Host,
        geometry: &WindowGeometry,
        client: SelectClient,
        request: &PopupMenuRequest,
    ) -> io::Result<()> {
        let layout = browser_ui::select_popup_layout(
            request,
            geometry.root.logical_width(),
            geometry.root.content_height(),
        );
        self.select_generation += 1;
        let page = pages.create_child(
            geometry,
            (SELECT, self.select_generation),
            "browser://select-popup",
            "Select menu",
            &browser_ui::select_popup_document(request, &layout),
        )?;
        self.select = Some(SelectPopup::new(client, page, request, layout));
        Ok(())
    }

    pub fn dismiss_select(&mut self, input: &mut InputSurfaceRouting) -> Option<SelectClient> {
        let popup = self.select.take()?;
        input.SurfaceRemoved(popup.page.document);
        Some(popup.client)
    }

    pub fn validation_deadline(&self) -> Option<Instant> {
        self.validation.as_ref()?.hiding_deadline
    }

    pub fn dismiss_validation(&mut self) -> bool {
        self.validation.take().is_some()
    }

    pub fn dismiss_failed_validation(&mut self, document: Document) -> bool {
        self.validation
            .take_if(|overlay| overlay.owner == document || overlay.page.document == document)
            .is_some()
    }

    pub fn validation_measured(
        &mut self,
        document: Document,
        size: (f64, f64),
        viewport: Viewport,
    ) {
        if let Some(overlay) = &mut self.validation {
            overlay.measured(document, size, viewport);
        }
    }

    /// A delayed hide keeps its Page in the scene through the CSS transition.
    /// Return true when the window must publish a scene immediately.
    pub fn validation_message(
        &mut self,
        pages: &Host,
        geometry: &WindowGeometry,
        document: Document,
        update: ValidationMessageUpdate,
    ) -> io::Result<bool> {
        let viewport = geometry.root.overlay();
        match update {
            ValidationMessageUpdate::Hide { control, immediate } => {
                let Some(overlay) = self
                    .validation
                    .as_mut()
                    .filter(|overlay| overlay.matches(document, control))
                else {
                    return Ok(false);
                };
                if immediate {
                    return Ok(self.dismiss_validation());
                }
                overlay.start_hiding(viewport);
                Ok(false)
            }
            ValidationMessageUpdate::Show {
                control,
                anchor,
                message,
            } => {
                if self.validation_deadline().is_some() {
                    self.dismiss_validation();
                }
                if let Some(overlay) = self
                    .validation
                    .as_mut()
                    .filter(|overlay| overlay.matches(document, control))
                {
                    overlay.update(anchor, message, viewport);
                } else {
                    self.validation_generation += 1;
                    let page = pages.create_child(
                        geometry,
                        (VALIDATION, self.validation_generation),
                        "browser://validation-message",
                        "Validation message",
                        &browser_ui::validation_bubble_document(&message),
                    )?;
                    self.validation = Some(ValidationOverlay::new(
                        document, page, control, anchor, message,
                    ));
                }
                Ok(true)
            }
        }
    }
}

/// A control can be replaced within a Page, or its whole Page can navigate.
/// Match all three identities before closing a picker on the owner's behalf.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct SelectClient {
    pub owner: Document,
    pub document: u128,
    pub select: u64,
}

impl SelectClient {
    pub fn notify(self, tabs: &Tabs<Handle>, close: PopupMenuClose) {
        if let Some(page) = tabs.primary_page(self.owner) {
            page.send(Command::PopupMenuDidClose {
                document: self.document,
                select: self.select,
                close,
            });
        }
    }
}

/// WebPagePopupImpl for an InternalPopupMenu.
pub(super) struct SelectPopup {
    pub client: SelectClient,
    pub page: Handle,
    layout: SelectPopupLayout,
    // Indices in the owner's list, in keyboard traversal order. Disabled rows,
    // group labels and separators remain in the HTML but cannot receive focus.
    options: Vec<i32>,
    highlighted: Option<usize>,
}

impl SelectPopup {
    fn new(
        client: SelectClient,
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
            client,
            page,
            layout,
            options,
            highlighted: None,
        };
        if let Some(index) = selected {
            popup.highlight(index);
        }
        popup
    }

    fn highlight(&mut self, index: usize) {
        self.highlighted = Some(index);
        self.page.patch(Patch::Focus {
            id: browser_ui::select_popup_option_id(self.options[index]),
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

    fn contains(&self, point: Offset, viewport: Viewport) -> bool {
        let rect = self.layout;
        let top = viewport.content_top_dip() + rect.y;
        point.x >= rect.x
            && point.x < rect.x + rect.width
            && point.y >= top
            && point.y < top + rect.height
    }
}

/// Non-interactive browser UI. Its independent Page never receives author
/// input or shares DOM state with the anchored document.
struct ValidationOverlay {
    owner: Document,
    control: u64,
    anchor: ValidationMessageRect,
    size: Option<(f64, f64)>,
    hiding_deadline: Option<Instant>,
    message: Arc<[u16]>,
    page: Handle,
}

impl ValidationOverlay {
    fn new(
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

    fn matches(&self, document: Document, control: u64) -> bool {
        self.owner == document && self.control == control
    }

    fn update(&mut self, anchor: ValidationMessageRect, message: Arc<[u16]>, viewport: Viewport) {
        self.anchor = anchor;
        let mut patches = self.size.map_or_else(Vec::new, |size| {
            browser_ui::validation_bubble_position(anchor, size, viewport)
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

    fn measured(&mut self, document: Document, size: (f64, f64), viewport: Viewport) {
        if self.page.document != document || self.hiding_deadline.is_some() {
            return;
        }
        self.size = Some(size);
        self.page.patches(browser_ui::validation_bubble_position(
            self.anchor,
            size,
            viewport,
        ));
    }

    fn start_hiding(&mut self, viewport: Viewport) {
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
