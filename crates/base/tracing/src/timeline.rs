//! Chrome trace-event arguments shared by the engine probes. The event sink
//! stays in base. No protocol session or browser object is retained here.
pub use serde_json::{json, Value};
use std::{cell::Cell, time::Instant};

pub const TIMELINE: &str = "devtools.timeline";
pub const DETAIL: &str = "disabled-by-default-devtools.timeline";
pub const FRAMES: &str = "disabled-by-default-devtools.timeline.frame";

// LocalFrame identity is distinct from a compositor BeginFrame sequence.
#[derive(Default, Clone, Copy)]
pub struct Frame {
    pub id: u64,
    pub root: u64,
}
thread_local! {
    static FRAME: Cell<Frame> = const { Cell::new(Frame {id:0,root:0}) };
}
pub struct FrameScope(Frame, std::marker::PhantomData<std::rc::Rc<()>>);
pub fn enter(id: u64, root: u64) -> FrameScope {
    FrameScope(FRAME.replace(Frame { id, root }), std::marker::PhantomData)
}
impl Drop for FrameScope {
    fn drop(&mut self) {
        FRAME.set(self.0);
    }
}
pub fn frame() -> Frame {
    FRAME.get()
}
impl Frame {
    pub fn data(self) -> Value {
        let main = self.id == self.root;
        json!({"frame":self.id.to_string(),"page":self.root.to_string(),
            "isMainFrame":main,"isOutermostMainFrame":main})
    }
}

#[inline]
pub fn instant(category: &'static str, name: &'static str, args: &dyn Fn() -> Value) {
    instant_at(category, name, None, args)
}
#[inline]
pub fn instant_at(
    category: &'static str,
    name: &'static str,
    at: Option<Instant>,
    args: &dyn Fn() -> Value,
) {
    if super::enabled() {
        super::emit(category, name, at, None, &[], Some(args));
    }
}
/// Convert a producer timestamp inside an event payload callback. Use the
/// attached trace clock, not the process or a CDP session's time origin.
pub fn timestamp_seconds(at: Instant) -> Option<f64> {
    super::LOCAL.with(|local| {
        let local = local.borrow();
        let recording = local.session.as_ref()?;
        Some(super::timestamp(recording, at) as f64 / 1e9)
    })
}

#[inline]
pub fn span(category: &'static str, name: &'static str, args: &dyn Fn() -> Value) -> super::Span {
    let mut span = super::span(category, name);
    span.set_args(args);
    span
}
pub fn mark(name: &'static str) {
    instant(TIMELINE, name, &|| json!({"data":frame().data()}));
}
pub fn evaluate(url: &str) -> super::Span {
    span(
        TIMELINE,
        "EvaluateScript",
        &|| json!({"data":{"frame":frame().id.to_string(),"url":url}}),
    )
}
pub fn page_span(name: &'static str) -> super::Span {
    span(TIMELINE, name, &|| json!({"data":frame().data()}))
}
pub fn callback(name: &'static str, key: &'static str, id: u64) -> super::Span {
    span(
        TIMELINE,
        name,
        &|| json!({"data":{(key):id,"frame":frame().id.to_string()}}),
    )
}
pub fn animation(name: &'static str, id: u64) {
    instant(
        TIMELINE,
        name,
        &|| json!({"data":{"id":id,"frame":frame().id.to_string()}}),
    );
}
pub fn task() -> super::Span {
    span(DETAIL, "RunTask", &|| json!({}))
}

pub fn navigation_id(frame: u64, start: Instant) -> String {
    format!("{}-{}", frame, super::instant_id(start))
}

thread_local! {
    static STYLE_COUNT: Cell<u64> = const { Cell::new(0) };
    static PAINT: Cell<Option<bool>> = const { Cell::new(None) };
}
#[inline]
pub fn style_resolved() {
    if super::enabled() {
        STYLE_COUNT.set(STYLE_COUNT.get().wrapping_add(1));
    }
}
pub fn style_count() -> u64 {
    STYLE_COUNT.get()
}

pub struct PaintScope(Option<bool>, #[allow(dead_code)] super::Span);
impl Drop for PaintScope {
    fn drop(&mut self) {
        PAINT.set(self.0);
    }
}
pub fn paint(
    repaint: bool,
    content: bool,
    expanded: bool,
    args: &dyn Fn() -> Value,
) -> Option<PaintScope> {
    let parent = PAINT.get();
    if let Some(parent_repaint) = parent {
        if !content || !repaint || (parent_repaint && !expanded) {
            return None;
        }
    }
    let trace = span(TIMELINE, "Paint", args);
    if !trace.is_recording() {
        return None;
    }
    PAINT.set(Some(repaint));
    Some(PaintScope(parent, trace))
}

// DocumentLoader invokes URLLoader synchronously, including on nested frames.
thread_local! { static NAVIGATION: Cell<Option<Instant>> = const { Cell::new(None) }; }
pub fn with_navigation<T>(start: Option<Instant>, run: impl FnOnce() -> T) -> T {
    struct Reset(Option<Instant>);
    impl Drop for Reset {
        fn drop(&mut self) {
            NAVIGATION.set(self.0);
        }
    }
    let _reset = Reset(NAVIGATION.replace(start));
    run()
}
pub fn navigation_start() -> Option<Instant> {
    NAVIGATION.get()
}

/// Retrospective async endpoints must share an id even across CDP batches.
pub fn async_interval(name: &'static str, start: Instant, end: Instant, args: &dyn Fn() -> Value) {
    if start <= end {
        super::emit(TIMELINE, name, Some(start), Some(end), &[], Some(args));
    }
}
