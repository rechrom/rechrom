//! Native services for SelectionController. All DOM/layout loans end before
//! listener dispatch. Selection, markers and paint invalidation keep their
//! original retained owners. The touch / AdjustSelectionReset context menus
//! are the frame's EventHandler::ShowNonLocatedContextMenu with the input's
//! turn (selection_controller.cc:1218-1224,1260-1263), which reads its
//! placement source in core (`nonlocated_context_menu`).
use interaction_editing::core::editing::frame_mouse_selection::{
    FrameMouseSelection, MouseSelectionSettings, SelectionControllerServices,
};
use interaction_editing::core::editing::frame_selection_positions::{
    FrameSelectionPositions, SelectionFrameView,
};
use super::*;
use interaction_editing::core::editing::editing_position_context::{
    CompositionMarkerOwner, CompositionTextQuery as Q, CompositionTextResult as V,
};
use crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControlOwners;
use crate::hit_testing_unit::pointer_hit_test::{InteractionTextSettings, PagePointerGeometry};
use interaction_editing::core::editing::selection_controller::SelectionContextMenu;
use interaction_input::ui::base::mojom::menu_source_type::MenuSourceType;
use layout::editing::{DOMSelection, EditingPositionWithAffinity};

/// The frame's LocalFrameView, Settings and resident hit test as its
/// SelectionController reads them (`interaction_editing`'s
/// `SelectionFrameView`), over the frame's resident geometry.
pub struct PageSelectionFrameView {
    frame: Option<MouseFrameGeometryRef>,
    geometry: Rc<dyn PagePointerGeometry>,
}
impl PageSelectionFrameView {
    /// The view over the frame's resident geometry alone (its hit test and
    /// Settings), for FrameSelection::Contains outside an input.
    pub fn ForGeometry(geometry: Rc<dyn PagePointerGeometry>) -> Self {
        Self {
            frame: None,
            geometry,
        }
    }
}
impl SelectionFrameView for PageSelectionFrameView {
    fn TextSettings(&self) -> Option<InteractionTextSettings> {
        self.geometry.InteractionTextSettings()
    }
    fn HasView(&self) -> bool {
        self.frame.as_ref().is_some_and(|frame| frame.HasFrameView())
    }
    fn ConvertFromRootFrame(&self, p: (f64, f64)) -> Option<(f64, f64)> {
        use interaction_input::public::common::input::web_pointer_properties::PointF;
        let p = self
            .frame
            .as_ref()?
            .ConvertFromRootFrame(PointF::new(p.0 as f32, p.1 as f32))?;
        Some((p.x() as f64, p.y() as f64))
    }
    fn HitTest(
        &self,
        location: interaction_hit_testing::core::layout::hit_test_location::HitTestLocation,
        request: u32,
    ) -> Result<crate::hit_testing_unit::pointer_hit_test::PointerHitResult, String> {
        self.geometry
            .HitTest(location, request)
            .map(|hit| hit.result)
            .map_err(|error| format!("{error:?}"))
    }
}
impl EventDispatcher<'_, '_> {
    /// The frame's SelectionController view over `geometry`.
    pub(crate) fn SelectionFrameView(
        &self,
        geometry: Rc<dyn PagePointerGeometry>,
    ) -> Rc<PageSelectionFrameView> {
        Rc::new(PageSelectionFrameView {
            frame: self.units.event_handling.mouse_frame_geometry.borrow().clone(),
            geometry,
        })
    }
    /// The frame's selection positions (`interaction_editing`) for one call.
    pub(crate) fn SelectionPositions(
        &self,
        geometry: Rc<dyn PagePointerGeometry>,
    ) -> FrameSelectionPositions<'_> {
        FrameSelectionPositions::new(
            self,
            self.focus_services.clone(),
            self.units.event_handling.source_input.selection.clone(),
            geometry.InteractionTextSettings(),
        )
    }
}
/// The frame's full SelectionController owner and geometry
/// (`interaction_editing`'s `FrameMouseSelection`) for one call.
pub(crate) fn PageMouseSelection<'a>(
    dispatcher: &'a EventDispatcher<'_, '_>,
    geometry: Rc<dyn PagePointerGeometry>,
    services: &'a dyn SelectionControllerServices,
) -> Rc<FrameMouseSelection<'a>> {
    FrameMouseSelection::new(
        dispatcher,
        dispatcher.focus_services.clone(),
        dispatcher.units.event_handling.source_input.selection.clone(),
        dispatcher.SelectionFrameView(geometry),
        services,
    )
}

/// The frame's SelectionController services (Settings, document markers,
/// paint invalidation, suggestion taps, middle-click paste and its context
/// menus, which are the frame EventHandler's ShowNonLocatedContextMenu).
pub(crate) struct PageMouseSelectionServicesOwner<'a, 'listener, 'frame> {
    dispatcher: &'a EventDispatcher<'listener, 'frame>,
    controls: Rc<PagePointerScrollControlOwners>,
    document_identity: u128,
}
impl<'a, 'listener, 'frame> PageMouseSelectionServicesOwner<'a, 'listener, 'frame> {
    pub(crate) fn new(
        dispatcher: &'a EventDispatcher<'listener, 'frame>,
        controls: Rc<PagePointerScrollControlOwners>,
    ) -> Self {
        let document_identity = dispatcher
            .document
            .borrow()
            .GetDocument()
            .RootHandle()
            .Identity();
        Self {
            dispatcher,
            controls,
            document_identity,
        }
    }
    pub(crate) fn Controls(&self) -> Rc<PagePointerScrollControlOwners> {
        self.controls.clone()
    }
    fn Frame(&self) -> &crate::editing_unit::frame_selection::PageFrameSelection {
        &self.dispatcher.frame_selection
    }
}
impl SelectionControllerServices for PageMouseSelectionServicesOwner<'_, '_, '_> {
    fn Settings(&self) -> MouseSelectionSettings {
        // Settings.json5:431,979,1260: these are the frame's current platform
        // defaults; the embedding has no overriding Settings mutation today.
        MouseSelectionSettings {
            select_trailing_whitespace: cfg!(target_os = "windows"),
            spellcheck_enabled_by_default: true,
            middle_click_paste_allowed: true,
        }
    }
    fn MarkerOwner(&self) -> CompositionMarkerOwner {
        self.dispatcher
            .units.editing.editor
            .ime_typing
            .MarkerOwner(self.document_identity)
    }
    // Source: selection_controller.cc:1218-1224,1260-1263:
    // frame_->GetEventHandler().ShowNonLocatedContextMenu(nullptr, source).
    fn ShowContextMenu(&self, kind: SelectionContextMenu) -> Result<(), &'static str> {
        let Some((handler, turn)) = self.dispatcher.EventHandlerForTurn() else {
            return Err("LocalFrame::GetEventHandler outside an input turn");
        };
        handler.ShowNonLocatedContextMenu(
            &*turn,
            None,
            match kind {
                SelectionContextMenu::Touch => MenuSourceType::kTouch,
                SelectionContextMenu::AdjustSelectionReset => MenuSourceType::kAdjustSelectionReset,
            },
        );
        Ok(())
    }
    fn MarkSelectionEndpointsForRepaint(
        &self,
        selection: Option<DOMSelection>,
    ) -> Result<(), &'static str> {
        self.Frame().MarkSelectionEndpointsForRepaint(selection);
        Ok(())
    }
    fn HandlePotentialSuggestionTap(
        &self,
        position: EditingPositionWithAffinity,
    ) -> Result<(), &'static str> {
        let owner = self.MarkerOwner();
        if !self.Frame().IsAvailable()
            || self
                .dispatcher
                .units.editing.editor
                .ime_typing
                .text_suggestion
                .is_suggestion_menu_open
                .get()
        {
            return Ok(());
        }
        let Some(V::PotentialSuggestionTap(found)) = self
            .Frame()
            .CompositionText(Q::PotentialSuggestionTap { owner, position })
        else {
            return Err("TextSuggestionController marker geometry");
        };
        if found {
            // Text suggestion menus are an Android embedder capability. The
            // retained host is optional on other platforms, as in Blink.
            if let Some(host) = self
                .dispatcher
                .units.editing.editor
                .ime_typing
                .text_suggestion_host
                .borrow()
                .as_ref()
            {
                host.StartSuggestionMenuTimer()?;
            }
        }
        Ok(())
    }
    fn ExecutePasteGlobalSelection(&self) -> Result<bool, &'static str> {
        crate::event_dispatch_unit::dispatcher::clipboard_commands::Execute(
            self.dispatcher,
            interaction_editing::core::editing::commands::editor_command_table::ExecuteFunction::ClipboardCommands_ExecutePasteGlobalSelection,
        )
        .expect("clipboard command descriptor")
    }
    fn IsFocusedOrMainFrame(&self) -> bool {
        self.Frame().IsFocusedOrMainFrame()
    }
}
impl EventDispatcher<'_, '_> {
    pub(crate) fn CreatePasteTextFragment(
        &self,
        text: &[u16],
    ) -> Result<interaction_editing::core::editing::serializers::selection_markup::RetainedFragment, &'static str> {
        let frame = &self.frame_selection;
        frame.PrepareEditing();
        let Some(selection) = frame.Current() else {
            return Err("ClipboardCommands selected range");
        };
        let Some(V::FragmentFromTextContext(mut context)) =
            frame.CompositionText(Q::FragmentFromTextContext(selection))
        else {
            return Err("CreateFragmentFromText context");
        };
        context.default_paragraph_separator =
            self.units.editing.editor.ime_typing.editor.DefaultParagraphSeparator();
        interaction_editing::core::editing::serializers::selection_markup::CreateFragmentFromText(
            &self.document,
            &self.emit,
            &context,
            text,
        )
        .map_err(|_| "CreateFragmentFromText")
    }
}
