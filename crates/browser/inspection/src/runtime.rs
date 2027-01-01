//! Document-local results. Native callers retain VM handles on the Page
//! sequence. The Web provider binds each handle to an opaque session ID.
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub enum Promise<V> {
    Other,
    Pending,
    Settled { value: V, rejected: bool },
}

#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub enum Evaluation<V> {
    Value(V),
    Exception {
        message: String,
        line: usize,
        column: usize,
        url: String,
        stack: String,
    },
}

#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct Property<V> {
    pub name: String,
    pub value: Option<V>,
    pub writable: bool,
    pub configurable: bool,
}

#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct Properties<I> {
    pub array_length: Option<u32>,
    pub entries: I,
}
