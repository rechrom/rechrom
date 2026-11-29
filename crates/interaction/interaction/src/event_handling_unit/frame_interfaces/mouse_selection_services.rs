//! Native services for SelectionController. All DOM/layout loans end before
//! listener dispatch. Selection, markers and paint invalidation keep their
//! original retained owners. The touch / AdjustSelectionReset context menus
//! are the frame's EventHandler::ShowNonLocatedContextMenu with the input's
//! turn (selection_controller.cc:1218-1224,1260-1263); this owner supplies
//! only its non-located placement source (FrameSelection carets, focused
//! element and frame-view coordinates).
use interaction_editing::core::editing::frame_mouse_selection::{
    FrameMouseSelection, MouseSelectionSettings, SelectionControllerServices,
};
use interaction_editing::core::editing::frame_selection_positions::{
    FrameSelectionPositions, SelectionFrameView,
};
use super::*;
use interaction_editing::core::editing::editing_position_context::{
    CompositionMarkerOwner, CompositionTextQuery as Q, CompositionTextResult as V,
    MouseSelectionGeometryQuery as MQ, MouseSelectionGeometryResult as MV,
    NonLocatedGeometryQuery as NQ, NonLocatedGeometryResult as NV,
};
use crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControlOwners;
use crate::{
    event_handling_unit::event_handler_frame::PageEventHandlerNodes,
    event_handling_unit::nonlocated_context_menu_coordinates::NativeContextMenuFrameCoordinates,
    hit_testing_unit::pointer_hit_test::{InteractionTextSettings, PagePointerGeometry},
    event_handling_unit::source_input_managers::ResidentCursorOwners,
};
use crate::core::input::event_handler::{
    nonlocated_context_menu::{NonLocatedCaret, NonLocatedContextMenuSource, NonLocatedSelectionFlags},
    NodeRef,
};
use foundation::gfx;
use interaction_editing::core::editing::selection_controller::SelectionContextMenu;
use interaction_input::{
    base::time::time::TimeTicks, ui::base::mojom::menu_source_type::MenuSourceType,
};
use std::cell::OnceCell;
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

pub(crate) struct PageMouseSelectionServicesOwner<'a, 'listener, 'frame> {
    dispatcher: &'a EventDispatcher<'listener, 'frame>,
    owners: &'a ResidentCursorOwners,
    geometry: Rc<dyn PagePointerGeometry>,
    controls: Rc<PagePointerScrollControlOwners>,
    nodes: OnceCell<Rc<PageEventHandlerNodes>>,
    error: RefCell<Option<&'static str>>,
    document_identity: u128,
    menu_selection: Cell<
        Option<(
            NonLocatedSelectionFlags,
            Option<NonLocatedCaret>,
            Option<NonLocatedCaret>,
            Option<u64>,
        )>,
    >,
}
impl<'a, 'listener, 'frame> PageMouseSelectionServicesOwner<'a, 'listener, 'frame> {
    pub(crate) fn new(
        dispatcher: &'a EventDispatcher<'listener, 'frame>,
        owners: &'a ResidentCursorOwners,
        geometry: Rc<dyn PagePointerGeometry>,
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
            owners,
            geometry,
            controls,
            nodes: OnceCell::new(),
            error: RefCell::new(None),
            document_identity,
            menu_selection: Cell::new(None),
        }
    }
    pub(crate) fn Controls(&self) -> Rc<PagePointerScrollControlOwners> {
        self.controls.clone()
    }
    /// The frame's Node resolution for the placement's Elements.
    fn Nodes(&self) -> &PageEventHandlerNodes {
        self.nodes.get_or_init(|| {
            PageEventHandlerNodes::new(self.dispatcher.KeyboardTargets(), self.geometry.clone())
        })
    }
    fn NodeId(&self, node: &NodeRef) -> Option<u64> {
        if !self.Nodes().OwnsNode(node) {
            return None;
        }
        node.DOMNodeId()
    }
    fn Frame(&self) -> &crate::editing_unit::frame_selection::PageFrameSelection {
        &self.dispatcher.frame_selection
    }
    fn Fault(&self, leaf: &'static str) {
        self.error.borrow_mut().get_or_insert(leaf);
    }
    pub(crate) fn Finish(&self) -> Result<(), &'static str> {
        self.error.borrow_mut().take().map_or(Ok(()), Err)
    }
    fn Native(&self, query: NQ) -> Option<NV> {
        match self.Frame().CompositionText(Q::NonLocatedGeometry(query)) {
            Some(V::NonLocatedGeometry(value)) => Some(value),
            _ => {
                self.Fault("EventHandler native context-menu geometry");
                None
            }
        }
    }
    fn Coordinates(&self) -> Option<NativeContextMenuFrameCoordinates> {
        let value = self
            .dispatcher
            .units.event_handling.mouse_frame_geometry
            .borrow()
            .as_ref()
            .and_then(|f| f.NonLocatedContextMenuCoordinates());
        if value.is_none() {
            self.Fault("ChromeClient context-menu frame coordinates");
        }
        value
    }
    fn MenuSelection(
        &self,
    ) -> (
        NonLocatedSelectionFlags,
        Option<NonLocatedCaret>,
        Option<NonLocatedCaret>,
        Option<u64>,
    ) {
        if let Some(value) = self.menu_selection.get() {
            return value;
        }
        let value = match self.Native(NQ::Selection(self.Frame().Current())) {
            Some(NV::Selection {
                flags,
                start,
                end,
                anchor,
            }) => (flags, start, end, anchor),
            _ => (
                NonLocatedSelectionFlags {
                    is_range: false,
                    has_editable_root: false,
                    is_caret: false,
                },
                None,
                None,
                None,
            ),
        };
        self.menu_selection.set(Some(value));
        value
    }
    fn SelectionFocus(&self) -> bool {
        let Some(settings) = self.geometry.InteractionTextSettings() else {
            self.Fault("Selection Settings");
            return false;
        };
        self.Frame().PrepareEditing();
        matches!(
            self.Frame().CompositionText(Q::MouseSelectionGeometry {
                query: MQ::SelectionFocus {
                    selection: self.Frame().Current(),
                    focused: self.dispatcher.units.state.borrow().focused_node_id
                },
                ui_locale: settings.ui_locale
            }),
            Some(V::MouseSelectionGeometry(MV::Boolean(true)))
        )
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
        self.ShowNonLocatedContextMenu(
            &handler,
            &*turn,
            match kind {
                SelectionContextMenu::Touch => MenuSourceType::kTouch,
                SelectionContextMenu::AdjustSelectionReset => MenuSourceType::kAdjustSelectionReset,
            },
        )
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
impl<'frame> PageMouseSelectionServicesOwner<'_, '_, 'frame> {
    /// EventHandler::ShowNonLocatedContextMenu (event_handler.cc:2226-2382)
    /// with this owner as its placement source; failures of the source's
    /// leaves end the call.
    pub(crate) fn ShowNonLocatedContextMenu(
        &self,
        handler: &crate::core::input::event_handler::EventHandler,
        turn: &dyn crate::core::input::event_handler::EventHandlerTurn<'frame>,
        source_type: MenuSourceType,
    ) -> Result<(), &'static str> {
        self.menu_selection.set(None);
        handler.ShowNonLocatedContextMenu(turn, None, source_type, self);
        self.Finish()
    }
}
impl NonLocatedContextMenuSource for PageMouseSelectionServicesOwner<'_, '_, '_> {
    fn HasDocument(&self) -> bool {
        self.Frame().IsAvailable()
    }
    fn FocusedElement(&self) -> Option<NodeRef> {
        self.Nodes()
            .NodeForId(self.dispatcher.units.state.borrow().focused_node_id?)
    }
    fn SelectionFlags(&self) -> NonLocatedSelectionFlags {
        self.MenuSelection().0
    }
    fn SelectionHasFocus(&self) -> bool {
        self.SelectionFocus()
    }
    fn SelectionStartCaret(&self) -> Option<NonLocatedCaret> {
        self.MenuSelection().1
    }
    fn SelectionEndCaret(&self) -> Option<NonLocatedCaret> {
        self.MenuSelection().2
    }
    fn EnclosingAnchorAtSelectionStart(&self) -> Option<NodeRef> {
        self.Nodes().NodeForId(self.MenuSelection().3?)
    }
    fn ElementVisibleBoundsInLocalRoot(&self, element: &NodeRef) -> gfx::Rect {
        let Some(id) = self.NodeId(element) else {
            return Default::default();
        };
        match self.Native(NQ::ElementVisibleBounds(id)) {
            Some(NV::Rect(rect)) => rect,
            _ => Default::default(),
        }
    }
    fn ElementOutlineRectsInWidget(&self, element: &NodeRef) -> Vec<gfx::Rect> {
        let Some(id) = self.NodeId(element) else {
            return vec![];
        };
        let Some(NV::Rects(rects)) = self.Native(NQ::ElementOutlineRectsInRootFrame(id)) else {
            return vec![];
        };
        let Some(coords) = self.Coordinates() else {
            return vec![];
        };
        let frame = self.dispatcher.units.event_handling.mouse_frame_geometry.borrow();
        rects
            .into_iter()
            .filter_map(
                |r| match frame.as_ref().and_then(|f| f.NonLocatedRectToRootFrame(r)) {
                    Some(r) => Some(coords.FrameRectToWidget(r)),
                    None => {
                        self.Fault("FrameView outline ConvertToRootFrame");
                        None
                    }
                },
            )
            .collect()
    }
    fn ConvertRectFromRootFrame(&self, rect: gfx::Rect) -> gfx::Rect {
        self.dispatcher
            .units.event_handling.mouse_frame_geometry
            .borrow()
            .as_ref()
            .and_then(|f| f.NonLocatedRectFromRootFrame(rect))
            .unwrap_or_else(|| {
                self.Fault("FrameView ConvertFromRootFrame");
                Default::default()
            })
    }
    fn ConvertPointToRootFrame(&self, point: gfx::Point) -> gfx::Point {
        self.dispatcher
            .units.event_handling.mouse_frame_geometry
            .borrow()
            .as_ref()
            .and_then(|f| f.NonLocatedPointToRootFrame(point))
            .unwrap_or_else(|| {
                self.Fault("FrameView ConvertToRootFrame");
                Default::default()
            })
    }
    fn RootFrameToViewport(&self, rect: gfx::Rect) -> gfx::Rect {
        self.Coordinates()
            .map_or_else(Default::default, |c| c.RootFrameToViewport(rect))
    }
    fn ViewportToRootFrame(&self, rect: gfx::Rect) -> gfx::Rect {
        self.Coordinates()
            .map_or_else(Default::default, |c| c.ViewportToRootFrame(rect))
    }
    fn VisualViewportSize(&self) -> gfx::Size {
        self.Coordinates()
            .map_or_else(Default::default, |c| c.VisualViewportSize())
    }
    fn VisualViewportScrollOffset(&self) -> gfx::PointF {
        self.Coordinates()
            .map_or_else(Default::default, |c| c.VisualViewportScrollOffset())
    }
    fn SetPointerCursor(&self) {
        self.Frame().SetPointerCursor();
    }
    fn RootFramePointToScreenDIPs(&self, point: gfx::Point) -> gfx::Point {
        self.Coordinates()
            .map_or_else(Default::default, |c| c.RootFramePointToScreenDIPs(point))
    }
    fn ShowContextMenuOnMouseUp(&self) -> bool {
        self.owners
            .frame_view
            .settings
            .get()
            .show_context_menu_on_mouse_up
    }
    fn Now(&self) -> TimeTicks {
        self.dispatcher.units.event_dispatch.clock.Now()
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
