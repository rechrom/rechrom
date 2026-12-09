//! A fixture frame's Layout inputs without a Page: the host environment with
//! a FontCache bound, sent through the doors the Page's frames use
//! (`LayoutMutation::SetFrameEnvironment`, `LayoutMutation::SetLayoutSize`).
#![allow(dead_code, non_snake_case)]
use browser::PageHostEnvironment;
use layout::mutation::LayoutMutation;
use layout::values::FrameEnvironment;
use layout::LayoutEngine;
use std::cell::RefCell;
use std::sync::Arc;

thread_local! {
    /// The fixture thread's FontCaches, one per platform face catalog, so
    /// fixtures share one FontCache by identity as a Page's Document does.
    static FONT_CACHES: RefCell<Vec<(font_engine::description::FontFaceCatalog, font_engine::FontEngineHandle)>> =
        RefCell::new(Vec::new());
}

/// The fixture's FontCache over `host`'s platform faces.
pub fn FixtureFontEngine(host: &PageHostEnvironment) -> font_engine::FontEngineHandle {
    if let Some(engine) = host.environment.font_engine.clone() {
        return engine;
    }
    FONT_CACHES.with(|caches| {
        let mut caches = caches.borrow_mut();
        if let Some((_, engine)) = caches.iter().find(|(fonts, _)| fonts.ptr_eq(&host.fonts)) {
            return engine.clone();
        }
        let mut engine = font_engine::FontEngine::new(
            font_engine::mutation::FontContextVersion::default(),
            host.environment.font_backend_factory.clone(),
        );
        engine
            .Apply(font_engine::mutation::FontMutation::SetFaces(
                host.fonts.iter().cloned().collect(),
            ))
            .expect("fixture font catalog");
        let engine = font_engine::FontEngineHandle::new(engine);
        caches.push((host.fonts.clone(), engine.clone()));
        engine
    })
}

/// The fixture frame's environment with its FontCache bound.
pub fn FixtureFrameEnvironment(host: &PageHostEnvironment) -> Arc<FrameEnvironment> {
    Arc::new(FrameEnvironment {
        font_engine: Some(FixtureFontEngine(host)),
        ..host.environment.clone()
    })
}

/// The fixture frame's environment and LocalFrameView size reach `engine`.
pub fn ApplyFixtureEnvironment(
    engine: &mut LayoutEngine,
    document: &dom::Document,
    host: &PageHostEnvironment,
) {
    engine.Apply(
        document,
        LayoutMutation::SetFrameEnvironment(FixtureFrameEnvironment(host)),
    );
    engine.Apply(
        document,
        LayoutMutation::SetLayoutSize {
            available_size: host.layout_size,
            viewport: host.viewport,
        },
    );
}
