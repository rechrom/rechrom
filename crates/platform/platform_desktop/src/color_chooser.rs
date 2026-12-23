#[cfg(windows)]
pub(crate) use platform_windows::color_chooser::choose_color;

#[cfg(not(windows))]
pub(crate) fn choose_color(_initial: u32, _suggestions: &[(u32, String)]) -> Option<u32> {
    // NSColorPanel and Linux color dialogs are not implemented yet.
    None
}
