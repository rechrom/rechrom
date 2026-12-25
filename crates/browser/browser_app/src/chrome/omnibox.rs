//! The browser keeps the edit model with each tab. The toolbar's one Page
//! supplies the text field, hit testing, caret, word selection and IME.
use crate::page_presentation::Document;
use browser::page::Page;
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use interaction::input_events::*;
use interaction::queries::TextControlSelectionSnapshot as Selection;
use std::io;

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
pub enum Action {
    Changed(String, Selection),
    Accept(String),
    Revert,
    Blur,
}

// chrome/browser/ui/views/omnibox/omnibox_view_views.cc:1383-1404,
// 1464-1513,2135-2143. The first click selects on release. Let the editor
// handle drag selection, later clicks and multi-clicks without overriding it.
#[derive(Default)]
struct SelectOnRelease(Option<(MouseButton, Offset)>);

impl SelectOnRelease {
    fn press(&mut self, event: &MouseEvent, gaining_focus: bool) {
        self.0 = (gaining_focus
            && matches!(
                event.button,
                MouseButton::kPrimary | MouseButton::kSecondary
            ))
        .then_some((event.button, event.position));
    }

    fn drag(&mut self, position: Offset, has_selection: bool) {
        // views::View::ExceededDragThreshold (ui/views/view.cc:2231-2234,
        // 2945-2954), in device-independent pixels.
        if let Some((_, start)) = self.0 {
            if has_selection
                || (start.x - position.x).abs() > 8.
                || (start.y - position.y).abs() > 8.
            {
                self.0 = None;
            }
        }
    }

    fn release(&mut self, button: MouseButton) -> bool {
        self.0.take().is_some_and(|(pressed, _)| pressed == button)
    }
}

#[derive(Default)]
pub struct OmniboxView {
    field: Option<u64>,
    document: Document,
    select: SelectOnRelease,
}

impl OmniboxView {
    pub fn field(&self) -> Option<u64> {
        self.field
    }

    pub fn show(&mut self, page: &mut Page, id: u64, state: &Presentation) -> io::Result<()> {
        self.field = Some(id);
        self.document = state.document;
        self.select = SelectOnRelease::default();
        if state.selection.is_none() {
            self.blur(page, id)?;
        }
        if value(page, id) != state.value {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetControlValue,
                target_node_id: id,
                value: state.value.clone(),
                ..Default::default()
            })?;
        }
        if let Some(selection) = state.selection {
            focus(page, id)?;
            page.SetTextControlSelection(id, selection)?;
        }
        Ok(())
    }

    pub fn blur(&mut self, page: &mut Page, id: u64) -> io::Result<()> {
        self.select = SelectOnRelease::default();
        // OmniboxViewViews::OnBlur (omnibox_view_views.cc:1686-1734):
        // the model keeps the saved range, the inactive view deselects it.
        if let Some(range) = page.TextControlSelection(id).filter(|s| s.start != s.end) {
            let caret = if range.backward {
                range.start
            } else {
                range.end
            };
            page.SetTextControlSelection(
                id,
                Selection {
                    start: caret,
                    end: caret,
                    backward: false,
                },
            )?;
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

    pub fn focus_all(&mut self, page: &mut Page, id: u64) -> io::Result<()> {
        self.select = SelectOnRelease::default();
        focus(page, id)?;
        let len = value(page, id).encode_utf16().count();
        page.SetTextControlSelection(id, select_all(len))
    }

    pub fn before_input(&mut self, page: &mut Page, id: u64, input: &InputEvent) -> io::Result<()> {
        if self.select.0.is_some()
            && (matches!(input, InputEvent::Key(k) if k.r#type == KeyEventType::kDown)
                || matches!(input, InputEvent::TextInput(_) | InputEvent::Composition(_)))
        {
            self.focus_all(page, id)?;
        }
        Ok(())
    }

    pub fn after_input(
        &mut self,
        page: &mut Page,
        id: u64,
        input: &InputEvent,
        hit: bool,
        was_focused: bool,
    ) -> io::Result<Option<(Document, Action)>> {
        let focused = page.FocusedNodeId() == Some(id);
        match input {
            InputEvent::Mouse(e) => match e.r#type {
                MouseEventType::kDown => {
                    self.select.press(e, hit && !was_focused);
                    if !hit {
                        // The tab strip and toolbar buttons are mouse controls,
                        // not new keyboard focus owners (browser_view.cc:1975-2097).
                        if was_focused && !focused {
                            focus(page, id)?;
                        }
                        return Ok(None);
                    }
                    if !focused {
                        focus(page, id)?;
                    }
                }
                MouseEventType::kMove if e.buttons != 0 && focused => {
                    self.select.drag(
                        e.position,
                        page.TextControlSelection(id)
                            .is_some_and(|s| s.start != s.end),
                    );
                }
                MouseEventType::kUp => {
                    if self.select.release(e.button) {
                        self.focus_all(page, id)?;
                    } else if !focused || !hit {
                        return Ok(None);
                    }
                }
                _ => return Ok(None),
            },
            InputEvent::Key(k)
                if k.r#type == KeyEventType::kDown
                    && focused
                    && !k.ime_processed
                    && !k.is_composing =>
            {
                match k.key.as_str() {
                    "Enter" => {
                        // The key can arrive without an IME flag. Consult the
                        // focused editor, including composition-only updates.
                        let Some(state) = page.TextInputState() else {
                            return Ok(None);
                        };
                        if state.composition.is_some() {
                            return Ok(None);
                        }
                        let text = String::from_utf16_lossy(&state.text);
                        return Ok((!text.trim().is_empty())
                            .then_some((self.document, Action::Accept(text))));
                    }
                    // OmniboxEditModel::OnEscapeKeyPressed (omnibox_edit_model.cc:
                    // 1313-1367) reverts and selects the full permanent text.
                    "Escape" => return Ok(Some((self.document, Action::Revert))),
                    _ => {}
                }
            }
            InputEvent::Key(k) if k.r#type == KeyEventType::kUp => return Ok(None),
            _ if was_focused && !focused => return Ok(Some((self.document, Action::Blur))),
            _ if !focused => return Ok(None),
            _ => {}
        }
        Ok(page
            .TextControlSelection(id)
            .map(|selection| (self.document, Action::Changed(value(page, id), selection))))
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
    let owner = page.Document();
    let document = owner.GetDocument();
    document
        .FindNodeById(id)
        .map(|i| document.ControlValue(i))
        .unwrap_or_default()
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
        let mut tabs = crate::tabs::Tabs::<()>::new();
        let original = tabs.active.id;
        let tab = &mut tabs.active;
        tab.contents.status.location = "https://example.test".into();
        let selection = Selection {
            start: 1,
            end: 3,
            backward: true,
        };
        tab.omnibox.changed(&tab.contents.status.location, "a🙂b".into(), selection);
        assert!(!tab.omnibox.location_changed());
        let second = tabs.add();
        tabs.active.omnibox.reset(true);
        let new_tab = tabs
            .active
            .omnibox
            .presentation((second, 1), &tabs.active.contents.status.location);
        assert_eq!(new_tab.value, "");
        assert_eq!(new_tab.selection, Some(select_all(0)));
        assert!(tabs.activate(original));
        let tab = &mut tabs.active;
        tab.omnibox.restore();
        let state = tab.omnibox.presentation((original, 1), &tab.contents.status.location);
        assert_eq!(state.value, "a🙂b");
        assert_eq!(state.selection, Some(selection));
        tab.omnibox.focus_all();
        assert_eq!(
            tab.omnibox
                .presentation((original, 1), &tab.contents.status.location)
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
