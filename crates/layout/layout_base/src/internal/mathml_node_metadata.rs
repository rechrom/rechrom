// cpp: layoutng_mathml/mathml_node_metadata.h:113-115
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathScriptType {
    kSub = 0,
    kSuper = 1,
    kSubSup = 2,
    kMultiscripts = 3,
    kUnder = 4,
    kOver = 5,
    kUnderOver = 6,
}

impl MathScriptType {
    // Blink core/mathml/mathml_scripts_element.cc:9-28.
    pub fn FromTag(tag: &str) -> Option<Self> {
        Some(match tag {
            "msub" => Self::kSub,
            "msup" => Self::kSuper,
            "msubsup" => Self::kSubSup,
            "mmultiscripts" => Self::kMultiscripts,
            "munder" => Self::kUnder,
            "mover" => Self::kOver,
            "munderover" => Self::kUnderOver,
            _ => return None,
        })
    }

    pub fn IsUnderOver(self) -> bool {
        matches!(self, Self::kUnder | Self::kOver | Self::kUnderOver)
    }
}
