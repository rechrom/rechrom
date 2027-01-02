//! Browser wire format. Each node borrows its original sample. Children
//! stream directly to the serializer without a parallel report tree.
use super::MemoryReport;
use memory_allocator::{CapturedHeap, MemoryStats};
use serde::{Serialize, Serializer};

#[derive(Serialize)]
#[serde(rename = "MemoryReport", rename_all = "camelCase")]
pub struct MemoryReportView<'a> {
    pub heap: Option<HeapView<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub captured_heap: Option<CaptureView<'a>>,
    pub platform: &'a platform::memory::MemoryInfo,
}

impl MemoryReport {
    pub fn view(&self) -> MemoryReportView<'_> {
        MemoryReportView {
            heap: self.heap.as_ref().map(HeapView),
            captured_heap: self.captured_heap.as_ref().map(CaptureView),
            platform: &self.platform,
        }
    }
}

impl Serialize for MemoryReport {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.view().serialize(serializer)
    }
}

pub struct HeapView<'a>(&'a MemoryStats);

impl Serialize for HeapView<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let node = self.0;
        let mut stats =
            serializer.serialize_struct("MemoryStats", 6 + usize::from(node.title.is_some()))?;
        stats.serialize_field("id", &node.id)?;
        stats.serialize_field("name", &node.name)?;
        if node.title.is_some() {
            stats.serialize_field("title", &node.title)?;
        } else {
            stats.skip_field("title")?;
        }
        stats.serialize_field("liveBytes", &node.live_bytes)?;
        stats.serialize_field("peakBytes", &node.peak_bytes)?;
        stats.serialize_field("directBytes", &node.direct_bytes)?;
        stats.serialize_field("children", &Children(&node.children))?;
        stats.end()
    }
}

struct Children<'a>(&'a [MemoryStats]);

impl Serialize for Children<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(HeapView))
    }
}

pub struct CaptureView<'a>(&'a CapturedHeap);

impl Serialize for CaptureView<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut heap = serializer.serialize_struct("CapturedHeap", 3)?;
        heap.serialize_field("liveBytes", &self.0.live_bytes)?;
        heap.serialize_field("peakBytes", &self.0.peak_bytes)?;
        heap.serialize_field("otherBytes", &self.0.other_bytes)?;
        heap.end()
    }
}
