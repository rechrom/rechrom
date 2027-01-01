//! Layout boundary input: the root constraint space and the per-pass font
//! resolver scope. LayoutObjects take the element's real ComputedStyle from
//! the LayoutTreeBuilder; no style is projected here.

#![allow(non_snake_case)]

use std::cell::Cell;
use std::marker::PhantomData;
use std::ptr::NonNull;

use foundation::{LayoutUnit, WritingDirectionMode};
use layout_geometry::geometry::logical_size::LogicalSize;
use layout_style::style::computed_style::ComputedStyle as StyleComputedStyle;

use crate::internal::constraint_space::ConstraintSpace as LayoutConstraintSpace;
use crate::internal::constraint_space_builder::ConstraintSpaceBuilder;
use crate::internal::layout_font_resolver::FontResolver;
use crate::internal::layout_input::FrameLayoutState;

// cpp: layoutng/internal/boundary/input.cc:49-51
#[derive(Debug)]
pub(crate) struct InvalidLayoutInput(String);

impl std::fmt::Display for InvalidLayoutInput {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for InvalidLayoutInput {}

fn Invalid(field: &str) -> ! {
    std::panic::panic_any(InvalidLayoutInput(format!("Invalid layout input: {field}")))
}

// cpp: layoutng/internal/boundary/input.cc:55-60
fn Number(value: f64, field: &str, nonnegative: bool) -> f64 {
    if !value.is_finite()
        || (nonnegative && value < 0.0)
        || value.abs() > LayoutUnit::Max().ToDouble()
    {
        Invalid(field);
    }
    value
}

// cpp: layoutng/internal/boundary/input.cc:28-31
thread_local! {
    static CURRENT_FONT_RESOLVER: Cell<Option<NonNull<dyn FontResolver>>> = Cell::new(None);
}

// cpp: layoutng/internal/boundary/input.h:25-37
pub struct FontResolverScope<'a> {
    previous_: Option<NonNull<dyn FontResolver>>,
    // The same resolver is the pass's Blink FontSelector, so that
    // Font(FontDescription, FontSelector*) resolves inside font_engine.
    // Declared after `previous_`; both slots restore LIFO independently.
    _selector_scope: font_engine::description::FontSelectorScope,
    resolver_lifetime_: PhantomData<&'a mut dyn FontResolver>,
}

fn InstallFontSelector(
    resolver: NonNull<dyn FontResolver>,
) -> font_engine::description::FontSelectorScope {
    let selector: NonNull<dyn font_engine::description::FontSelector> = resolver;
    // The caller's scope keeps the resolver alive and unmoved until this
    // selector scope drops with it.
    unsafe { font_engine::description::FontSelectorScope::new(selector) }
}

impl<'a> FontResolverScope<'a> {
    // cpp: layoutng/internal/boundary/input.cc:33-36
    pub fn new(resolver: &'a mut dyn FontResolver) -> Self {
        // The scope owns the borrow for its whole lifetime. The thread-local
        // slot cannot express that lifetime, so erase it only while the scope
        // is alive and restore the previous pointer on drop.
        let resolver = NonNull::from(resolver);
        let resolver = unsafe {
            std::mem::transmute::<NonNull<dyn FontResolver + 'a>, NonNull<dyn FontResolver>>(
                resolver,
            )
        };
        let previous_ = CURRENT_FONT_RESOLVER.with(|current| current.replace(Some(resolver)));
        Self {
            previous_,
            _selector_scope: InstallFontSelector(resolver),
            resolver_lifetime_: PhantomData,
        }
    }

    // Rust-only boundary helper: the standalone tree builder resolves fonts
    // through this same resolver while its TLS scope lives. The caller owns
    // the stable resolver allocation and drops this scope before it can drop
    // or move that allocation.
    pub(crate) unsafe fn new_from_raw(
        resolver: *mut dyn FontResolver,
    ) -> FontResolverScope<'static> {
        let resolver = NonNull::new(resolver).expect("source font resolver");
        let previous_ = CURRENT_FONT_RESOLVER.with(|current| current.replace(Some(resolver)));
        FontResolverScope {
            previous_,
            _selector_scope: InstallFontSelector(resolver),
            resolver_lifetime_: PhantomData,
        }
    }
}

impl Drop for FontResolverScope<'_> {
    // cpp: layoutng/internal/boundary/input.cc:38-41
    fn drop(&mut self) {
        CURRENT_FONT_RESOLVER.with(|current| {
            assert!(current.get().is_some(), "current_font_resolver");
            current.set(self.previous_);
        });
    }
}

// cpp: layoutng/internal/boundary/input.cc:43-46
pub fn CurrentFontResolver() -> *mut dyn FontResolver {
    CURRENT_FONT_RESOLVER.with(|current| current.get().expect("current_font_resolver").as_ptr())
}

// cpp: layoutng/internal/boundary/input.h:52-57
// cpp: layoutng/internal/boundary/input.cc:1591-1618
#[inline(never)]
pub fn PrepareConstraints(
    root_style: &StyleComputedStyle,
    space: &FrameLayoutState,
    contains_annotations: bool,
) -> LayoutConstraintSpace {
    let direction = WritingDirectionMode::new(root_style.GetWritingMode(), root_style.Direction());
    // cpp: web_frame_widget_impl.cc:2540-2568; local_frame_view.cc:1138-1146.
    // Chromium LayoutNG operates in LayoutZoomFactor coordinates. Device scale
    // is a separate raster input and must never enlarge the layout viewport.
    let layout_zoom = Number(space.layout_zoom_factor, "layout zoom", true);
    // Blink core/frame/local_frame_view.cc:3610-3653. Only a frame
    // explicitly paginated by the host uses the page area as its ICB.
    let page = space.print_page_area.filter(|_| space.printing);
    let size = page.unwrap_or(space.available_size);
    let dimension = |value, label| {
        let unit = LayoutUnit::from_f64(Number(value * layout_zoom, label, true));
        // page_border_box_layout_algorithm.cc:68-80. Round once, after zoom,
        // so the viewport and page fragments share the same integer edges.
        if page.is_some() { LayoutUnit::from_signed(unit.Ceil()) } else { unit }
    };
    let width = dimension(size.width, "available width");
    let height = dimension(size.height, "available height");
    let available = if direction.IsHorizontal() {
        LogicalSize::new(width, height)
    } else {
        LogicalSize::new(height, width)
    };
    let mut builder = ConstraintSpaceBuilder::new_without_parent_space(
        direction.GetWritingMode(),
        direction,
        true,
        true,
        false,
    );
    builder.SetAvailableSize(available);
    builder.SetPercentageResolutionSize(available);
    builder.SetIsFixedInlineSize(true);
    builder.SetIsFixedBlockSize(true);
    builder.SetContainsAnnotations(contains_annotations);
    builder.ToConstraintSpace()
}
