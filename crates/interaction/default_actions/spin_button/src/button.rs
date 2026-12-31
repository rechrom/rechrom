/*
 * Copyright (C) 2006, 2008, 2010 Apple Inc. All rights reserved.
 * Copyright (C) 2010 Google Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE COMPUTER, INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE COMPUTER, INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/spin_button_element.h:40-102
// Source: third_party/blink/renderer/core/html/forms/spin_button_element.cc:46-257
// Source: third_party/blink/renderer/core/scroll/scrollbar_theme.cc:279-285
// Source: third_party/blink/renderer/platform/timer.cc:140-166 (TimerBase::RunInternal)
//
// SpinButtonElement, the inner spin button TextFieldInputType appends to a
// steppable text field's decoration container (the real UA-shadow `div`
// `dom::Document::EnsureTextFieldSpinButton` creates). Its members live in
// the frame's SpinButtonState, keyed by the element's node id; this view
// is the element for one dispatch turn, as `HTMLInputElement` is.
//
// Gaps: PopupOpeningObserver (WillOpenPopup's ReleaseCapture) is not
// registered with the ChromeClient, DetachLayoutTree's
// ReleaseCapture(kEventDispatchDisallowed) does not run (Layout detaches
// without telling Interaction), and the accessibility event intent of the
// owner's steps is not carried. `up_down_state_` lives on the DOM element
// (dom::Document::SpinButtonUpDownStateIsUp), where
// ThemePainterDefault::PaintInnerSpinButton reads it through Layout.

use super::{SpinButtonInput, SpinButtonMouse, SpinButtonTimer};
use foundation::{LayoutUnit, PhysicalDirection, TextDirection, WritingDirectionMode, WritingMode};
use std::cell::RefCell;
use std::time::Duration;

// Source: spin_button_element.h:40-43.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpDownState {
    kDown,
    kUp,
}

/// State follows the live document, even when a frame reuses node IDs.
#[derive(Default)]
pub struct SpinButtonState(RefCell<DocumentButtons>);
#[derive(Default)]
struct DocumentButtons {
    document: Option<u128>,
    buttons: foundation::IdMap<u64, Button>,
    wheel: std::collections::HashSet<u64>,
}
impl SpinButtonInput<'_> {
    fn WithButtons<R>(&self, run: impl FnOnce(&mut DocumentButtons) -> R) -> R {
        let id = self.document.borrow().GetDocument().RootHandle().Identity();
        let mut buttons = self.state.0.borrow_mut();
        if buttons.document != Some(id) {
            *buttons = DocumentButtons {
                document: Some(id),
                ..Default::default()
            };
        }
        run(&mut buttons)
    }
    pub(super) fn RegisterWheel(&self, node: u64, register: bool) {
        let changed = self.WithButtons(|state| {
            if register {
                state.wheel.insert(node)
            } else {
                state.wheel.remove(&node)
            }
        });
        if changed {
            self.frame.UpdateBlockingWheelEventHandler(node, register);
        }
    }
}
/// SpinButtonElement's own members (spin_button_element.h:97-102), with
/// the constructor's initial values (spin_button_element.cc:46-56). The
/// owner (`spin_button_owner_`) is not stored: it is the input whose
/// TextFieldInputType constructed this element, while the element is still
/// its spin button ([`SpinButtonElement::SpinButtonOwner`]).
/// `up_down_state_` is the DOM element's (the theme painter reads it):
/// [`SpinButtonElement::GetUpDownState`].
#[derive(Debug)]
struct Button {
    capturing_: bool,
    // Recorded by StartRepeatingTimer; Blink reads it nowhere else either.
    #[allow(dead_code)]
    press_starting_state_: UpDownState,
    should_recalc_up_down_state_: bool,
    /// repeating_timer_: the pending firing on the Document's task runner.
    repeating_timer_: Option<SpinButtonTimer>,
}
impl Default for Button {
    fn default() -> Self {
        Self {
            capturing_: false,
            press_starting_state_: UpDownState::kDown,
            should_recalc_up_down_state_: false,
            repeating_timer_: None,
        }
    }
}

/// ScrollbarTheme::InitialAutoscrollTimerDelay / AutoscrollTimerDelay of
/// the Page's theme (scrollbar_theme.cc:279-285: cc's
/// kInitialAutoscrollTimerDelay, 250 ms, and 1 / kAutoscrollMultiplier
/// seconds, 50 ms); ScrollbarThemeMac overrides both with its NSDefaults
/// values (scrollbar_theme_mac.mm, `ScrollbarThemeSettings`).
fn InitialAutoscrollTimerDelay(system_timing: bool) -> Duration {
    if system_timing {
        foundation::scrollbar_theme_settings::ScrollbarThemeSettings::MacInitialAutoscrollTimerDelay(
        )
    } else {
        Duration::from_millis(250)
    }
}
fn AutoscrollTimerDelay(system_timing: bool) -> Duration {
    if system_timing {
        foundation::scrollbar_theme_settings::ScrollbarThemeSettings::MacAutoscrollTimerDelay()
    } else {
        Duration::from_millis(50)
    }
}

pub(super) struct SpinButtonElement<'a> {
    input: &'a SpinButtonInput<'a>,
    node: u64,
}
impl<'a> SpinButtonElement<'a> {
    pub(super) fn new(input: &'a SpinButtonInput<'a>, node: u64) -> Self {
        Self { input, node }
    }
    fn State<R>(&self, run: impl FnOnce(&mut Button) -> R) -> R {
        self.input
            .WithButtons(|state| run(state.buttons.entry(self.node).or_default()))
    }
    /// GetUpDownState (spin_button_element.h:85): the element's
    /// `up_down_state_`, kDown for a node that is gone.
    fn GetUpDownState(&self) -> UpDownState {
        let up = self
            .input
            .Read(self.node, |document, index| {
                document.SpinButtonUpDownStateIsUp(index)
            })
            .unwrap_or(false);
        if up {
            UpDownState::kUp
        } else {
            UpDownState::kDown
        }
    }

    /// `up_down_state_ = state`, then, when it changed,
    /// `GetLayoutObject()->SetShouldDoFullPaintInvalidation()`
    /// (spin_button_element.cc:252-256): the theme paints the pressed or
    /// hovered half from this state (theme_painter_default.cc:733-736).
    fn SetUpDownState(&self, state: UpDownState) {
        let mut owner = self.input.document.borrow_mut();
        let changed = {
            let document = owner.GetDocumentMut();
            let Some(index) = document.FindNodeById(self.node) else {
                return;
            };
            document.SetSpinButtonUpDownStateIsUp(index, state == UpDownState::kUp)
        };
        if changed {
            owner.InvalidatePaintForNode(self.node);
        }
    }

    /// spin_button_owner_: the constructing input's TextFieldInputType
    /// while this element is still its spin button. DestroyShadowSubtree's
    /// RemoveSpinButtonOwner (text_field_input_type.cc:523-528) leaves a
    /// removed element without one.

    fn SpinButtonOwner(&self) -> Option<u64> {
        self.input
            .Read(self.node, |document, index| {
                let host = document.TextFieldSpinButtonHost(index)?;
                (document.TextFieldSpinButton(host) == Some(index))
                    .then(|| document.Node(host).Id())
            })
            .flatten()
    }
    /// Element::GetLayoutBox() with the box reads of
    /// CalculateUpDownStateByMouseLocation.
    fn LayoutBoxAt(&self, absolute: gfx::PointF) -> Option<(gfx::Point, foundation::PhysicalSize)> {
        self.input
            .frame
            .LayoutBoxLocalPointAndStitchedSize(self.node, absolute)
    }
    /// Element::GetLayoutBox() is not null.
    fn HasLayoutBox(&self) -> bool {
        // GetLayoutBox() survives a pending style/layout invalidation in
        // Blink. The resident box read needs a clean layout, which the
        // owner's focus (:focus restyles the spin button) takes away in the
        // middle of these handlers, so an attached spin button answers then.
        self.LayoutBoxAt(gfx::PointF::new(0.0, 0.0)).is_some() || self.SpinButtonOwner().is_some()
    }

    // Source: spin_button_element.cc:66-127. The HTMLDivElement::
    // DefaultEventHandler tail (`if (!event.DefaultHandled())`) is the
    // caller's: DefaultEventHandler::Handle continues with the Node
    // defaults of an unhandled event.

    pub(super) fn DefaultEventHandler(
        &self,
        kind: SpinButtonMouse,
        button: i16,
        absolute: gfx::PointF,
    ) -> bool {
        let has_box = self.HasLayoutBox();
        let responds = has_box && self.ShouldRespondToMouseEvents();
        browser_tracing::instant(
            "input",
            "SpinButton.DefaultEventHandler",
            &[
                ("mousedown", (kind == SpinButtonMouse::Down) as u8 as f64),
                ("button", button as f64),
                ("has_box", has_box as u8 as f64),
                ("responds", responds as u8 as f64),
                (
                    "up",
                    (self.GetUpDownState() == UpDownState::kUp) as u8 as f64,
                ),
            ],
        );
        if !has_box || !responds {
            return false;
        }
        // WebPointerProperties::Button::kLeft.
        if (kind == SpinButtonMouse::Down) && button == 0 {
            let box_before_focus = self.LayoutBoxAt(absolute);
            if let Some(owner) = self.SpinButtonOwner() {
                self.input.owner.FocusAndSelect(owner);
            }
            // `if (GetLayoutObject())` (spin_button_element.cc:86).
            if self.HasLayoutBox() {
                // A JavaScript event handler called in DoStepAction() below
                // might change the element state and we might need to
                // cancel the repeating timer by the state change. If we
                // started the timer after DoStepAction(), we would have no
                // chance to cancel the timer.
                self.StartRepeatingTimer();
                let recalc = self.State(|state| {
                    std::mem::replace(&mut state.should_recalc_up_down_state_, false)
                });
                if recalc {
                    match self.LayoutBoxAt(absolute).or(box_before_focus) {
                        Some(box_at) => self.CalculateUpDownStateFromBox(box_at),
                        None => {}
                    }
                }
                let up = self.GetUpDownState() == UpDownState::kUp;
                self.DoStepAction(if up { 1 } else { -1 });
            }
            // Check GetLayoutObject() again to make sure the element is not
            // removed by DoStepAction.
            if self.HasLayoutBox() && !self.State(|state| state.capturing_) {
                // frame->GetEventHandler().SetPointerCapture(kMouseId, this).
                // ChromeClient::RegisterPopupOpeningObserver is not connected.
                self.input.frame.SetMousePointerCapture(self.node);
                self.State(|state| state.capturing_ = true);
            }

            return true;
        } else if kind == SpinButtonMouse::Up && button == 0 {
            self.ReleaseCapture();
        } else if kind == SpinButtonMouse::Move {
            self.CalculateUpDownStateByMouseLocation(absolute);
        }
        false
    }

    // Source: spin_button_element.cc:133-151.
    pub(super) fn Focus(&self) {
        if self.HasLayoutBox() {
            self.State(|state| state.should_recalc_up_down_state_ = true);
        }
    }
    pub(super) fn Wheel(&self, delta: i32) -> bool {
        if !self.HasLayoutBox() {
            return false;
        }
        let Some(owner) = self.SpinButtonOwner() else {
            return false;
        };
        if !self.input.CanStep(owner) || !self.input.owner.IsFocused(owner) {
            return false;
        }
        self.DoStepAction(delta);
        true
    }
    // Source: spin_button_element.cc:167-175.
    fn DoStepAction(&self, amount: i32) {
        if let Some(owner) = self.SpinButtonOwner() {
            browser_tracing::instant(
                "input",
                "SpinButton.DoStepAction",
                &[("amount", amount as f64)],
            );

            if amount != 0 {
                self.input.owner.Step(owner, amount.signum());
            }
        }
    }
    // Source: spin_button_element.cc:177-190. The frame check
    // (`if (LocalFrame* frame = GetDocument().GetFrame())`) is the host's:
    // a frame without an EventHandler releases nothing.

    pub(super) fn ReleaseCapture(&self) {
        self.StopRepeatingTimer();
        if !self.State(|state| state.capturing_) {
            return;
        }
        self.input.frame.ReleaseMousePointerCapture(self.node);
        self.State(|state| state.capturing_ = false);
        if let Some(owner) = self.SpinButtonOwner() {
            self.input.owner.DispatchChange(owner);
        }
    }

    // Source: spin_button_element.cc:200-207. TimerBase::Start replaces a
    // pending firing.
    fn StartRepeatingTimer(&self) {
        let up_down_state = self.GetUpDownState();
        self.State(|state| state.press_starting_state_ = up_down_state);
        self.StopRepeatingTimer();
        self.PostRepeatingTimer(InitialAutoscrollTimerDelay(
            self.input.use_system_repeat_timing,
        ));
    }
    fn PostRepeatingTimer(&self, delay: Duration) {
        let task = self.input.frame.PostSpinTimer(self.node, delay);
        self.State(|state| state.repeating_timer_ = task);
    }

    // Source: spin_button_element.cc:209-211.
    fn StopRepeatingTimer(&self) {
        let Some(task) = self.State(|state| state.repeating_timer_.take()) else {
            return;
        };

        self.input.frame.CancelSpinTimer(task);
    }

    // Source: spin_button_element.cc:213-217.
    fn Step(&self, amount: i32) {
        if !self.ShouldRespondToMouseEvents() {
            return;
        }
        self.DoStepAction(amount);
    }

    // Source: spin_button_element.cc:219-221, as TimerBase::RunInternal
    // (timer.cc:140-166) runs it: a repeating timer schedules its next
    // firing at the repeat interval before Fired().

    pub(super) fn RepeatingTimerFired(&self, timer: SpinButtonTimer) {
        // A stale delivery cannot consume a newer press on the same button.
        if !self.State(|state| {
            state
                .repeating_timer_
                .take_if(|pending| *pending == timer)
                .is_some()
        }) {
            return;
        }
        if self.SpinButtonOwner().is_none() {
            return;
        }
        self.PostRepeatingTimer(AutoscrollTimerDelay(self.input.use_system_repeat_timing));
        let up = self.GetUpDownState() == UpDownState::kUp;
        self.Step(if up { 1 } else { -1 });
    }

    // Source: spin_button_element.cc:223-226.
    fn ShouldRespondToMouseEvents(&self) -> bool {
        self.SpinButtonOwner()
            .is_some_and(|owner| self.input.CanStep(owner))
    }

    // Source: spin_button_element.cc:228-257.
    fn CalculateUpDownStateByMouseLocation(&self, absolute: gfx::PointF) {
        let Some(box_at) = self.LayoutBoxAt(absolute) else {
            return;
        };
        self.CalculateUpDownStateFromBox(box_at);
    }
    /// CalculateUpDownStateByMouseLocation over a box read already made:
    /// the mousedown path reads the box before focusing the owner, because
    /// the resident box read needs a clean layout and the focus style
    /// invalidation takes it away. Blink reads the same, not yet updated,
    /// LayoutBox after the focus (spin_button_element.cc:84-95,229-241).
    fn CalculateUpDownStateFromBox(&self, box_at: (gfx::Point, foundation::PhysicalSize)) {
        let (local, size) = box_at;
        let writing_direction = self
            .input
            .Read(self.node, |document, index| {
                document
                    .ResolvedStyleFor(index)
                    .and_then(|style| style.ComputedStyle())
                    .map(|style| style.GetWritingDirection())
            })
            .flatten()
            .unwrap_or_else(|| {
                WritingDirectionMode::new(WritingMode::kHorizontalTb, TextDirection::kLtr)
            });
        let half_height = size.height / 2;
        let half_width = size.width / 2;
        let up_down_state = match writing_direction.LineOver() {
            PhysicalDirection::kUp => {
                if LayoutUnit::from_signed(local.y()) < half_height {
                    UpDownState::kUp
                } else {
                    UpDownState::kDown
                }
            }
            PhysicalDirection::kDown => {
                unreachable!("NOTREACHED: no writing mode has line-over down")
            }
            PhysicalDirection::kLeft => {
                if LayoutUnit::from_signed(local.x()) < half_width {
                    UpDownState::kUp
                } else {
                    UpDownState::kDown
                }
            }
            PhysicalDirection::kRight => {
                if LayoutUnit::from_signed(local.x()) < half_width {
                    UpDownState::kDown
                } else {
                    UpDownState::kUp
                }
            }
        };
        self.SetUpDownState(up_down_state);
    }
}
