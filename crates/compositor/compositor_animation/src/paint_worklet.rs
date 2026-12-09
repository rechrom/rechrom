//! Paint worklet property values remain owned by the existing paint package.
// Kept: cc::PaintWorkletInput::PropertyValue lives in cc/paint above this root, impl in cc_paint
pub trait PropertyValue: Default + Clone {
    fn reset(&mut self);
    fn has_value(&self) -> bool;
}
// Kept: cc::PaintWorkletInput lives in cc/paint above this root, impl in cc_paint
pub trait PaintWorkletInput<K> {
    fn GetPropertyKeys(&self) -> &[K];
    fn WorkletId(&self) -> u64;
}
