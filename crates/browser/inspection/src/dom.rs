/// The window coalesces motion. Only the session may issue document
/// commands, and a press or cancellation always wins over the next move.
#[derive(Clone, Copy)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub enum Pick {
    Hover(f64, f64),
    Select(f64, f64),
    Leave,
    Cancel,
}
#[derive(Default)]
pub struct Picker(std::sync::Mutex<Option<Pick>>);
impl Picker {
    pub fn input(&self, input: Pick) {
        let mut slot = self.0.lock().unwrap();
        if !matches!(*slot, Some(Pick::Select(..) | Pick::Cancel)) {
            *slot = Some(input);
        }
    }
    pub fn take(&self) -> Option<Pick> {
        self.0.lock().unwrap().take()
    }
}

/// The embedder paints this non-interactive quad in browser chrome.
#[derive(Clone, Copy)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct Highlight {
    pub quad: [f32; 8],
    pub rgba: [u8; 4],
}
#[derive(Clone)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub enum Edit {
    Attribute(String, Option<String>),
    Text(String),
    OuterHtml(String),
    Remove,
}

/// Node kinds shared by live inspection and serialized document snapshots.
#[derive(Clone, Copy)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub enum Kind {
    Element,
    Text,
    Comment,
    Document,
    DocumentType,
    Fragment,
    ProcessingInstruction,
}

/// Encode the alternating qualified name and value list used by DOM.Node.
pub fn attributes<'a, T: From<String>>(attributes: impl Iterator<Item = (&'a str, &'a str, &'a str)>) -> Vec<T> {
    let mut values = Vec::with_capacity(attributes.size_hint().0 * 2);
    for (prefix, name, value) in attributes {
        let name = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}:{name}")
        };
        values.push(name.into());
        values.push(value.to_owned().into());
    }
    values
}
