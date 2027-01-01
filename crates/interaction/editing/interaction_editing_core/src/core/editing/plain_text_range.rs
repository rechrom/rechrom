//! UTF-16 offsets used by text iteration, frame editing and composition.
//! Blink input_method_controller.cc:563-598 and typing_command.cc:402-448.
#[derive(Clone, Copy, Debug)]
pub struct PlainTextRange {
    pub start: i32,
    pub end: i32,
}
impl PlainTextRange {
    pub fn len(self) -> i32 {
        self.end - self.start
    }
}
