//! Fragment-owned caret geometry contract.

// The caret shape is a plain paint-style value owned by `paint_input_types`.
// The rest of caret_rect.h (InlineCaretPosition, LocalCaretRect and the
// caret-rect functions) has no definition in the supplied source tree.
pub use paint_input_types::CaretShape;
