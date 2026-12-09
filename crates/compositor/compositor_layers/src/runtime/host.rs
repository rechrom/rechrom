//! Host-owned external value/capability bindings. No tree, layer, pool or Page
//! is captured in these service objects; canonical owners consume them live.
use layerize_commit::geometry::TracedValue;
use layerize_commit::property_types::TracedValueJSON;
use layerize_commit::property_types::PropertyTrace;
use compositor_input::input_types::ElementId;
use crate::cc::layers::layer_impl::context::LayerImplTraceValue;
use crate::cc::layers::layer_impl::layer_tree_host_impl::HostTraceValue;
/// The trace allocation every LayerImpl / LayerTreeHostImpl AsValueInto writes
/// (base::trace_event::TracedValueJSON). It cannot query or retain any
/// compositor owner.
// Source: components/viz/common/traced_value.cc:12-52.
pub struct TraceValue {
    value: TracedValueJSON,
}
impl TraceValue {
    pub fn new() -> Self {
        Self {
            value: TracedValueJSON::default(),
        }
    }
}
impl Default for TraceValue {
    fn default() -> Self {
        Self::new()
    }
}
impl TracedValue for TraceValue {
    fn BeginDictionary(&mut self, name: &str) {
        self.value.BeginDictionary(name)
    }
    fn EndDictionary(&mut self) {
        self.value.EndDictionary()
    }
    fn BeginArray(&mut self, name: &str) {
        self.value.BeginArray(name)
    }
    fn EndArray(&mut self) {
        self.value.EndArray()
    }
    fn SetDouble(&mut self, name: &str, value: f64) {
        self.value.SetDouble(name, value)
    }
    fn SetInteger(&mut self, name: &str, value: i32) {
        self.value.SetInteger(name, value)
    }
    fn AppendDouble(&mut self, value: f64) {
        self.value.AppendDouble(value)
    }
    fn AppendInteger(&mut self, value: i32) {
        self.value.AppendInteger(value)
    }
}
impl compositor_tree::property_types::PropertyTrace for TraceValue {
    fn BeginDictionaryUnnamed(&mut self) {
        self.value.BeginDictionaryUnnamed()
    }
    fn SetBoolean(&mut self, name: &str, value: bool) {
        self.value.SetBoolean(name, value)
    }
    fn SetString(&mut self, name: &str, value: &str) {
        self.value.SetString(name, value)
    }
    fn AppendString(&mut self, value: &str) {
        self.value.AppendString(value)
    }
}
impl compositor_tile::tile_priority::TilePriorityTrace for TraceValue {
    fn SetTileString(&mut self, name: &str, value: &str) {
        self.value.SetString(name, value)
    }
}
impl LayerImplTraceValue for TraceValue {
    fn MakeDictIntoImplicitSnapshotWithCategory(
        &mut self,
        category: &str,
        base_type: &str,
        layer_type: &str,
        stable_id: i32,
    ) {
        use compositor_tree::property_types::PropertyTrace;
        // Source: components/viz/common/traced_value.cc:35-52.
        self.SetString("cat", category);
        self.SetString("base_type", base_type);
        self.SetString("id", &format!("{layer_type}/0x{:x}", stable_id as u32));
    }
    fn ElementIdInto(&mut self, element: ElementId) {
        layerize_commit::property_types::AddElementIdToTracedValue(element, self)
    }
    fn ToFormattedJSON(&self) -> String {
        self.value.ToFormattedJSON()
    }
}
impl HostTraceValue for TraceValue {
    fn ToFormattedJSON(&self) -> String {
        self.value.ToFormattedJSON()
    }
}
