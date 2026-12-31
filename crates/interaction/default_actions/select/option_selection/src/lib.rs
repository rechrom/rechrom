//! Customizable select option activation and keyboard navigation.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! core/html/forms/html_option_element.cc:685-697,716-896 and option_list.cc:183-239.
#![allow(non_snake_case)]

use gfx::PointF;

pub enum OptionEvent<'a> {
    Click,
    MouseDown,
    MouseUp((f32, f32)),
    KeyDown { key: &'a str, shift: bool },
}

pub enum OptionScroll {
    IfNeeded,
    Start,
    End,
}

// Kept: the owning select supplies live DOM, viewport and focus operations.
pub trait IOptionSelectionOwner {
    fn ChooseOption(&self, option: u64) -> bool;
    fn HidePopup(&self);
    fn PickerPress(&self) -> Option<(f32, f32)>;
    fn ClearPickerPress(&self);
    fn IsInDialogMode(&self) -> bool;
    fn BlockKeys(&self) -> (&'static str, &'static str);
    fn IsFocusable(&self, option: u64) -> bool;
    fn Focus(&self, option: u64);
    fn IsVisibleInViewport(&self, option: u64) -> bool;
    fn ScrollOption(&self, option: u64, alignment: OptionScroll);
}

pub struct OptionSelectionInput<'a> {
    pub select: u64,
    pub option: u64,
    pub options: &'a [u64],
    pub in_page: bool,
    pub owner: &'a dyn IOptionSelectionOwner,
}

// Kept: HTMLOptionElement::DefaultEventHandlerInternal, injected by select_control.
pub trait IOptionSelectionEngine {
    fn HandleEvent(&self, input: &OptionSelectionInput<'_>, event: OptionEvent<'_>) -> bool;
}

pub struct OptionSelectionEngine;

impl IOptionSelectionEngine for OptionSelectionEngine {
    fn HandleEvent(&self, input: &OptionSelectionInput<'_>, event: OptionEvent<'_>) -> bool {
        let owner = input.owner;
        match event {
            OptionEvent::Click if input.in_page => owner.ChooseOption(input.option),
            OptionEvent::MouseDown if !input.in_page => {
                owner.ClearPickerPress();
                false
            }
            OptionEvent::MouseUp(location) if !input.in_page => {
                // html_option_element.h:179. Releasing the opening press over
                // an option leaves the picker open unless the pointer moved.
                const POPUP_MENU_DRAG_EPSILON: f32 = 5.0;
                let moved = owner.PickerPress().is_none_or(|(x, y)| {
                    !PointF::new(x, y).IsWithinDistance(
                        &PointF::new(location.0, location.1),
                        POPUP_MENU_DRAG_EPSILON,
                    )
                });
                let handled = moved && owner.ChooseOption(input.option);
                owner.ClearPickerPress();
                handled
            }
            OptionEvent::KeyDown { key: "Tab", .. }
                if !input.in_page && !owner.IsInDialogMode() =>
            {
                owner.HidePopup();
                true
            }
            OptionEvent::KeyDown {
                key: " " | "Enter",
                shift: false,
            } => owner.ChooseOption(input.option),
            OptionEvent::KeyDown { key, shift: false } => Self::Navigate(input, key),
            _ => false,
        }
    }
}

impl OptionSelectionEngine {
    fn Navigate(input: &OptionSelectionInput<'_>, key: &str) -> bool {
        let options = input.options;
        let owner = input.owner;
        let forward = match key {
            "Home" | "ArrowDown" | "PageDown" => true,
            "End" | "ArrowUp" | "PageUp" => false,
            "ArrowLeft" | "ArrowRight" => {
                let (next, previous) = owner.BlockKeys();
                if key != next && key != previous {
                    return false;
                }
                key == next
            }
            _ => return false,
        };
        let mut index = match key {
            "Home" => 0,
            "End" => options.len(),
            _ => {
                let Some(current) = options.iter().position(|&id| id == input.option) else {
                    return false;
                };
                current + usize::from(forward)
            }
        };
        // Walk the borrowed option order. Optgroup labels and separators are
        // absent, unlike the native popup's list-index space.
        let mut candidates = std::iter::from_fn(|| {
            if !forward {
                index = index.checked_sub(1)?;
            }
            let id = *options.get(index)?;
            if forward {
                index += 1;
            }
            Some(id)
        })
        .filter(|&id| owner.IsFocusable(id));
        if matches!(key, "PageUp" | "PageDown") {
            Self::Page(input, forward, candidates);
        } else if let Some(target) = candidates.next() {
            owner.Focus(target);
        }
        true
    }

    fn Page(
        input: &OptionSelectionInput<'_>,
        forward: bool,
        candidates: impl Iterator<Item = u64>,
    ) {
        let owner = input.owner;
        let current = input.option;
        if !owner.IsVisibleInViewport(current) {
            owner.ScrollOption(current, OptionScroll::IfNeeded);
            return;
        }
        let mut candidates = candidates.peekable();
        if candidates
            .peek()
            .is_some_and(|&id| !owner.IsVisibleInViewport(id))
        {
            owner.ScrollOption(
                current,
                if forward {
                    OptionScroll::Start
                } else {
                    OptionScroll::End
                },
            );
        }
        let mut target = current;
        for id in candidates {
            if !owner.IsVisibleInViewport(id) {
                break;
            }
            target = id;
        }
        owner.Focus(target);
    }
}
