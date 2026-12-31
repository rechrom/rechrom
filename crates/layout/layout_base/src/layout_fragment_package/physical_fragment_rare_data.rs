use foundation::{
    AtomicString, GCedHeapVector, LayoutUnit, MakeGarbageCollected, Member, PhysicalOffset,
    PhysicalRect, Visitor,
};
use layout_geometry::geometry::box_strut::PhysicalBoxStrut;
use layout_geometry::geometry::logical_rect::LogicalRect;

use crate::box_fragment_builder::BoxFragmentBuilder;
use crate::internal::frame_set_layout_data::FrameSetLayoutData;
use crate::internal::gap::gap_geometry::GapGeometry;
use crate::internal::mathml_paint_info::MathMLPaintInfo;
use crate::internal::table_borders::TableBorders;
use crate::internal::table_fragment_data::{
    CollapsedTableBordersGeometry, GCedTableColumnGeometries,
};

// cpp: layoutng_fragment_tree/physical_fragment_rare_data.h:62-163
// One declaration supplies both the bit index and the typed payload. Rust
// owns the active variant, including its clone and drop. No uninitialized
// fields or independent union tags are exposed to callers.
macro_rules! rare_fields {
    ($($name:ident($payload:ty)),+ $(,)?) => {
        #[repr(u8)]
        #[derive(Clone, Copy)]
        pub(super) enum FieldId { $($name),+ }

        #[derive(Clone)]
        pub(super) enum RareField { $($name($payload)),+ }

        impl RareField {
            fn id(&self) -> FieldId {
                match self { $(Self::$name(_) => FieldId::$name),+ }
            }
        }

        impl PhysicalFragmentRareData {
            $(
                pub(super) fn $name(&self) -> Option<&$payload> {
                    match self.get(FieldId::$name) {
                        Some(RareField::$name(value)) => Some(value),
                        _ => None,
                    }
                }
            )+
        }
    };
}

rare_fields! {
    ScrollableOverflow(PhysicalRect),
    Borders(PhysicalBoxStrut),
    Scrollbar(PhysicalBoxStrut),
    Padding(PhysicalBoxStrut),
    InflowBounds(PhysicalRect),
    FrameSet(Box<FrameSetLayoutData>),
    TableGridRect(LogicalRect),
    TableCollapsedBordersGeometry(Box<CollapsedTableBordersGeometry>),
    TableCellColumnIndex(u32),
    TableSectionRows((u32, Vec<LayoutUnit>)),
    PageName(AtomicString),
    Margins(PhysicalBoxStrut),
    OffsetFromRootFragmentationContext(PhysicalOffset),
    // Keep traced members at the end so tracing skips all plain values.
    TableCollapsedBorders(Member<TableBorders>),
    TableColumnGeometries(Member<GCedTableColumnGeometries>),
    GapGeometry(Member<GapGeometry>),
    MathMLPaintInfo(Member<MathMLPaintInfo>),
    ReadingFlowNodes(Member<GCedHeapVector<dom_node::Node>>),
}

impl FieldId {
    const fn bit(self) -> u32 {
        1 << self as u8
    }
}

const _: () = assert!((FieldId::ReadingFlowNodes as u32) < u32::BITS);
const _: () = assert!(std::mem::size_of::<RareField>() <= if usize::BITS == 32 { 20 } else { 32 });

// cpp: layoutng_fragment_tree/physical_fragment_rare_data.h:40-57
// The mask maps a field to its rank in a dense, ordered vector. GC edges
// live in the same sparse allocation as geometry, only when present.
pub struct PhysicalFragmentRareData {
    fields: Vec<RareField>,
    mask: u32,
}

impl PhysicalFragmentRareData {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            fields: Vec::with_capacity(capacity),
            mask: 0,
        }
    }

    // cpp: layoutng_fragment_tree/physical_fragment_rare_data.cc:17-89
    pub(super) fn from_builder(
        scrollable_overflow: Option<PhysicalRect>,
        borders: Option<&PhysicalBoxStrut>,
        scrollbar: Option<&PhysicalBoxStrut>,
        padding: Option<&PhysicalBoxStrut>,
        inflow_bounds: Option<PhysicalRect>,
        builder: &mut BoxFragmentBuilder,
    ) -> Option<Self> {
        let capacity = scrollable_overflow.is_some() as usize
            + borders.is_some() as usize
            + scrollbar.is_some() as usize
            + padding.is_some() as usize
            + inflow_bounds.is_some() as usize
            + builder.frame_set_layout_data_.is_some() as usize
            + builder.table_grid_rect_.is_some() as usize
            + builder.table_collapsed_borders_geometry_.is_some() as usize
            + builder.table_cell_column_index_.is_some() as usize
            + (!builder.table_section_row_offsets_.is_empty()) as usize
            + (!builder.page_name_.IsNull()) as usize
            + (!builder.table_collapsed_borders_.is_null()) as usize
            + (!builder.table_column_geometries_.is_empty()) as usize
            + (!builder.gap_geometry_.is_null()) as usize
            + (!builder.mathml_paint_info_.is_null()) as usize
            + (!builder.reading_flow_nodes_.is_empty()) as usize;
        if capacity == 0 {
            return None;
        }
        // Container layout can add margins after construction. A margin hint
        // alone does not allocate a record for a fragment with no fields.
        let mut result = Self::new(capacity + builder.Style().MayHaveMargin() as usize);
        if let Some(value) = scrollable_overflow {
            result.push(RareField::ScrollableOverflow(value));
        }
        if let Some(value) = borders {
            result.push(RareField::Borders(*value));
        }
        if let Some(value) = scrollbar {
            result.push(RareField::Scrollbar(*value));
        }
        if let Some(value) = padding {
            result.push(RareField::Padding(*value));
        }
        if let Some(value) = inflow_bounds {
            result.push(RareField::InflowBounds(value));
        }
        if let Some(value) = builder.frame_set_layout_data_.take() {
            result.push(RareField::FrameSet(value));
        }
        if let Some(value) = builder.table_grid_rect_ {
            result.push(RareField::TableGridRect(value));
        }
        if let Some(value) = builder.table_collapsed_borders_geometry_.take() {
            result.push(RareField::TableCollapsedBordersGeometry(value));
        }
        if let Some(value) = builder.table_cell_column_index_ {
            result.push(RareField::TableCellColumnIndex(value));
        }
        if !builder.table_section_row_offsets_.is_empty() {
            result.push(RareField::TableSectionRows((
                builder.table_section_start_row_index_,
                std::mem::take(&mut builder.table_section_row_offsets_),
            )));
        }
        if !builder.page_name_.IsNull() {
            result.push(RareField::PageName(builder.page_name_.clone()));
        }
        if !builder.table_collapsed_borders_.is_null() {
            result.push(RareField::TableCollapsedBorders(Member::from_ptr(
                builder.table_collapsed_borders_.cast_mut(),
            )));
        }
        if !builder.table_column_geometries_.is_empty() {
            let columns = std::mem::take(&mut builder.table_column_geometries_).into();
            result.push(RareField::TableColumnGeometries(Member::from_ptr(
                MakeGarbageCollected(columns),
            )));
        }
        if !builder.gap_geometry_.is_null() {
            result.push(RareField::GapGeometry(Member::from_ptr(
                builder.gap_geometry_.cast_mut(),
            )));
        }
        if !builder.mathml_paint_info_.is_null() {
            result.push(RareField::MathMLPaintInfo(Member::from_ptr(
                builder.mathml_paint_info_.cast_mut(),
            )));
        }
        if !builder.reading_flow_nodes_.is_empty() {
            let nodes: Vec<_> = std::mem::take(&mut builder.reading_flow_nodes_).into();
            result.push(RareField::ReadingFlowNodes(Member::from_ptr(
                MakeGarbageCollected(nodes.into()),
            )));
        }
        debug_assert_eq!(result.fields.len(), capacity);
        Some(result)
    }

    // cpp: layoutng_fragment_tree/physical_fragment_rare_data.cc:101-130
    // The source copy constructor leaves MathML paint info and reading flow
    // unset. Copy the sorted prefix once, preserving owned box/vector semantics.
    pub(super) fn copy_from(other: &Self) -> Self {
        let mask = other.mask & (FieldId::MathMLPaintInfo.bit() - 1);
        Self {
            fields: other.fields[..mask.count_ones() as usize].to_vec(),
            mask,
        }
    }

    pub fn Trace(&self, visitor: &mut Visitor) {
        let plain = FieldId::TableCollapsedBorders.bit() - 1;
        if self.mask & !plain == 0 {
            return;
        }
        for field in &self.fields[(self.mask & plain).count_ones() as usize..] {
            match field {
                RareField::TableCollapsedBorders(value) => visitor.Trace(value),
                RareField::TableColumnGeometries(value) => visitor.Trace(value),
                RareField::GapGeometry(value) => visitor.Trace(value),
                RareField::MathMLPaintInfo(value) => visitor.Trace(value),
                RareField::ReadingFlowNodes(value) => visitor.Trace(value),
                _ => unreachable!("non-member in the traced suffix"),
            }
        }
    }

    fn push(&mut self, field: RareField) {
        let bit = field.id().bit();
        debug_assert!(self.mask < bit);
        self.fields.push(field);
        self.mask |= bit;
    }

    pub(super) fn has(&self, id: FieldId) -> bool {
        self.mask & id.bit() != 0
    }

    fn rank(&self, id: FieldId) -> usize {
        (self.mask & (id.bit() - 1)).count_ones() as usize
    }

    fn get(&self, id: FieldId) -> Option<&RareField> {
        self.has(id).then(|| &self.fields[self.rank(id)])
    }

    pub(super) fn set(&mut self, field: RareField) {
        let id = field.id();
        let index = self.rank(id);
        if self.has(id) {
            self.fields[index] = field;
        } else {
            self.fields.insert(index, field);
            self.mask |= id.bit();
        }
    }

    pub(super) fn remove(&mut self, id: FieldId) {
        debug_assert!(self.has(id));
        self.fields.remove(self.rank(id));
        self.mask &= !id.bit();
    }
}
