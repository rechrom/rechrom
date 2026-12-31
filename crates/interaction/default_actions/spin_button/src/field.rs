// Copyright (C) 2010 Google Inc. All rights reserved.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/text_field_input_type.cc:136-144,338-370,404-411,863-879,938-955.
use super::{SpinButtonElement, SpinButtonEvent, SpinButtonInput};
/// HandleKeydownEventForSpinButton physical-to-logical mapping, cc:342-351.
fn SpinButtonKeyDirections(
    direction: Option<foundation::WritingDirectionMode>,
) -> (&'static str, &'static str) {
    use foundation::{PhysicalToLogical, TextDirection, WritingDirectionMode, WritingMode};
    let direction = direction.unwrap_or_else(|| {
        WritingDirectionMode::new(WritingMode::kHorizontalTb, TextDirection::kLtr)
    });
    let keys = PhysicalToLogical::new(direction, "ArrowUp", "ArrowRight", "ArrowDown", "ArrowLeft");
    (keys.LineOver(), keys.LineUnder())
}

impl SpinButtonInput<'_> {
    fn Button(&self, owner: u64) -> Option<SpinButtonElement<'_>> {
        let spin = self
            .Read(owner, |d, i| {
                d.TextFieldSpinButton(i).map(|spin| d.Node(spin).Id())
            })
            .flatten()?;
        Some(SpinButtonElement::new(self, spin))
    }

    pub(super) fn HandleOwnerEvent(&self, owner: u64, event: SpinButtonEvent<'_>) -> bool {
        match event {
            SpinButtonEvent::Keydown { key, alt } => return self.Keydown(owner, key, alt),
            SpinButtonEvent::Wheel(delta) => {
                return self.Button(owner).is_some_and(|button| button.Wheel(delta))
            }
            SpinButtonEvent::Focus => {
                if let Some(button) = self.Button(owner) {
                    button.Focus();
                }
            }
            SpinButtonEvent::FocusIn => self.UpdateWheelEventRegistration(owner),
            SpinButtonEvent::Blur => {
                if let Some(button) = self.Button(owner) {
                    button.ReleaseCapture();
                }
                self.UpdateWheelEventRegistration(owner);
            }
        }
        false
    }
    // Source: text_field_input_type.cc:938-955.
    fn UpdateWheelEventRegistration(&self, owner: u64) {
        let register = self.Button(owner).is_some()
            && self
                .frame
                .LayoutBoxLocalPointAndStitchedSize(owner, gfx::PointF::new(0., 0.))
                .is_some()
            && self.CanStep(owner)
            && self.owner.IsFocused(owner);
        self.RegisterWheel(owner, register);
    }
    // Source: text_field_input_type.cc:338-361. Arrow keys also work
    // when the UA shadow button has no layout box.
    fn Keydown(&self, owner: u64, key: &str, alt: bool) -> bool {
        if !self.CanStep(owner) {
            return false;
        }
        let direction = self
            .Read(owner, |document, index| {
                document
                    .ResolvedStyleFor(index)
                    .and_then(|style| style.ComputedStyle())
                    .map(|style| style.GetWritingDirection())
            })
            .flatten();
        let (key_up, key_down) = SpinButtonKeyDirections(direction);

        let step = if key == key_up {
            1
        } else if key == key_down && !alt {
            -1
        } else {
            return false;
        };
        self.owner.Step(owner, step);
        self.owner.DispatchChange(owner);
        true
    }
}
