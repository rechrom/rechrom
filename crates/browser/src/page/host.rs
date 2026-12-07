//! The Page's input door for the host. Every embedding input that changes
//! Page or engine state crosses as one `PageMutation` through `Page::Apply`,
//! as each engine takes its outside inputs through its own `Apply`. Queries
//! and lifecycle calls (Open, UpdateRendering, RunTask, Evaluate, ...) stay
//! separate methods.

use super::*;
use foundation::begin_frame::BeginFrameSource;
use std::ffi::CString;

/// One host input to the Page. Each variant names the Blink or Chromium
/// call the embedding makes.
pub enum PageMutation {
    /// LocalFrameView::SetBaseBackgroundColor's paint switch
    /// (WebViewImpl::SetBaseBackgroundColorOverrideTransparent).
    ShouldPaintBaseBackgroundColor(bool),
    /// LocalFrameView::SetBaseBackgroundColor.
    BaseBackgroundColor(Color),
    /// LocalFrameView::SetShouldClearDocumentBackground (embedded frames).
    ShouldClearDocumentBackground(bool),
    /// The embedding's platform font provider (FontCache's platform half).
    SystemFontProvider(Box<dyn font_engine::system::SystemFontProvider>),
    /// WebThemeEngine / RendererPreferences preferred color scheme.
    PreferredColorScheme(PreferredColorScheme),
    /// WebThemeEngine forced-colors state.
    ForcedColors(ForcedColors),
    /// The embedding runs the compositor impl side off the document thread.
    ExternalCompositor(bool),
    /// The loader's wake for network progress on the document sequence.
    LoadingWakeCallback(URLWakeCallback),
    /// Document interaction state (hover, active, focus-visible, ...).
    UserInteractionState(dom::InteractionStateMutation),
    /// A host scroll of a scrollable area (ScrollableArea::SetScrollOffset).
    ScrollOffset(document::ScrollMutation),
    /// FocusController::SetActive (the window became active or inactive).
    Active(bool),
    /// The platform FileReader backend for <input type=file> and drops.
    NativeFileReader(Arc<dyn fileapi::NativeFileReader>),
    /// Editor's platform KillRing.
    KillRing(Rc<dyn interaction::embedder::editing::KillRingPlatform>),
    /// Settings::SetEditingBehavior, the UI locale and smart insert/delete
    /// (RendererPreferences).
    InteractionTextSettings {
        editing_behavior: interaction::embedder::editing::EditingBehaviorType,
        ui_locale: CString,
        smart_insert_delete_enabled: bool,
    },
    /// The platform's date/time input locale data.
    TemporalInputLocale(interaction::embedder::forms::TemporalInputLocaleData),
    /// The native context-menu widget geometry (WebFrameWidgetImpl).
    ContextMenuWidgetGeometry(interaction::embedder::event_handler::NativeContextMenuWidgetGeometry),
    /// ScreenInfo's system cursor size in DIPs.
    SystemCursorSize { width_dip: f32, height_dip: f32 },
    /// The BeginFrame source the embedding delivers frames from.
    BeginFrameSource(Option<Arc<dyn BeginFrameSource>>),
    /// The browser acknowledged a session-history item and state.
    SessionHistoryState {
        acknowledged: Arc<navigation_history::HistoryItemSnapshot>,
        state: navigation_history::SessionHistoryState,
    },
}

impl Page {
    /// The Page's one host-input door.
    pub fn Apply(&mut self, mutation: PageMutation) -> io::Result<()> {
        match mutation {
            PageMutation::ShouldPaintBaseBackgroundColor(value) => {
                self.SetShouldPaintBaseBackgroundColor(value)
            }
            PageMutation::BaseBackgroundColor(color) => self.SetBaseBackgroundColor(color),
            PageMutation::ShouldClearDocumentBackground(value) => {
                self.SetShouldClearDocumentBackground(value)
            }
            PageMutation::SystemFontProvider(provider) => self.SetSystemFontProvider(provider),
            PageMutation::PreferredColorScheme(scheme) => self.SetPreferredColorScheme(scheme),
            PageMutation::ForcedColors(forced) => self.SetForcedColors(forced),
            PageMutation::ExternalCompositor(external) => self.SetExternalCompositor(external),
            PageMutation::LoadingWakeCallback(callback) => self.SetLoadingWakeCallback(callback),
            PageMutation::UserInteractionState(mutation) => {
                return self.SetUserInteractionState(mutation);
            }
            PageMutation::ScrollOffset(mutation) => return self.SetScrollOffset(mutation),
            PageMutation::Active(active) => return self.SetActive(active),
            PageMutation::NativeFileReader(reader) => self.SetNativeFileReader(reader),
            PageMutation::KillRing(ring) => self.SetKillRing(ring),
            PageMutation::InteractionTextSettings {
                editing_behavior,
                ui_locale,
                smart_insert_delete_enabled,
            } => self.SetInteractionTextSettings(
                editing_behavior,
                &ui_locale,
                smart_insert_delete_enabled,
            ),
            PageMutation::TemporalInputLocale(locale) => self.SetTemporalInputLocale(locale),
            PageMutation::ContextMenuWidgetGeometry(geometry) => {
                return self.SetContextMenuWidgetGeometry(geometry);
            }
            PageMutation::SystemCursorSize {
                width_dip,
                height_dip,
            } => return self.SetSystemCursorSize(width_dip, height_dip),
            PageMutation::BeginFrameSource(source) => self.SetBeginFrameSource(source),
            PageMutation::SessionHistoryState {
                acknowledged,
                state,
            } => self.SetSessionHistoryState(acknowledged, state),
        }
        Ok(())
    }
}
