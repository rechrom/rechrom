//! Multicol algorithm data retained in a fragmentation break token.

use std::ops::Deref;

use foundation::{DowncastFrom, DynamicTo, LayoutUnit, Traceable, Visitor};
use layout_base::block_break_token::BlockBreakToken;
use layout_base::break_token_algorithm_data::{
    BreakTokenAlgorithmData, BreakTokenAlgorithmDataType, BreakTokenAlgorithmDataVirtual,
};

// cpp: layoutng/internal/multicol_break_token_data.h:12-21
#[repr(C)]
pub struct MulticolBreakTokenData {
    base: BreakTokenAlgorithmData,
    pub consumed_row_block_size: LayoutUnit,
}

#[allow(non_snake_case)]
impl MulticolBreakTokenData {
    // cpp: layoutng/internal/multicol_break_token_data.h:13-15
    pub fn new(consumed_row_block_size: LayoutUnit) -> Self {
        Self {
            base: BreakTokenAlgorithmData::new(BreakTokenAlgorithmDataType::kMulticolData),
            consumed_row_block_size,
        }
    }

    // column_layout_algorithm.cc:1927-1932. The container owns the
    // row data. Its child break token tracks progress inside a column.
    pub fn RowProgress(token: &BlockBreakToken) -> LayoutUnit {
        let data = DynamicTo::<Self>(token.TokenData());
        unsafe { data.as_ref() }
            .map(|d| d.consumed_row_block_size)
            .unwrap_or_default()
    }
}

const _: () = assert!(std::mem::offset_of!(MulticolBreakTokenData, base) == 0);

impl Traceable for MulticolBreakTokenData {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        BreakTokenAlgorithmDataVirtual::Trace(self, visitor);
    }
}

impl DowncastFrom<BreakTokenAlgorithmData> for MulticolBreakTokenData {
    // cpp: layoutng/internal/multicol_break_token_data.h:23-28
    fn AllowFrom(token_data: &BreakTokenAlgorithmData) -> bool {
        token_data.IsMulticolType()
    }
}

impl Deref for MulticolBreakTokenData {
    type Target = BreakTokenAlgorithmData;

    fn deref(&self) -> &Self::Target {
        &self.base
    }
}

impl BreakTokenAlgorithmDataVirtual for MulticolBreakTokenData {
    fn base(&self) -> &BreakTokenAlgorithmData {
        &self.base
    }
}
