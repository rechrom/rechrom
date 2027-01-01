//! LayoutView root-block and paginated-layout queries.
//!
//! Page objects are block-flow objects and pagination is entered from the root
//! block algorithm. Keeping these entry points here prevents paged-layout work
//! from being attributed to the generic LayoutView record.

use super::*;
use crate::internal::pagination_utils::{
    GetPageArea, GetPageBorderBox, GetPageDescriptionFromLayout, PrintPageDescription,
    StitchedPageContentRect,
};
use crate::physical_box_fragment::PhysicalBoxFragment;
use crate::physical_fragment::BoxType;

impl LayoutView {
    // cpp: layoutng/internal/layout_view_layout.cc:107-111
    pub fn RootBox(&self) -> &LayoutBox {
        self.CheckIsNotDestroyed();
        let child = DynamicTo::<LayoutBox>(self.FirstChild());
        if child.is_null() {
            unsafe { &*(self as *const LayoutView as *const LayoutBox) }
        } else {
            unsafe { &*child }
        }
    }

    // cpp: layoutng/internal/layout_view_layout.cc:223-226
    pub fn IsFragmentationContextRoot(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.DocumentLayoutFacts().print_page_area.is_some()
    }

    // cpp: layoutng/internal/layout_view_layout.cc:228-231
    pub fn ShouldUsePaginatedLayout(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.DocumentLayoutFacts().print_page_area.is_some()
    }

    // Blink core/layout/pagination_state.cc:22-40. The view traces and
    // destroys detached page boxes separately from the DOM layout tree.
    pub fn CreateAnonymousPageLayoutObject(
        &mut self,
        style: &ComputedStyle,
    ) -> *mut LayoutBlockFlow {
        // Margin boxes are created after the attached tree's font pass.
        // Bind their computed font with the active document resolver before
        // SetPseudoElementStyle passes it to the generated text children.
        let style = if style.IsPageMarginBox() {
            let bound = crate::internal::boundary::layout_boundary::rebind_font(style);
            unsafe { &*bound }
        } else {
            style
        };
        let block = LayoutBlockFlow::CreateAnonymous(self, style);
        unsafe { &mut *block }.SetIsDetachedNonDomRoot(true);
        self.anonymous_page_objects_
            .push(Member::from_ptr(block.cast()));
        block
    }

    // Blink core/layout/pagination_utils.cc:338-358. A screen root's
    // ordinary children must never be exposed as a list of printed pages.
    fn PageContainers(&self) -> &[crate::physical_fragment_link::PhysicalFragmentLink] {
        if !self.ShouldUsePaginatedLayout() || self.PhysicalFragmentCount() == 0 {
            return &[];
        }
        debug_assert_eq!(self.PhysicalFragmentCount(), 1);
        let root = unsafe { &*self.GetPhysicalFragment(0) };
        if !root.IsPaginatedRoot() {
            return &[];
        }
        root.Children()
    }

    pub fn PageCount(&self) -> usize {
        self.PageContainers().len()
    }

    fn PageContainerAtIndex(&self, index: usize) -> Option<&PhysicalBoxFragment> {
        let link = self.PageContainers().get(index)?;
        if link.GetBoxType() != BoxType::kPageContainer {
            return None;
        }
        // Page containers are box fragments retained by this view's root.
        unsafe { link.get().cast::<PhysicalBoxFragment>().as_ref() }
    }

    pub(crate) fn GetPageDescription(&self, index: usize) -> Option<PrintPageDescription> {
        self.PageContainerAtIndex(index)
            .map(GetPageDescriptionFromLayout)
    }

    // Blink core/layout/layout_view.cc:784-801. Read the actual name
    // propagated from the first in-flow content of this page.
    pub fn NamedPageAtIndex(&self, page_index: usize) -> AtomicString {
        self.PageContainerAtIndex(page_index)
            .map(|page| page.PropagatedPageName())
            .unwrap_or_default()
    }

    // Blink core/layout/pagination_utils.cc:360-368,397-454. The caller
    // already has the page index, so use it to find the previous token.
    pub fn StitchedPageContentRect(&self, index: usize) -> Option<PhysicalRect> {
        let area = |n| {
            self.PageContainerAtIndex(n)
                .map(|page| GetPageArea(GetPageBorderBox(page)))
        };
        let page = area(index)?;
        if index == 0 {
            return Some(page.LocalRect());
        }
        let previous = area(index - 1)?.GetBreakToken();
        Some(StitchedPageContentRect(page, area(0)?, previous))
    }
}
