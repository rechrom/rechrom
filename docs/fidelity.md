# Fixing web fidelity issues in Rechrom

Fidelity covers what a page looks like, what scripts observe, and how the page
responds to input over time. **Find the first point where Rechrom and Chromium
diverge on the same input. Fix it in the engine that owns that decision.**

Use this guide when investigating a real site, reducing a test case, reviewing
a fix after a refactor, or optimizing a hot path. [AGENTS.md](../AGENTS.md)
defines the architecture, upstream revisions, and validation requirements.

## 1. Decide what needs fixing

| Principle | Review question |
| --- | --- |
| Fix the general mechanism | Can you describe the trigger without the domain, class names, or page text? Would the same rule hold on another site? |
| Start with the pinned upstream source | Where does Chromium get the input? Which condition does it test? What happens on each branch? |
| Check integration first | Does production reach the translated implementation with the right object, arguments, revision, and timing? |
| Respect ownership | Which engine knows the answer and keeps it current? Which interface should the caller use? |
| Verify the sequence as well as the result | If screenshots match, do hit testing, event order, object identity, invalidation, and the next frame also agree? |
| Separate correctness from speed | Which decision was wrong? If the decision was already correct, can its execution cost be reduced without changing it? |

## 2. Establish a reproducible baseline

1. **Describe the interaction.** Record the final URL, page region, action,
   expected result, and observed result. Distinguish first paint, settled
   content, dragging, momentum, reaching a boundary, reversing direction, and
   switching tabs.
2. **Identify the builds.** Record the Rechrom commit, build flags, Chromium
   version, and host. For WebAssembly, distinguish the browser running the
   Wasm module from the page inside Rechrom. Verify the loaded bundle and the
   target tab. For a production report, identify the deployed build first.
3. **Match the environment.** Check the CSS viewport, device pixel ratio
   (DPR), zoom, fonts, locale, time zone, theme, scroll offset, login state,
   and cache state. Verify the dimensions and media queries the page sees.
   On mobile, also check the viewport settings and input device.
4. **Match the content and the moment.** Check redirects, key responses,
   font readiness, image frames, and animation progress. Replay the same
   responses where possible and list missing requests. Wait for the same
   observable state. Equal delays can capture different states.
5. **Keep the original page and a reduced case.** Remove one variable at a
   time. Exercise both sides of the suspected condition. If the reduction
   changes the trigger, return to the original page.

See the [run guide](running.md), [local Wasm demo](../examples/browser-in-browser/README.md),
and [DevTools tracing guide](devtools-tracing.md). For routine checks, run
headless and use DevTools to verify the target URL, drive input, and collect evidence.

## 3. Trace the first divergence

Work backward from the symptom to a shared input. Then follow both production
paths forward and compare values at each boundary.

| Symptom | Compare in order | Common pitfall |
| --- | --- | --- |
| Missing content or slow first paint | Responses → parsing and script errors → DOM → resource metadata → pixel decode and use | Response arrival, intrinsic size, and usable pixels at the requested size are separate milestones. |
| Wrong font, wrapping, or spacing | Loaded fonts and actual glyph sources → matched rules and computed values → glyph metrics → line boxes and fragments | Font fallback can change the whole paragraph height. A box offset hides the cause. |
| Wrong size, position, or SVG geometry | Containing block and constraints → used values and local coordinates → transforms → clips | Screen bounds, CSS used sizes, and local SVG geometry answer different questions. |
| Stale corners, occlusion, or flicker | Paint records → property trees and clips → layers → damage → raster contents → final composition | Compare the last old frame, first new frame, and settled frame. A still image can miss stale content. |
| Click, touch, or script failure | Hit target → effective input restrictions → dispatch order → callback context and effects | A method can return normally while a callback goes missing. |
| Scroll stalls | Input arrival → queue and consumption → offset change → submission → raster and composition → visible movement | Animation callbacks, submissions, presentation, and content movement have different timelines. |

- **Explain each root cause.** Record the trigger, the first differing value
  or branch, and how that difference reaches the user. Label hypotheses,
  confirmed findings, and remaining unknowns separately.
- **Follow the actual caller and consumer.** Check for missing host inputs,
  defaults, stubs, lost type information, stale caches, and missed invalidations.
  A translated function can exist without ever receiving the required data.
- **Try to disprove the explanation.** Change one condition and check whether
  the symptom follows the upstream branch. For repeated exceptions, compare
  stacks and the last successful operation. Align expensive CPU samples with
  the specific stalled frames before attributing the delay.
- **Improve observability when needed.** Trace at the owner. Correlate events
  by document, frame, resource, or input ID. Check clock alignment and dropped
  samples. Keep forced repaints, disabled animations, and substitute resources
  confined to diagnostic experiments.

## 4. Match upstream semantics within the current architecture

### Check the upstream contract

Use the [pinned revisions](../AGENTS.md#4-build) for Blink, cc, Viz, Skia, and
their dependencies. Read the caller, implementation, and consumer. Cite the
upstream file and line range beside translated code. Check the dimensions
affected by the change.

- **Inputs and branches.** Types, units, coordinate spaces, scale, defaults,
  edge conditions, and failure paths.
- **Identity and lifetime.** Owning document or realm, retention, reuse,
  release, and invalidation on navigation or detachment.
- **Timing and effects.** Synchronous calls, posted tasks, queue selection,
  order, reentrancy, dirty flags, notifications, and commit points.
- **Results and precision.** Return values, exceptions, pixel format,
  premultiplication, interpolation weights, operation order, and rounding.

If the source and the observed behavior disagree, verify revisions, build
flags, platform, and the branch actually taken. A different backend may use
an approximation with different rounding.

### Locate the owner after a refactor

1. Sync the branch and inspect recent refactors. Map the old fix to the new
   owner by input, decision, output, and invalidation point. A clean merge
   can still lose behavior. Check whether the new implementation already
   handles the case before porting code.
2. Use typed interfaces between adjacent stages. If an input is missing,
   extend the narrowest relevant interface. Keep live state with its owner.
   Avoid internal storage access, duplicate models, and reimplementing an
   engine decision in Page, a script binding, or the host.
3. **Use the StyleEngine core interfaces.** Call
   [IStyleEngine](../crates/style/style/src/engine/lifecycle.rs) through
   `RecalcStyle()` and consume its `StyleChangeSet`. Use `Query()` for shared
   reads and `AsMut<dyn StyleQueries>` for on-demand resolution that can
   populate caches. Edit declarations through CSSOM. External callers must
   stay independent of matching, cascade, and invalidation internals.
4. Identify who produces a change and who acknowledges it. After a successful
   style pass, acknowledge only the observed revision. Preserve newer inputs.
   The document retains pending layout work until Layout consumes it. Review
   the [data-flow rules](../AGENTS.md#16-data-flow-rules) and
   [dependency checks](../tools/crate_ladder/tests/ladder.rs).
5. Cover the whole class of behavior. Never identify a site by domain,
   selector, dimensions, or user agent to apply a special fix. Avoid offsets,
   delays, full refreshes, and bypasses chosen to match one screenshot.

## 5. Preserve the decision path when optimizing

- **Classify the change.** If Rechrom does extra work, prove which predicate,
  state transfer, or lifetime differs from Chromium. Treat that as a
  correctness fix. When the decisions agree, preserve the algorithm, work
  scope, and observable results while improving the instructions used.
- **Keep policy stable.** Preserve resolution, filtering quality, video
  visibility, frame scheduling, cache budgets, thread counts, and decode
  timing. A policy mismatch needs its own upstream evidence and validation.
- **Test vector code against the same scalar path.** Check data layout,
  floating-point precision, saturation, rounding, edges, and tail lanes.
  Include odd dimensions, padded rows, scaling, and fallback paths. Compare
  pixels on identical input before measuring the page.
- **Measure continuous motion.** Replay identical gestures. Measure touch and
  the [trackpad fixture](../apps/rechrom_desktop/fixtures/trackpad_scroll.jsonl)
  separately. Track the offset or a visible marker. Report boundary, idle,
  and reversal intervals separately. Keep stalls where valid input should
  have moved the page but did not.
- **Alternate baseline and candidate runs.** Match builds, resources, device,
  thermal conditions, and instrumentation. Report sample counts, input
  latency, median and p95 update intervals, longest stall, and CPU or memory
  costs. Distinguish kernel timings from page-level gains. Headless frame
  publication cannot establish 120 Hz presentation on an iPhone.

## 6. Verify and deliver

1. **Demonstrate failure before and success after.** Reuse existing fixtures.
   Add a durable test only for a concrete uncovered regression. Check the
   original page, reduced case, adjacent branches, and another page that
   exercises the mechanism.
2. **Compare equivalent images.** Capture the intended page in both browsers
   with `Page.captureScreenshot`. Run the following from the repository root.
   Inspect the full image before cropping. Keep both originals, the diff,
   and the metrics.

   ```sh
   python3 tools/pixel_diff.py chromium.png rechrom.png --diff diff.png
   ```

   The [comparison tool](../tools/pixel_diff.py) combines differences across
   all RGBA channels. Claim a zero-pixel difference only for valid, matched
   page states with `changed_pixels` equal to 0. A crop establishes agreement
   only inside that region. Flag dynamic content, missing responses, blank
   pages, and error pages.
3. **Check behavior over time.** Compare event order, counts, target identity,
   default actions, and the next frame. Follow the [validation tiers](../AGENTS.md#3-validation)
   and state the build type and measurement scope for performance claims.
4. **Review the final diff.** Remove site workarounds, cross-layer dependencies,
   and temporary probes. If a branch update touched the same path, revisit
   affected cases. Follow the [commit conventions](../AGENTS.md#5-commit-messages).
   Report local verification, push status, and deployment separately.

## 7. Three examples from Rechrom

### [Resolved SVG dimensions](https://github.com/rechrom/rechrom/commit/45d2409d5eef6a1365493b93bb1a43aad082d021)

The script binding selected a CSS box and missed distinctions between SVG
children. Following Blink's [UsedBoxSize](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/properties/computed_style_utils.cc#L2343-L2391),
Layout selects local geometry, a CSS box, or no used size. The last outcome
preserves the computed length.

The [regression case](../apps/rechrom_web/tests/svg_layout_updates.py) uses a
207 × 93 SVG with `zoom: 1.25`. Children have `width: 47.5%`, `height: 65%`,
and a 23-degree rotation. Compare both branches through `getComputedStyle()`.

- `rect`, `image`, and `foreignObject` return `98.325px` and `60.45px`.
  The rotated screen bounds would give the wrong answer.
- `circle`, `g`, and the nested `svg` retain `47.5%` and `65%`. Converting
  every child to pixels would satisfy the first group and break the second.

### [Cross-realm event methods](https://github.com/rechrom/rechrom/commit/cb01a2bf802a8638530224ae3ebcd6fec750b95c)

A borrowed method could interpret a native ID in the wrong object store and
register a listener in the wrong context. Check the [wrapper type](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/platform/bindings/v8_per_isolate_data.cc#L236-L254)
in its owner's store. Use the Window Agent for [access checks](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/bindings/core/v8/js_based_event_listener.cc#L103-L147)
and enter the target context for registration and dispatch.

The [guest test](../apps/rechrom_web/tests/guest_exceptions.py) registers a
listener, dispatches directly and through a borrowed method, removes the
listener, and dispatches again. Check callback identity separately. An
exception can disappear while `this`, `target`, or `currentTarget` still differs.

### [Video pixel conversion](https://github.com/rechrom/rechrom/commit/34696a80c2fb4017b0d0f0853ee2967a3070183b)

Long stalls during GitHub homepage replay coincided with video frame conversion.
The [video sampler](../crates/renderer/software/video_sampling/src/conversion/wasm.rs)
processes four pixels in parallel and preserves [Skia's chroma siting](https://github.com/google/skia/blob/cacf77bdba7ba7df8ea7236d7e14b08c658ff368/src/gpu/graphite/KeyHelpers.cpp#L1954-L2010),
sampling weights, and rounding. Compare output with the scalar implementation,
including edge, scaling, and color transfer fallbacks. Then measure scrolling
with video playing. Account for time already spent at a scroll boundary.

## 8. Report each issue

| Field | What to record |
| --- | --- |
| Reproduction | Page region, builds, environment, actions, expected and actual results |
| Root cause and evidence | Trigger → first divergence → visible consequence. Label confirmed and suspected causes. |
| Upstream reference | Revision, file and lines, relevant condition, and neighboring branch |
| Fix | Owning engine, core interface, what changed, and which decisions stayed intact |
| Verification | Chromium reference, baseline, candidate, sample count, pixel or behavioral differences, and performance cost |
| Remaining gaps and status | Impact, untested platforms, commit, push status, and deployment status |
