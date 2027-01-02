# Document animations

The Page hands its first document a live `Box<dyn IAnimationEngine>` through
`DocumentEngines::new(document, style, layout, animation)`. Page assembly and
the six public interface / implementation pairs are listed in the
[browser engine tree](../browser/README.md#page-engine-tree).
`browser::document_animation` exports the animation data and object views.

## Assembly

`animation/` and `css/` group packages. Each row below has a Cargo manifest
and a flat `src/` with a `lib.rs` entry point.

| Package | Supplied to | Responsibility | Other source files |
| --- | --- | --- | --- |
| `animation` | `DocumentEngines` | Order mutations and Window work, collect paint changes | `engine.rs`, `tests.rs` |
| `document_timeline` | `AnimationEngine` | Validate source sequence and time, map timelines, schedule service | `engine.rs` |
| `web_animations` | `AnimationEngine` | Window objects, timing, pending tasks, samples and notifications | `engine.rs`, `objects.rs`, `timing.rs`, `keyframes.rs` |
| `css/css_animation_update` | Style and `animation_data` | Typed animation lists, timelines, timing and property changes exchanged after recalc | `lib.rs` |
| `css/css_animations` | `AnimationEngine` | Retain CSS effects, sample document and scroll timelines, expose script and image views | `engine.rs`, `sampling.rs`, `scroll_timeline.rs`, `objects.rs`, `image.rs` |
| `css/transitions` | `CSSAnimationEngine` | Retain transitions, resolve starts, reverse, sample and cancel | `engine.rs` |
| `css/compositor_planning` | `CSSAnimationEngine` | Resolve curves and plan cc model installation, replacement and removal | `engine.rs`, `curves.rs` |
| `animation_data` | Shared | Update and result values, timeline contract, interpolation, paint batch | `effects.rs`, `timeline.rs`, `interpolation.rs`, `batch.rs` |
| `css/playback` | Shared | CSS animation and transition playback, promise state and mutable view | `state.rs` |

Style publishes `CSSAnimationUpdate` from the shared `css_animation_update`
package. The frame moves the result into the selected animation engine.
`animation_data` re-exports that type for the consumer and owns the runtime
samples and events. The update package depends only on CSSOM and values.

Only the direct parent selects a child. This example assembles a document
with CSS effects and no script service. An embedding can replace any of
the boxed instances.

```rust
use animation::embedder::*;

let css = CSSAnimationEngine::new(
    Box::new(CSSTransitionEngine::default()),
    Box::new(CompositorAnimationPlanningEngine::default()),
);
let engine = AnimationEngine::new(
    Box::new(AnimationTimelineEngine::default()),
    Some(Box::new(css)),
    None,
);
let child = engine.for_document();
assert!(!child.HasScriptAnimations());
```

`AnimationEngine::WithoutScript()` selects the compiled defaults and defers
script object creation until the Window calls `EnableScriptAnimations`.
`AnimationEngine::default()` also activates that selection. It replaces the
previous zero-argument `new()`. Import `IAnimationEngine` to call lifecycle
methods on the concrete root. Passing `None` to `new` omits the service
even after Window attachment. Build-time CSS and Web API capabilities
still bound which services can be installed.

## One document per clock

* The first frame moves the exact engine into its `DocumentEngines`.
  Navigation and child frames call `for_document` recursively on the
  selected instances. Each new document starts with a fresh sequence,
  time origin, paint batch, installation map and script queue.
* The selected document clock supplies both CSS and script time. The
  renderer task observer advances the task number before each command and
  each selected Window task, including that task's microtask checkpoint.
  Each clock can sample at most once per task outside a rendering update.
  Pending animation frame callbacks keep all Page clocks locked until the
  next update. See `animation_clock.cc:37-87`, `page_animator.cc:360-374`.
* Before the clean-style check, `engine.UpdateAnimationTimingIfNeeded(...)`
  samples changed document times. A script read of the clock alone does
  not mark effects as sampled. On-demand sampling leaves event conditions,
  pending starts, scroll snapshots and scheduled frame service untouched
  (`document_animations.cc:209-222`, `animation.cc:3269-3295`).
* Style sends the affected elements. The CSS base lends the same clock,
  script slot and paint batch to work in that update. Transitions keep
  their own records. The shared playback view mutates those records in
  place. CSS playback sends notifications through the document's selected
  Web Animations service. The Web API borrows the live objects for one
  operation through `RunScriptAnimations` or `RunCSSAnimationObjects`.
* Style resolves anonymous `scroll()` and `view()` attachments and named
  timelines, including the nearest matching `timeline-scope`. A named
  view uses the defining element as its subject. CSS animation registers
  each distinct source once. During the post-layout snapshot step the Page
  reads those sources from `ScrollTimelineSources`, queries each through
  Layout's scroll view and sends `AnimationMutation::UpdateScrollTimelines`.
  Layout resolves the scroller and physical axis. For a view it also
  supplies the cover offsets and crossing distances after accounting for
  insets, scroll padding and sticky constraints. Animation resolves named
  ranges from this geometry, normalizes timing and samples changed snapshots.
  This step shares the lifecycle retry with scroll markers and leaves the
  document timeline's service deadline untouched. After the update,
  `ShouldScheduleScrollTimelineService` compares the live scroll times
  against the sampled times. Scroll anchoring during the retry can move
  the source again and require a new frame. These effects run on the
  main thread. Percentage times in the script object API remain open.
* The Page supplies a separate selection to the SVG decoder. Each isolated
  document requests a fresh instance on its first animated style update.
  Static images allocate no per-image timeline. The resource's elapsed
  time drives the image, and image documents never attach a Window.
* After Paint, the CSS planner uses the committed property bindings to
  produce cc mutations. `DidStartAnimationOnCompositor` records successful
  installations and property ownership together. The Page drains updates
  and cancellations before commit, including teardown. cc's
  `ICompositorAnimationEngine` executes the models on the impl side.

The package edges are checked by `animation_packages_follow_assembly`.
The Page tree and constructor checks also cover the CSS children.
Browser tests exercise replacement and isolated SVG sampling.
The Blink references below use the repository's pinned revision.

* [DocumentAnimations](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/animation/document_animations.cc#189)
  and [DocumentTimeline](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/animation/document_timeline.cc#111)
* [CSSAnimations](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/animation/css/css_animations.cc#2277)
  and [PendingAnimations](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/animation/pending_animations.cc#62)
* [CompositorAnimations](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/animation/compositor_animations.cc#643)
