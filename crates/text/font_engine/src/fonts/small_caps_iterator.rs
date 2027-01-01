// third_party/blink/renderer/platform/fonts/small_caps_iterator.h:20-38.
use super::utf16_text_iterator::UTF16TextIterator;
use icu_properties::{props::ChangesWhenUppercased, CodePointSetData};

// cpp: font_engine/fonts/small_caps_iterator.h:20-24
#[repr(i32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SmallCapsBehavior {
    kSmallCapsSameCase,
    kSmallCapsUppercaseNeeded,
    kSmallCapsInvalid,
}

// cpp: font_engine/fonts/small_caps_iterator.h:33-38
pub struct SmallCapsIterator<'a> {
    utf16_iterator_: UTF16TextIterator<'a>,
    next_u_char32_: i32,
    at_end_: bool,
    current_small_caps_behavior_: SmallCapsBehavior,
    previous_small_caps_behavior_: SmallCapsBehavior,
}

// cpp: third_party/blink/renderer/platform/fonts/small_caps_iterator.cc:12-49
impl<'a> SmallCapsIterator<'a> {
    pub fn new(units: &'a [u16]) -> Self {
        Self {
            utf16_iterator_: UTF16TextIterator::new(units),
            next_u_char32_: 0,
            at_end_: units.is_empty(),
            current_small_caps_behavior_: SmallCapsBehavior::kSmallCapsInvalid,
            previous_small_caps_behavior_: SmallCapsBehavior::kSmallCapsInvalid,
        }
    }
}

impl Iterator for SmallCapsIterator<'_> {
    type Item = (u32, SmallCapsBehavior);

    fn next(&mut self) -> Option<Self::Item> {
        use SmallCapsBehavior::*;
        if self.at_end_ {
            return None;
        }
        let changes = CodePointSetData::new::<ChangesWhenUppercased>();
        while self.utf16_iterator_.Consume(&mut self.next_u_char32_) {
            self.previous_small_caps_behavior_ = self.current_small_caps_behavior_;
            let scalar = self.next_u_char32_ as u32;
            // A nonzero combining class stays with the base character.
            if foundation::unicode::CombiningClass(scalar) == 0 {
                self.current_small_caps_behavior_ = if changes.contains32(scalar) {
                    kSmallCapsUppercaseNeeded
                } else {
                    kSmallCapsSameCase
                };
            }
            if self.previous_small_caps_behavior_ != self.current_small_caps_behavior_
                && self.previous_small_caps_behavior_ != kSmallCapsInvalid
            {
                return Some((
                    self.utf16_iterator_.Offset(),
                    self.previous_small_caps_behavior_,
                ));
            }
            self.utf16_iterator_.Advance();
        }
        self.at_end_ = true;
        Some((
            self.utf16_iterator_.Size(),
            self.current_small_caps_behavior_,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{SmallCapsBehavior::*, SmallCapsIterator};

    // small_caps_iterator_test.cc:55-117, with a supplementary lowercase letter.
    #[test]
    fn case_runs_use_utf16_limits() {
        assert_eq!(SmallCapsIterator::new(&[]).next(), None);
        let text: Vec<_> = "e\u{300}u\u{308}===աբգդԵԶԷԸほへと𐐨"
            .encode_utf16()
            .collect();
        assert_eq!(
            SmallCapsIterator::new(&text).collect::<Vec<_>>(),
            [
                (4, kSmallCapsUppercaseNeeded),
                (7, kSmallCapsSameCase),
                (11, kSmallCapsUppercaseNeeded),
                (18, kSmallCapsSameCase),
                (20, kSmallCapsUppercaseNeeded),
            ]
        );
    }
}
