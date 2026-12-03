// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// Source select_type.cc:728-759.
// The menu-list popup's picker policies, read by the select's keyboard and
// type-ahead transaction over the live DOM select. The popup host lifecycle
// (native PopupMenu, popover picker, option mutation observer) is not
// connected yet.

pub struct MenuListPopup;
impl MenuListPopup {
    // Source select_type.cc:728-741. A missing computed picker style uses
    // the scalar cache produced before display:none discarded that style.
    pub fn IsAppearanceBasePickerWithFacts(
        host_base: bool,
        computed_support: Option<bool>,
        cached_base: bool,
    ) -> bool {
        host_base && computed_support.unwrap_or(cached_base)
    }
    // Source select_type.cc:744-759. Share the source pure policy with the
    // borrowed TypeAhead transaction, without constructing a popup host.
    pub fn PickerIsPopoverWithFacts(base_picker: bool, multiple: bool, android: bool) -> bool {
        base_picker || multiple && !android
    }
}
