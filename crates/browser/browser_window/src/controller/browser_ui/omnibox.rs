//! The browser keeps the edit model with each tab. The toolbar's one Page
//! supplies the text field, hit testing, caret, word selection and IME.
use crate::controller::page_dom::find_id;
use window_compositor::Document;
use browser::{
    native::Element,
    page::{Page, PageHostInput},
};
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use interaction::{
    events::MouseEvent,
    input_events::{FocusEvent, FocusEventType, InputEvent},
    queries::TextControlSelectionSnapshot as Selection,
};
use std::{cell::Cell, io};

pub(crate) const SEARCH_URL: &str = "https://www.google.com/search";

// OmniboxTextController::getInfoForCurrentText / currentMatch
// (ios/chrome/browser/omnibox/model/omnibox_text_controller.mm:278-328).
// Classify only accepted omnibox text. Navigation requests, file opens and
// address-bar edits must never trigger a search on their own.
pub(crate) fn destination_for_input(input: String) -> String {
    let text = input.trim();
    let authority = text.split(['/', '\\', '?', '#']).next().unwrap_or_default();
    // AutocompleteInput::Parse (autocomplete_input.cc:315-375,410-436,489-575).
    // Preserve explicit schemes, credentials, ports and local paths for
    // normal URL validation, even if the input turns out to be invalid.
    if text.is_empty()
        || text.contains("://")
        || authority.contains([':', '@'])
        || text.starts_with(['/', '\\'])
        || std::path::Path::new(text).exists()
    {
        return input;
    }
    if !authority.contains(char::is_whitespace) {
        // Keep existing intranet addresses navigable. Without a history
        // provider, retain dotted hosts and explicit host/path references.
        if !authority.is_empty() && authority != text {
            return input;
        }
        match url::Host::parse(authority) {
            Ok(url::Host::Domain(host)) if host == "localhost" || host.contains('.') => {
                return input
            }
            Ok(url::Host::Ipv6(_)) => return input,
            Ok(url::Host::Ipv4(_)) if authority.split('.').count() == 4 => return input,
            _ => {}
        }
    }

    // SearchProvider::CalculateRelevanceForVerbatimIgnoringKeywordModeState
    // (search_provider.cc:1486-1499). A bare word is UNKNOWN, so the
    // verbatim search wins when there is no stronger navigation match.
    let mut url = url::Url::parse(SEARCH_URL).expect("valid default search URL");
    url.query_pairs_mut().append_pair("q", text);
    url.into()
}

// OmniboxEditModel::GetStateForTabSwitch/RestoreState
// (chrome/browser/ui/omnibox/omnibox_edit_model.cc:298-368) and
// OmniboxViewViews::SaveStateToTab/OnTabChanged (omnibox_view_views.cc:312-361).
#[derive(Default)]
pub struct OmniboxState {
    pub focused: bool,
    draft: Option<String>,
    selection: Option<Selection>,
}

fn permanent_text(location: &str) -> &str {
    // Rechrom's New Tab Page has a private backing URL.
    if location == "about:home" {
        ""
    } else {
        location
    }
}

fn select_all(len: usize) -> Selection {
    Selection {
        start: 0,
        end: len,
        backward: true,
    }
}

impl OmniboxState {
    pub fn reset(&mut self, focused: bool) {
        *self = Self {
            focused,
            ..Self::default()
        };
    }

    pub fn changed(&mut self, location: &str, text: String, selection: Selection) {
        self.focused = true;
        self.draft = (text != permanent_text(location)).then_some(text);
        self.selection = Some(selection);
    }

    pub fn clear(&mut self) {
        self.reset(true);
        self.draft = Some(String::new());
    }

    pub fn focus_all(&mut self) {
        self.focused = true;
        self.selection = None;
    }

    pub fn restore(&mut self) {
        // Clearing the entire field reverts and selects the permanent text
        // only when returning to this tab, not on Backspace itself.
        if self.draft.as_deref() == Some("") {
            self.reset(self.focused);
        }
    }

    pub fn location_changed(&mut self) -> bool {
        if self.draft.is_some() {
            return false;
        }
        self.selection = None;
        true
    }

    pub fn presentation(&self, document: Document, location: &str) -> Presentation {
        let value = self
            .draft
            .as_deref()
            .unwrap_or_else(|| permanent_text(location));
        Presentation {
            document,
            value: value.to_owned(),
            selection: self.focused.then(|| {
                self.selection
                    .unwrap_or_else(|| select_all(value.encode_utf16().count()))
            }),
        }
    }
}

#[derive(Clone)]
pub struct Presentation {
    document: Document,
    value: String,
    selection: Option<Selection>,
}

#[derive(Clone)]
pub enum Update {
    Show(Presentation),
    FocusAll,
    Blur,
}

#[derive(Clone)]
pub enum Action {
    Changed(String, Selection),
    Focus,
    Clear,
    Cancel,
    Revert,
    Blur,
}

/// One HTML input is reused across tab changes. Its listeners report
/// edits against the last presentation, even while another tab is loading.
#[derive(Default)]
pub struct OmniboxView {
    document: Cell<Option<Document>>,
    select_on_release: Cell<Option<(i16, f64, f64)>>,
}

impl OmniboxView {
    pub fn document(&self) -> Option<Document> {
        self.document.get()
    }

    // OmniboxViewViews (omnibox_view_views.cc:1383-1404,1464-1513).
    // The editor owns subsequent clicks, word selection and dragging.
    pub fn press(&self, input: &Element, mouse: &MouseEvent) {
        self.select_on_release.set(
            (!input.is_focused() && matches!(mouse.button(), 0 | 2))
                .then(|| (mouse.button(), mouse.clientX(), mouse.clientY())),
        );
    }

    pub fn drag(&self, input: &Element, mouse: &MouseEvent) {
        let Some((_, x, y)) = self.select_on_release.get() else {
            return;
        };
        // views::View::ExceededDragThreshold (view.cc:2231-2234,2945-2954).
        if (mouse.clientX() - x).abs() > 8.
            || (mouse.clientY() - y).abs() > 8.
            || input.selection_range().is_some_and(|s| s.start != s.end)
        {
            self.select_on_release.set(None);
        }
    }

    // Typing before release also consumes the pending first click.
    pub fn finish_press(&self, input: &Element, button: Option<i16>) {
        if let Some((pressed, _, _)) = self.select_on_release.take() {
            if button.is_none_or(|b| b == pressed) && input.is_focused() {
                input.set_selection_range(select_all(usize::MAX));
            }
        }
    }

    pub fn update(&self, page: &mut Page, update: &Update) -> io::Result<bool> {
        // Dispatch suppresses the initial focus event before first paint.
        let Some(id) = find_id(page, "address").filter(|_| page.HasPresentedFrame()) else {
            return Ok(false);
        };
        // Applying a saved range may dispatch focus/blur synchronously.
        // These are not new edits of either the outgoing or incoming tab.
        self.select_on_release.set(None);
        let mut owner = self.document.take();
        let result = match update {
            Update::Show(state) => {
                owner = Some(state.document);
                self.show(page, id, state)
            }
            Update::FocusAll => self.focus_all(page, id),
            Update::Blur => self.blur(page, id),
        };
        self.document.set(owner);
        result.map(|_| true)
    }

    fn show(&self, page: &mut Page, id: u64, state: &Presentation) -> io::Result<()> {
        if state.selection.is_none() {
            self.blur(page, id)?;
        }
        if value(page, id) != state.value {
            page.Apply(PageHostInput::DocumentMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetControlValue,
                target_node_id: id,
                value: state.value.clone(),
                ..Default::default()
            }))?;
        }
        if let Some(selection) = state.selection {
            focus(page, id)?;
            page.Apply(PageHostInput::TextControlSelection(id, selection))?;
        }
        Ok(())
    }

    fn blur(&self, page: &mut Page, id: u64) -> io::Result<()> {
        // OmniboxViewViews::OnBlur (omnibox_view_views.cc:1686-1734):
        // the model keeps the saved range, the inactive view deselects it.
        if let Some(range) = page.TextControlSelection(id).filter(|s| s.start != s.end) {
            let caret = if range.backward {
                range.start
            } else {
                range.end
            };
            page.Apply(PageHostInput::TextControlSelection(
                id,
                Selection {
                    start: caret,
                    end: caret,
                    backward: false,
                },
            ))?;
        }
        if page.FocusedNodeId() == Some(id) {
            page.Dispatch(&InputEvent::Focus(FocusEvent {
                r#type: FocusEventType::kBlur,
                target_node_id: id,
                ..Default::default()
            }))?;
        }
        Ok(())
    }

    fn focus_all(&self, page: &mut Page, id: u64) -> io::Result<()> {
        focus(page, id)?;
        let len = value(page, id).encode_utf16().count();
        page.Apply(PageHostInput::TextControlSelection(id, select_all(len)))
    }
}

fn focus(page: &mut Page, id: u64) -> io::Result<()> {
    if page.FocusedNodeId() != Some(id) {
        page.Dispatch(&InputEvent::Focus(FocusEvent {
            target_node_id: id,
            ..Default::default()
        }))?;
    }
    Ok(())
}

fn value(page: &Page, id: u64) -> String {
    page.Query().ControlValue(id).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_words_search_but_addresses_stay_navigations() {
        for query in ["你好", "ni hao", "Rechrom", "中文 & C++"] {
            let destination = destination_for_input(query.into());
            let url = url::Url::parse(&destination).unwrap();
            let mut params = url.query_pairs();
            assert_eq!(params.next(), Some(("q".into(), query.into())));
            assert_eq!(params.next(), None);
            assert!(destination.starts_with(SEARCH_URL));
        }
        for address in [
            "https://你好/",
            "例子。中国",
            "example.test/a b",
            "localhost",
            "127.0.0.1",
            "[::1]:8080",
            "intranet/",
            "about:home",
            "data:text/plain,你好",
            "file:///tmp/a b",
            "https://bad host/",
        ] {
            assert_eq!(destination_for_input(address.into()), address);
        }
    }

    #[test]
    fn tab_activation_restores_the_edit_and_direction_without_leaking_to_new_tab() {
        let mut tabs = crate::controller::tabs::Tabs::<()>::new();
        let original = tabs.active.id;
        let tab = &mut tabs.active;
        tab.fixture().status.location = "https://example.test".into();
        let selection = Selection {
            start: 1,
            end: 3,
            backward: true,
        };
        tab.edit_address("a🙂b".into(), selection);
        assert!(!tab.omnibox.location_changed());
        let second = tabs.add();
        tabs.active.omnibox.reset(true);
        let new_tab = tabs
            .active
            .omnibox
            .presentation((second, 1), &tabs.active.status().location);
        assert_eq!(new_tab.value, "");
        assert_eq!(new_tab.selection, Some(select_all(0)));
        assert!(tabs.activate(original));
        let tab = &mut tabs.active;
        tab.omnibox.restore();
        let state = tab
            .omnibox
            .presentation((original, 1), &tab.status().location);
        assert_eq!(state.value, "a🙂b");
        assert_eq!(state.selection, Some(selection));
        tab.omnibox.focus_all();
        assert_eq!(
            tab.omnibox
                .presentation((original, 1), &tab.status().location)
                .selection,
            Some(select_all(4))
        );
    }

    #[test]
    fn deleted_address_reverts_only_when_reactivating_the_tab() {
        // omnibox_view_views_unittest.cc:939-980.
        let mut model = OmniboxState::default();
        let url = "about:blank";
        model.changed(url, String::new(), select_all(0));
        assert!(model.presentation((1, 1), url).value.is_empty());
        model.restore();
        let restored = model.presentation((1, 1), url);
        assert_eq!(restored.value, url);
        assert_eq!(restored.selection, Some(select_all(url.len())));
        model.reset(false);
        assert!(model.presentation((1, 2), url).selection.is_none());
    }
}
