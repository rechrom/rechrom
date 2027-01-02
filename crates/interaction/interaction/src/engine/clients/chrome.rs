use super::*;

impl ChromeClient for RoutedClients {
    fn SetTouchAction(&self, frame: u64, action: foundation::TouchAction) {
        self.EmitTo(frame, HostMutation::SetTouchAction(action));
    }
    fn StartDragging(&self, frame: u64, request: SystemDragRequest) -> SystemDragSupport {
        let mut result = SystemDragSupport::Unsupported;
        self.EmitTo(frame, HostMutation::StartDragging(request, &mut result));
        result
    }
    fn CanTakeFocus(&self, direction: FocusType) -> bool {
        self.chrome.CanTakeFocus(direction)
    }
    fn TakeFocus(&self, direction: FocusType) {
        self.Emit(HostMutation::TakeFocus(direction));
    }
    fn CurrentKeyboardModifiers(&self) -> Result<NativeKeyboardModifiers, &'static str> {
        self.chrome.CurrentKeyboardModifiers()
    }
    fn ClipboardAccessPolicy(&self, frame: u64) -> ClipboardAccessPolicy {
        self.chrome.ClipboardAccessPolicy(frame)
    }
    fn ReadClipboard(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError> {
        self.chrome.ReadClipboard()
    }
    fn WriteClipboard(
        &self,
        snapshot: &PrimaryClipboardSnapshot,
    ) -> Result<(), ClipboardHostError> {
        let mut result = Err(ClipboardHostError::Unavailable);
        self.Emit(HostMutation::WriteClipboard(snapshot, &mut result));
        result
    }
    fn ReadPrimarySelection(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError> {
        self.chrome.ReadPrimarySelection()
    }
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]> {
        self.chrome.MultipleOptionsSelectedText(count)
    }
    fn HasExistingAXObjectCache(&self) -> bool {
        self.chrome.HasExistingAXObjectCache()
    }
    fn PluginSupportsKeyboardFocus(&self, owner: dom::Node) -> Option<bool> {
        self.chrome.PluginSupportsKeyboardFocus(owner)
    }
    fn EnumerateDroppedDirectory(
        &self,
        frame: u64,
        target: u64,
        directory: Arc<fileapi::File>,
    ) -> bool {
        let mut result = false;
        self.EmitTo(
            frame,
            HostMutation::EnumerateDroppedDirectory(target, directory, &mut result),
        );
        result
    }
    fn InteractionTextSettings(&self) -> Option<InteractionTextSettings> {
        self.chrome.InteractionTextSettings()
    }
    fn HasOpenedPopup(&self) -> bool {
        self.chrome.HasOpenedPopup()
    }
    fn OpenPopupMenu(&self, frame: u64, request: PopupMenuRequest) -> bool {
        let mut result = false;
        self.EmitTo(frame, HostMutation::OpenPopupMenu(request, &mut result));
        result
    }
    fn ClosePopupMenu(&self, frame: u64, document: u128, select: u64) {
        self.EmitTo(frame, HostMutation::ClosePopupMenu { document, select });
    }
    fn FileChooserOpened(
        &self,
        frame: u64,
        document: u128,
        input: u64,
        multiple: bool,
    ) -> FileChooserProbe {
        let mut result = FileChooserProbe::default();
        self.EmitTo(
            frame,
            HostMutation::FileChooserOpened {
                document,
                input,
                multiple,
                result: &mut result,
            },
        );
        result
    }
    fn OpenFileChooser(&self, frame: u64, request: FileChooserRequest) -> bool {
        let mut result = false;
        self.EmitTo(frame, HostMutation::OpenFileChooser(request, &mut result));
        result
    }
    fn OpenColorChooser(&self, frame: u64, request: ColorChooserRequest) -> bool {
        let mut result = false;
        self.EmitTo(frame, HostMutation::OpenColorChooser(request, &mut result));
        result
    }
}
