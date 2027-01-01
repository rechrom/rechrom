//! The Page's input door for the host. Every embedding input that changes
//! Page or engine state crosses as one `PageHostInput` through `Page::Apply`,
//! as each engine takes its outside inputs through its own `Apply`. Queries
//! and lifecycle calls (Open, UpdateRendering, RunTask, Evaluate, ...) stay
//! separate methods.

use super::*;
use foundation::begin_frame::BeginFrameSource;
use std::ffi::CString;

pub use main_compositor::ViewportInsets;

/// One host input to the Page. Each variant names the Blink or Chromium
/// call the embedding makes.
pub enum PageHostInput<'a> {
    /// Register a precompiled entry for the current main document only.
    NativeScript(&'a str, webapi::native::Installer),
    /// A patch to the embedded document. Borrow image storage across this
    /// synchronous call and keep the current document's element identity.
    DocumentMutation(dom::dom_mutation::DOMMutation),
    #[cfg(feature = "inspector")]
    InspectorEdit(dom::Node, browser_inspection::dom::Edit),
    EmbeddedImage(&'a str, &'a image_resource::ImmutableImageBitmap),
    EmbeddedSurface(dom::Element, Option<viz::adapter::SurfaceId>),
    TextControlSelection(u64, interaction::queries::TextControlSelectionSnapshot),
    /// Replies to requests opened by the current document or one of its frames.
    DirectoryFilesChosen(DirectoryEnumerationResult),
    FileChooserCompleted(FileChooserCompletion),
    ColorChooserReplied(ColorChooserCompletion),
    SetFileInputDirectoryFiles(Option<u64>, u64, Option<interaction::embedder::file_chooser::FileChooserResult>),
    PopupMenuDidClose(u128, u64, interaction::embedder::popup::PopupMenuClose),
    /// Owned input and feedback posted by this Page's compositor.
    Compositor(CompositorMessage),
    FrameInput(
        interaction::input_events::InputEvent,
        std::time::Instant,
        usize,
    ),
    CanonicalFrameInput(
        interaction::input_events::InputEvent,
        interaction::input_events::OwnedInputPacket,
        std::time::Instant,
        usize,
    ),
    BrowserGesture(
        interaction::input_events::WebGestureEvent,
        u64,
        std::time::Instant,
    ),
    PresentationClock(PageCompositorClockMapping),
    NeedsCompositorAnimate,
    Visibility(bool, std::time::Instant),
    ResizeViewport(f64, f64, f64),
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
    /// FocusController::SetActive (the window became active or inactive).
    Active(bool),
    SelectionHandle(interaction::mutation::SelectionEdit),
    /// The platform FileReader backend for <input type=file> and drops.
    NativeFileReader(Arc<dyn fileapi::NativeFileReader>),
    /// Editor's platform KillRing.
    KillRing(Rc<dyn interaction::embedder::editing::KillRingPlatform>),
    /// The platform's initial editing and formatting preferences, also
    /// updated on activation.
    TextPreferences(platform::host::InteractionTextSettings),
    /// Settings::SetEditingBehavior, the UI locale and smart insert/delete
    /// (RendererPreferences).
    InteractionTextSettings {
        editing_behavior: interaction::embedder::editing::EditingBehaviorType,
        ui_locale: CString,
        smart_insert_delete_enabled: bool,
    },
    /// Settings::SetScrollAnimatorEnabled from WebPreferences::
    /// enable_scroll_animator (web_contents_impl.cc:3955-3958, applied by
    /// web_view_impl.cc ApplyWebPreferences).
    ScrollAnimatorEnabled(bool),
    /// The platform's date/time input locale data.
    TemporalInputLocale(interaction::embedder::forms::TemporalInputLocaleData),
    /// The native context-menu widget geometry (WebFrameWidgetImpl).
    ContextMenuWidgetGeometry(
        interaction::embedder::event_handler::NativeContextMenuWidgetGeometry,
    ),
    /// VisualProperties::screen_infos for this widget and all its local frames.
    ScreenInfo(platform::display::ScreenInfo),
    /// Widget placement and temporary occlusion inside the output surface.
    ViewportInsets(ViewportInsets),
    /// The content view's insets in CSS pixels, independent of display work area.
    SafeAreaInsets(platform::display::SafeAreaInsets),
    /// ScreenInfo's system cursor size in DIPs.
    SystemCursorSize {
        width_dip: f32,
        height_dip: f32,
    },
    /// The BeginFrame source the embedding delivers frames from.
    BeginFrameSource(Option<Arc<dyn BeginFrameSource>>),
    /// The tab's session storage namespace: content's NavigationController
    /// owns one SessionStorageNamespaceImpl per WebContents and hands it to
    /// every renderer Page the tab creates (the CreateView
    /// session_storage_namespace_id), so sessionStorage outlives each
    /// navigation's new Page.
    SessionStorageNamespace(Arc<webapi::dom_storage::SessionStorageNamespace>),
    /// The browser acknowledged a session-history item and state.
    SessionHistoryState {
        acknowledged: Arc<navigation_history::HistoryItemSnapshot>,
        state: navigation_history::SessionHistoryState,
    },
}

impl<'a> PageHostInput<'a> {
    /// Bind a Rust function to a script in the current trusted document.
    /// If parsing has not reached it, the document retains the function.
    pub fn RegisterNativeScript(
        id: &'a str,
        install: impl FnOnce(&webapi::native::Window) -> io::Result<()> + 'static,
    ) -> Self {
        Self::NativeScript(id, Box::new(install))
    }
}

impl From<platform::host::SystemCursorSize> for PageHostInput<'_> {
    fn from(size: platform::host::SystemCursorSize) -> Self {
        Self::SystemCursorSize {
            width_dip: size.width_dip as f32,
            height_dip: size.height_dip as f32,
        }
    }
}

impl Page {
    /// The Page's one host-input door.
    pub fn Apply(&mut self, mutation: PageHostInput<'_>) -> io::Result<()> {
        match mutation {
            PageHostInput::DirectoryFilesChosen(result) => {
                return self.DirectoryFilesChosen(result);
            }
            PageHostInput::FileChooserCompleted(completion) => {
                return self.FileChooserCompleted(completion);
            }
            PageHostInput::ColorChooserReplied(completion) => {
                return self.ColorChooserReplied(completion);
            }
            PageHostInput::SetFileInputDirectoryFiles(frame, input, result) => {
                return self.SetFileInputDirectoryFiles(frame, input, result);
            }
            PageHostInput::PopupMenuDidClose(document, select, close) => {
                return self.PopupMenuDidClose(document, select, close);
            }
            PageHostInput::NativeScript(id, install) => {
                return self.NativeScripts()?.register(id, install);
            }
            #[cfg(feature = "inspector")]
            PageHostInput::InspectorEdit(node, edit) => {
                // Release the tree before invoking script or updating layout.
                let change = self.InspectTree(|tree| tree.edit(node, edit))
                    .map_err(|msg| io::Error::new(io::ErrorKind::InvalidInput, msg))?;
                return self.ApplyDOMMutation(change);
            }
            PageHostInput::DocumentMutation(change) => return self.ApplyDOMMutation(change),
            PageHostInput::EmbeddedImage(source, bitmap) => {
                return self.SetEmbeddedImage(source, bitmap)
            }
            PageHostInput::EmbeddedSurface(element, surface) => {
                return self.SetEmbeddedSurface(element, surface)
            }
            PageHostInput::TextControlSelection(id, range) => {
                return self.SetTextControlSelection(id, range)
            }
            PageHostInput::Compositor(message) => return self.ApplyCompositorMessage(message),
            PageHostInput::FrameInput(event, queued_at, samples) => {
                return self.QueueFrameInput(event, queued_at, samples);
            }
            PageHostInput::CanonicalFrameInput(event, packet, queued_at, samples) => {
                return self.QueueCanonicalFrameInput(event, packet, queued_at, samples);
            }
            PageHostInput::BrowserGesture(event, dispatch_id, queued_at) => {
                return self.QueueBrowserGesture(event, dispatch_id, queued_at);
            }
            PageHostInput::PresentationClock(clock) => {
                self.BindExternalCompositorPresentationClock(clock)
            }
            PageHostInput::NeedsCompositorAnimate => self.SetNeedsCompositorAnimate(),
            PageHostInput::Visibility(visible, changed_at) => {
                self.NotifyPageVisibilityChanged(visible, changed_at)
            }
            PageHostInput::ResizeViewport(width, height, scale) => {
                return self.ResizeViewport(width, height, scale)
            }
            PageHostInput::ShouldPaintBaseBackgroundColor(value) => {
                self.SetShouldPaintBaseBackgroundColor(value)
            }
            PageHostInput::BaseBackgroundColor(color) => self.SetBaseBackgroundColor(color),
            PageHostInput::ShouldClearDocumentBackground(value) => {
                self.SetShouldClearDocumentBackground(value)
            }
            PageHostInput::SystemFontProvider(provider) => self.SetSystemFontProvider(provider),
            PageHostInput::PreferredColorScheme(scheme) => self.SetPreferredColorScheme(scheme),
            PageHostInput::ForcedColors(forced) => self.SetForcedColors(forced),
            PageHostInput::ExternalCompositor(external) => self.SetExternalCompositor(external)?,
            PageHostInput::LoadingWakeCallback(callback) => self.SetLoadingWakeCallback(callback),
            PageHostInput::UserInteractionState(mutation) => {
                return self.SetUserInteractionState(mutation);
            }
            PageHostInput::Active(active) => return self.SetActive(active),
            PageHostInput::SelectionHandle(edit) => {
                if self.state.IsPageActive() {
                    self.RootFrameTurn(
                        interaction::mutation::InteractionMutation::SelectionHandle(edit),
                    )?;
                }
            }
            PageHostInput::NativeFileReader(reader) => self.SetNativeFileReader(reader),
            PageHostInput::KillRing(ring) => self.SetKillRing(ring),
            PageHostInput::TextPreferences(text) => {
                self.SetInteractionTextSettings(
                    text.editing_behavior,
                    &text.ui_locale,
                    text.smart_insert_delete_enabled,
                );
                if let Some(locale) = text.temporal_locale {
                    self.SetTemporalInputLocale(locale);
                }
            }
            PageHostInput::InteractionTextSettings {
                editing_behavior,
                ui_locale,
                smart_insert_delete_enabled,
            } => self.SetInteractionTextSettings(
                editing_behavior,
                &ui_locale,
                smart_insert_delete_enabled,
            ),
            PageHostInput::ScrollAnimatorEnabled(enabled) => {
                self.state.settings.scroll_animator_enabled.set(enabled)
            }
            PageHostInput::TemporalInputLocale(locale) => self.SetTemporalInputLocale(locale),
            PageHostInput::SessionStorageNamespace(namespace) => {
                *self.state.FrameTree().session_storage.borrow_mut() = namespace
            }
            PageHostInput::ContextMenuWidgetGeometry(geometry) => {
                return self.SetContextMenuWidgetGeometry(geometry);
            }
            PageHostInput::ScreenInfo(info) => self.SetScreenInfo(info)?,
            PageHostInput::ViewportInsets(insets) => self.SetViewportInsets(insets),
            PageHostInput::SafeAreaInsets(insets) => self.SetSafeAreaInsets(insets),
            PageHostInput::SystemCursorSize {
                width_dip,
                height_dip,
            } => return self.SetSystemCursorSize(width_dip, height_dip),
            PageHostInput::BeginFrameSource(source) => self.SetBeginFrameSource(source),
            PageHostInput::SessionHistoryState {
                acknowledged,
                state,
            } => self.SetSessionHistoryState(acknowledged, state),
        }
        Ok(())
    }
}
