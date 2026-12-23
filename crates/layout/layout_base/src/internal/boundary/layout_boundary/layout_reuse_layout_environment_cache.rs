//! Reusable source font environment and per-pass resolver binding.
//!
//! A base module (child of `internal::boundary::layout_boundary`). Snapshot
//! admission, cache transfer and resolver lifetime use base types, while the
//! `layout_reuse.FontEnvironment` span (`crate::layout_reuse::trace`) and the
//! `layout_reuse_layout_environment_cache` module name keep trace and
//! sampling ownership with reuse.

#![allow(non_snake_case)]

use super::*;

// cpp: layoutng/internal/boundary/layout_boundary.cc:76-111
pub(crate) struct ReusableLayoutEnvironment {
    snapshot: FrameLayoutState,
    // The source cache is shared with its root but only one layout pass uses
    // its mutable resolver at a time, as in the source shared_ptr boundary.
    fonts: UnsafeCell<Box<dyn FontResolver>>,
    font_binding_revision: u64,
}

impl ReusableLayoutEnvironment {
    fn new(input: &FrameLayoutState, resolver: Box<dyn FontResolver>) -> Self {
        Self {
            snapshot: FrameLayoutState {
                available_size: input.available_size,
                fragmentainer_block_size: input.fragmentainer_block_size,
                compatibility_mode: input.compatibility_mode,
                printing: input.printing,
                should_print_backgrounds: input.should_print_backgrounds,
                vertical_scroll_enforced: input.vertical_scroll_enforced,
                fullscreen_element_blocks_layout_view_scroll: input
                    .fullscreen_element_blocks_layout_view_scroll,
                scrollbar_theme: input.scrollbar_theme,
                minimum_font_physical_size: input.minimum_font_physical_size,
                device_pixel_ratio: input.device_pixel_ratio,
                layout_zoom_factor: input.layout_zoom_factor,
                canvas_draw_element_enabled: input.canvas_draw_element_enabled,
                prefer_non_composited_scrolling_enabled: input
                    .prefer_non_composited_scrolling_enabled,
                viewport: input.viewport,
                control_theme: input.control_theme,
                theme: input.theme,
                raster_inducing_scroll: input.raster_inducing_scroll,
                hyphenation: input.hyphenation.clone(),
                phrase_break: input.phrase_break.clone(),
                font_backend_factory: input.font_backend_factory.clone(),
                font_engine: input.font_engine.clone(),
                fonts: input.fonts.clone(),
                font_queries: input.font_queries.clone(),
                ..FrameLayoutState::default()
            },
            fonts: UnsafeCell::new(resolver),
            font_binding_revision: input
                .font_queries
                .as_ref()
                .map_or(0, font_engine::system::FontQueryCollector::BindingRevision),
        }
    }

    fn Eligible(_space: &FrameLayoutState) -> bool {
        // Images and host callbacks have their own per-pass scopes; only fonts are cached.
        true
    }

    #[inline(never)]
    fn Matches(&self, space: &FrameLayoutState) -> bool {
        fn same_provider<T: ?Sized>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
            match (a, b) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        }
        Self::Eligible(space)
            && self.font_binding_revision
                == space
                    .font_queries
                    .as_ref()
                    .map_or(0, font_engine::system::FontQueryCollector::BindingRevision)
            && same_provider(&self.snapshot.hyphenation, &space.hyphenation)
            && same_provider(&self.snapshot.phrase_break, &space.phrase_break)
            // Width/height change constraints and line breaking, not the
            // OpenType faces or resolved font requests cached here. Styles
            // computed from viewport units/media queries retain their normal
            // per-node font binding invalidation in the resident tree.
            && self.snapshot.fragmentainer_block_size == space.fragmentainer_block_size
            && self.snapshot.compatibility_mode == space.compatibility_mode
            && self.snapshot.printing == space.printing
            && self.snapshot.should_print_backgrounds == space.should_print_backgrounds
            && self.snapshot.vertical_scroll_enforced == space.vertical_scroll_enforced
            && self.snapshot.fullscreen_element_blocks_layout_view_scroll
                == space.fullscreen_element_blocks_layout_view_scroll
            && self.snapshot.scrollbar_theme == space.scrollbar_theme
            && self.snapshot.minimum_font_physical_size == space.minimum_font_physical_size
            && self.snapshot.device_pixel_ratio == space.device_pixel_ratio
            && self.snapshot.layout_zoom_factor == space.layout_zoom_factor
            && self.snapshot.canvas_draw_element_enabled == space.canvas_draw_element_enabled
            && self.snapshot.prefer_non_composited_scrolling_enabled == space.prefer_non_composited_scrolling_enabled
            && self.snapshot.control_theme == space.control_theme
            && self.snapshot.theme == space.theme
            && self.snapshot.raster_inducing_scroll == space.raster_inducing_scroll
            && match (
                &self.snapshot.font_backend_factory,
                &space.font_backend_factory,
            ) {
                (Some(left), Some(right)) => Arc::ptr_eq(left, right),
                (None, None) => true,
                _ => false,
            }
            && match (&self.snapshot.font_engine, &space.font_engine) {
                (Some(left), Some(right)) => left.ptr_eq(right),
                (None, None) => true,
                _ => false,
            }
            && match (&self.snapshot.font_queries, &space.font_queries) {
                (Some(left), Some(right)) => left.ptr_eq(right),
                (None, None) => true,
                _ => false,
            }
            && self.snapshot.fonts == space.fonts
    }
}

// cpp: layoutng/internal/boundary/layout_boundary.cc:2463-2494
pub(super) struct FontBinding {
    cache: Option<Arc<ReusableLayoutEnvironment>>,
    transient: Option<Box<dyn FontResolver>>,
    scope: Option<FontResolverScope<'static>>,
    pub(super) reused: bool,
}

impl FontBinding {
    #[inline(never)]
    pub(super) fn new(root: &mut LayoutObject, space: &FrameLayoutState) -> Self {
        let mut trace = crate::layout_reuse::trace::font_environment_span();
        let previous = root.AttachmentMut().reusable_layout_environment.take();
        let mut cache = None;
        let mut transient: Option<Box<dyn FontResolver>> = None;
        let mut reused = false;
        if let Some(previous) = previous {
            if previous.Matches(space) {
                cache = Some(previous);
                // Provider identity is part of Matches(). As in Blink, a
                // stable layout input cannot silently change its shaping
                // semantics between lifecycle updates; hosts publish a new
                // provider (or another explicit layout mutation) when those
                // semantics change. Rebinding every node merely because a
                // stable provider exists turns every otherwise clean pass into
                // a full-font layout and defeats LayoutNG's result cache.
                reused = true;
            }
        }
        if cache.is_none() {
            let eligible = ReusableLayoutEnvironment::Eligible(space);
            let resolver = EngineFontResolver(space);
            if eligible {
                cache = Some(Arc::new(ReusableLayoutEnvironment::new(space, resolver)));
            } else {
                transient = Some(resolver);
            }
        }
        let resolver: *mut dyn FontResolver = if let Some(cache) = cache.as_ref() {
            // SAFETY: the layout environment owns this active pass; its scope
            // is dropped before the cache or root may release the resolver.
            unsafe { (&mut *cache.fonts.get()).as_mut() }
        } else {
            transient
                .as_mut()
                .expect("transient font resolver")
                .as_mut()
        };
        let scope = Some(unsafe { FontResolverScope::new_from_raw(resolver) });
        trace.set("reused", reused as u8 as f64);
        trace.set("cached", cache.is_some() as u8 as f64);
        Self {
            cache,
            transient,
            scope,
            reused,
        }
    }

    pub(super) fn Commit(&mut self, root: &mut LayoutObject) {
        if let Some(cache) = self.cache.take() {
            root.AttachmentMut().reusable_layout_environment = Some(cache);
        }
    }
}

impl Drop for FontBinding {
    fn drop(&mut self) {
        // The TLS pointer must be restored before either resolver is released.
        self.scope.take();
    }
}
