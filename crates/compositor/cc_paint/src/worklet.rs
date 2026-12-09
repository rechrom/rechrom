//! Native immutable Paint worklet input/value ownership. The external input
//! supplies actual property keys and repaint semantics; cc owns the record map.
use compositor_values::input_types::ElementId;
use compositor_values::color4f::Color4f;
use std::sync::Arc;
// Source: cc/paint/paint_worklet_input.h:24-28,43-63;
// cc/paint/paint_worklet_input.cc:40-61. Rust's sum type enforces exactly one
// native/custom discriminator; Custom sorts before Native, then by name/id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NativePropertyType {
    kBackgroundColor,
    kClipPath,
    kInvalid,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WorkletPropertyKey {
    Custom(String, ElementId),
    Property(NativePropertyType, ElementId),
}
// Source: cc/paint/paint_worklet_input.h:65-80; .cc:64-85.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorkletPropertyValue {
    pub float_value: Option<f32>,
    pub color_value: Option<Color4f>,
}
impl compositor_animation::paint_worklet::PropertyValue for WorkletPropertyValue {
    fn has_value(&self) -> bool {
        self.float_value.is_some() || self.color_value.is_some()
    }
    fn reset(&mut self) {
        self.float_value = None;
        self.color_value = None;
    }
}
/// The actual external PaintWorkletInput allocation. No Page, tree or callback
/// to a compositor owner can be retained by this immutable value capability.
// Kept: cc::PaintWorkletInput virtual (Blink paint worklet inputs subclass it), no impl translated yet
pub trait CpuPaintWorkletInput: Send + Sync {
    fn WorkletId(&self) -> u64;
    fn GetPropertyKeys(&self) -> &[WorkletPropertyKey];
    fn ValueChangeShouldCauseRepaint(
        &self,
        previous: &WorkletPropertyValue,
        next: &WorkletPropertyValue,
    ) -> bool;
}
#[derive(Clone)]
pub struct CpuWorkletInput(pub Arc<dyn CpuPaintWorkletInput>);
impl CpuWorkletInput {
    // Source: cc/paint/paint_worklet_input.h:78-81.
    pub fn ValueChangeShouldCauseRepaint(
        &self,
        previous: &WorkletPropertyValue,
        next: &WorkletPropertyValue,
    ) -> bool {
        self.0.ValueChangeShouldCauseRepaint(previous, next)
    }
}
impl compositor_animation::paint_worklet::PaintWorkletInput<WorkletPropertyKey> for CpuWorkletInput {
    fn WorkletId(&self) -> u64 {
        self.0.WorkletId()
    }
    fn GetPropertyKeys(&self) -> &[WorkletPropertyKey] {
        self.0.GetPropertyKeys()
    }
}
pub type CpuPaintWorkletInputs = Vec<(
    Arc<CpuWorkletInput>,
    super::image_metadata::PaintImageId,
)>;
/// Source trace/object lifetime values are actual externally created RAII
/// allocations. Their destruction is the native event endpoint, not a stored
/// callback into a compositor owner.
/// (TRACE_EVENT scopes and object-lifetime trace events): only their drop
/// is observed.
pub type ObjectTracker = Box<dyn std::any::Any + Send + Sync>;
pub type PaintTraceScope = Box<dyn std::any::Any>;

/// Source dependency: cc/paint/paint_worklet_input.h:101-106.
/// The native flat_map's key is the actual scoped_refptr allocation identity.
/// This directly owned sorted vector is the same flat storage, not a projection
/// or lookup service. Its values preserve optional<PaintRecord> ownership.
pub struct PaintWorkletRecordMap<I, R> {
    entries: Vec<(Arc<I>, (crate::image_metadata::PaintImageId, Option<R>))>,
}
impl<I, R> Default for PaintWorkletRecordMap<I, R> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}
impl<I, R: Clone> Clone for PaintWorkletRecordMap<I, R> {
    fn clone(&self) -> Self {
        Self {
            entries: self.entries.clone(),
        }
    }
}
impl<I, R> PaintWorkletRecordMap<I, R> {
    fn find(&self, input: &Arc<I>) -> Result<usize, usize> {
        let identity = Arc::as_ptr(input) as usize;
        self.entries
            .binary_search_by_key(&identity, |(key, _)| Arc::as_ptr(key) as usize)
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    /// The native flat_map::size field query, without visiting/copying entries.
    pub fn input_at(&self, index: usize) -> &Arc<I> {
        &self.entries[index].0
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn contains_key(&self, input: &Arc<I>) -> bool {
        self.find(input).is_ok()
    }
    pub fn get(&self, input: &Arc<I>) -> Option<&(crate::image_metadata::PaintImageId, Option<R>)> {
        self.find(input).ok().map(|index| &self.entries[index].1)
    }
    pub fn value_mut_or_default(&mut self, input: &Arc<I>) -> &mut (crate::image_metadata::PaintImageId, Option<R>) {
        let index = match self.find(input) {
            Ok(index) => index,
            Err(index) => {
                // Native operator[] value-initializes pair<ImageId, optional<Record>>.
                self.entries
                    .insert(index, (Arc::clone(input), (crate::image_metadata::PaintImageId(0), None)));
                index
            }
        };
        &mut self.entries[index].1
    }
    pub fn insert(&mut self, input: Arc<I>, value: (crate::image_metadata::PaintImageId, Option<R>)) {
        match self.find(&input) {
            Ok(index) => self.entries[index].1 = value,
            Err(index) => self.entries.insert(index, (input, value)),
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = (&Arc<I>, &(crate::image_metadata::PaintImageId, Option<R>))> {
        self.entries.iter().map(|(input, value)| (input, value))
    }
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&Arc<I>, &mut (crate::image_metadata::PaintImageId, Option<R>))> {
        self.entries
            .iter_mut()
            .map(|(input, value)| (&*input, value))
    }
    pub fn swap(&mut self, other: &mut Self) {
        std::mem::swap(self, other);
    }
}
