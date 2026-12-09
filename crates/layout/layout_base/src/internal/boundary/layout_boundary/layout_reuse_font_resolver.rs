//! Chromium font resolver construction owned by `layout_reuse`.
//!
//! Deferred, shared-engine, and newly-created engine paths all live beside
//! the reusable environment which controls their lifetime.

#![allow(non_snake_case)]

use super::*;

// cpp: layoutng/internal/boundary/layout_boundary.cc:541-559
struct DeferredFontResolver {
    font_: Persistent<Font>,
}

impl DeferredFontResolver {
    fn new() -> Self {
        Self {
            font_: Persistent::from_ptr(MakeGarbageCollected(Font::default())),
        }
    }
}

impl FontResolver for DeferredFontResolver {
    fn Resolve(&mut self, _request: &FontRequest<'_>) -> &mut Font {
        unsafe { &mut *self.font_.Get() }
    }

    fn FaceIndex(&self, _font_data: *const SimpleFontData) -> usize {
        unreachable!("DeferredFontResolver cannot select a face")
    }
}

impl font_engine::description::FontSelector for DeferredFontResolver {
    fn ResolveFont(&mut self, _request: &font_engine::description::FontRequest<'_>) -> &mut Font {
        unsafe { &mut *self.font_.Get() }
    }
}

#[inline(never)]
pub(super) fn EngineFontResolver(space: &FrameLayoutState) -> Box<dyn FontResolver> {
    if let Some(engine) = &space.font_engine {
        return Box::new(SharedEngineFontResolver(engine.clone()));
    }
    let metric_scale = space.device_pixel_ratio / space.layout_zoom_factor.max(f64::MIN_POSITIVE);
    let mut engine = font_engine::FontEngine::FromFacesWithDeviceScaleFactor(
        &space.fonts,
        space.font_backend_factory.clone(),
        metric_scale as f32,
    );
    engine
        .Apply(font_engine::mutation::FontMutation::BindQueryCollector(
            space.font_queries.clone(),
        ))
        .expect("binding the query collector cannot fail");
    Box::new(engine)
}

struct SharedEngineFontResolver(font_engine::FontEngineHandle);

impl FontResolver for SharedEngineFontResolver {
    #[inline(never)]
    fn Resolve(&mut self, request: &FontRequest<'_>) -> &mut Font {
        let engine = unsafe { self.0.get_mut_for_exclusive_scope() };
        font_engine::FontEngine::ResolveFont(
            engine,
            &font_engine::description::FontRequest {
                base_description: request.base_description,
                size: request.size,
                specified_size: request.specified_size,
                letter_spacing: request.letter_spacing,
                word_spacing: request.word_spacing,
                language: request.language,
                families: request.families,
                weight: request.weight,
                italic: request.italic,
                orientation: request.orientation,
                smoothing: request.smoothing,
            },
        )
    }

    fn FaceIndex(&self, font_data: *const SimpleFontData) -> usize {
        let engine = unsafe { self.0.get_mut_for_exclusive_scope() };
        engine.FaceIndex(font_data)
    }

    fn Variations(&self, font_data: *const SimpleFontData) -> &[FontVariation] {
        let engine = unsafe { self.0.get_mut_for_exclusive_scope() };
        engine.Variations(font_data)
    }
}

impl font_engine::description::FontSelector for SharedEngineFontResolver {
    #[inline(never)]
    fn ResolveFont(&mut self, request: &font_engine::description::FontRequest<'_>) -> &mut Font {
        let engine = unsafe { self.0.get_mut_for_exclusive_scope() };
        font_engine::FontEngine::ResolveFont(engine, request)
    }
}

// cpp: layoutng/internal/boundary/layout_boundary.cc:560-565
#[inline(never)]
pub(crate) fn ConstructionFontResolver(space: &FrameLayoutState) -> Box<dyn FontResolver> {
    if space.fonts.is_empty() && space.font_engine.is_none() {
        return Box::new(DeferredFontResolver::new());
    }
    EngineFontResolver(space)
}
