# Scroll Probe

Drag on either side below the header. The left half is a native UIScrollView.
The right half is the real Rechrom mobile application rendering a bundled
page. The readout shows points, with Δ equal to Rechrom minus UIKit. Orange
and blue dots track the first two finger slots. Start after **Ready**.

## Run on Simulator

Use Apple Silicon, full Xcode with iOS 18+ SDK headers, the same build
dependencies as [Rechrom for iOS](../../apps/rechrom_ios/README.md) and
Python 3.10+. Use a booted portrait iPhone Simulator. Set UDID to the
identifier shown by simctl. Run from the repository root.

```sh
P=tools/ios_scroll_probe
D=target/scroll-probe
rustup target add aarch64-apple-ios-sim
xcrun simctl list devices available
export PROBE_ID=org.rechrom.scrollprobe
bash "$P/build.sh" simulator
xcrun simctl install "$UDID" "$D/Products/Iteration-iphonesimulator/Rechrom.app"
xcrun simctl launch --terminate-running-process "$UDID" "$PROBE_ID" -mode article -rows 384
```

Both Simulator and device builds use the browser's
[IOSurface output](../../apps/rechrom_ios/README.md#how-a-frame-reaches-the-screen).

Change the launch arguments to select a page. The same options work on a phone.

| -mode | Workload | 384-row document |
| --- | --- | --- |
| ruler (default) | Alternating native green and browser blue rows, three-digit numbers | 384 labels |
| article | Bilingual travel notes, headings, paragraphs, figures, quotations and lists | 96 images |
| feed | Cards, avatars, thumbnails, multiple text lines, rounded corners and shadows | 192 images |
| heavy | Feed with extra thumbnails, nested clips, opacity, gradients, SVG and layer promotion hints | 480 images |

Use `-mode online` for a separate live browsing check. Select GitHub,
Wikipedia or RFC 9110 above the page. The native ruler occupies 68 pt on
the left. Touches starting there mirror their horizontal position into the
browser for hit testing. Both UIKit reference recognizers still use the
original window coordinates. The header shows the native offset, the last observed sequence and the page title.
A submitted sequence is labeled explicitly. An `onlineFrame` indicates an active viewport,
not a completed navigation. Live pages have no pixel markers. Their RC
offsets remain unknown and they are excluded from fixture replay and scoring.

Each row is 80 pt. Use `-rows 13` for a short 1,040 pt boundary test. Both
short viewports are capped at 760 pt. Normal pages are 30,720 pt tall.
Use `-trace 1` for engine timing and release observations and `-quality 1`
for sustained content checks on the ruler. Illustrated modes include quality
probes by default. Compare runs with the same tracing and recording options.
Record one orientation per run. Relaunch after a size change.

## Run on a phone and retrieve the data

Pair the phone in Xcode, enable Developer Mode and set DEVELOPMENT_TEAM and
DEVICE_UDID locally. Use USB or a paired wireless device visible to devicectl.

```sh
P=tools/ios_scroll_probe
D=target/scroll-probe
rustup target add aarch64-apple-ios
xcrun devicectl list devices
export PROBE_ID="org.rechrom.scrollprobe.$DEVELOPMENT_TEAM"
bash "$P/build.sh" device
xcrun devicectl device install app --device "$DEVICE_UDID" "$D/Products/Iteration-iphoneos/Rechrom.app"
xcrun devicectl device process launch --terminate-existing --device "$DEVICE_UDID" "$PROBE_ID" -- -mode heavy -rows 384 -trace 1
```

Try repeated flicks, a light brake, a reversal and an overlapping handoff.
Wait at least six seconds after lifting the last finger. The writer drains
the optional trace and flushes the CSV. Backgrounding also saves.

```sh
run="$D/phone/$(date +%Y%m%d-%H%M%S)"
mkdir -p "$run"
xcrun devicectl device copy from --device "$DEVICE_UDID" --domain-type appDataContainer \
  --domain-identifier "$PROBE_ID" --source Documents/scroll.csv --destination "$run/scroll.csv"
python3 "$P/report.py" "$run"
open "$run/report.html"
```

Each launch archives the previous file in
`Documents/History/<session UUID>/scroll.csv`. Copy Documents/History with
the same command and a fresh destination to retrieve earlier sessions.
The probe has its own bundle and Documents/Profile. Keep device identifiers,
signing data, raw logs, video and generated projects out of version control.

For intermittent large-file transfer failures, launch with `-exportParts 1`
and a fresh integer `-probeSession N`. After a save, copy
`Library/Caches/Probe-N/index.json` from the same container. Each entry of
`parts` is both a filename in that directory and the SHA-256 of its contents.
Verify each part, concatenate in index order and check the total against
`bytes`. The equivalent directory for the recording archived at launch is
`Probe-N-previous`. The original CSV remains available.

The worker records `submit` when it hands off a completed image. With
tracing enabled, `swapAck` records when Viz processes that handoff. The
main queue records `unavailable` after assigning the image to the layer.
A `skipped` image was discarded before assignment. None of these events
provides the actual presentation time.

### From touch samples to the display

With `-trace 1`, follow a single drag in timestamp order. The native and
engine records share the host clock. Keep the identifiers separate.

```text
input (all coalesced samples) -> contact (last sample) -> browser
                                     |
                             sampleTime = touchSample.t
                                     |
                              packet x -> asyncTouch or blockingTouch -> touchAck

physicalBeginFrame -> aggregatedSurface -> aggregate -> submit -> assigned
                       producer x          display x      |          |
                            +--------- output sequence ---+----------+

beforeCommit (latest assignment) -> UIKit flush -> commit (latest worker observation)
                 |                                    |
                 +------------ same model ------------+
```

Both apps forward touches from `RCGestureWindow` before UIKit dispatch.
Probe maps hits in the reference viewport to the browser surface.
The `frame` samples follow the browser's demand-driven display link.
Idle gaps can exceed one refresh interval. A timer flushes the recording
six seconds after the last lift. `hostPan` keeps the bridge
timestamp and joins the observer fields after native dispatch. Recognition,
translation and velocity remain reference data. The iOS browser reads
only the raw contacts and timing. `touchSample` copies the admitted
packet's original host time. Several
contacts can have the same timestamp. Keep ambiguous matches unresolved.
An input near a pulse need not have affected that frame. Check the input
and scroll spans, ACKs, participating surfaces and decoded pixel change.

The browser, standalone Probe and replay all enable system gesture
arbitration by default. The shared
[window adapter](../../crates/platform/platform_ios/ios/RCGestureWindow.m)
observes the Gesture gate's queued and applied phases, preserves UIKit's
own handlers and uses the window notification for cancellation. The
separate reference pan supplies measurements only.

The private callbacks depend on UIKit's ABI, checked on the iOS 26.3 simulator. Replay rejects
missing, out-of-order or mismatched gate events. A recording that ends
before grant cannot establish the order. For an immediate-recognition
control, pass `--no-arbitration` to replay or `-arbitration 0` to the app.
The Probe still records window state for comparison. Bit 1 of `ready.flags`
reports whether the adapter was enabled. Check the gesture events below
to confirm that the callbacks fired for a particular touch.

On iOS 18+, compare `beforeCommit.sequence` with `assigned.sequence`. The
former is the last assignment observed on the main thread at that callback.
The existing `commit.sequence` is a worker observation and can differ.
Multiple assignments can be coalesced. Neither callback identifies a server
transaction or proves that an image was displayed. `targetTime` is UIKit's
estimate. Leave presentation time unknown when no independent evidence exists.

Both the browser and Probe expose dynamic signposts in `org.rechrom.frames`.
In Instruments, add os_signpost to Animation Hitches and enable dynamic
tracing. Group by signpost ID (one output). `TouchBatch` gives the first
and last UIKit timestamps, count, phase and host delivery. `FramePulse`
gives the model and estimated presentation times. `ImageReady` follows
unlock and precedes acceptance. `LayerAssigned` follows the contents write.
`FrameWait` measures elapsed seconds across the condition wait, including
wake scheduling and lock reacquisition. It excludes layer assignment.
The CSV keeps `frameWait` even without engine tracing. Match by `model`
to `tick` and `commit`. A signal can also mean no damage. Check for a new
assignment separately.
Match by output sequence, since IOSurface IDs are reused. Compare with
Commits, Renders and Frame Lifetimes. If the system trace cannot identify
which image was visible, verify the pixels independently. Do not assign the
next display timestamp to every submitted frame.

The analyzer also reads historical Metal traces. In those traces, `drawable`
records the start and duration of `nextDrawable`, `gpuComplete` records GPU
completion and a positive `presentedTime` establishes a presentation.
Older experiments also recorded `transaction`, `handoff` and deferred ACK
events (`swapWait`, `swapPulse`, `swapResume`). The analyzer retains their
interpretation for comparisons with historical recordings.

For historical Metal traces, the delivery table counts alternating one- and two-period intervals between
consecutive moving presentations within each gesture. It uses the recorded
tick period (0.5 ms tolerance), and breaks the run on a refresh-rate change,
an unknown offset, a repeated pixel position or a sequence gap. For three
consecutive frames A, B and C, a double interval B → C has evidence of a
deferred ACK when a tick occurred after B submitted but before A appeared,
B completed on the GPU and logged `swapWait` before A appeared, and A logged
`swapResume` by C's render. The tick can precede B's GPU completion. This
counts observed waits, not inferred physical display drops.

## Repeat the same input plan

Install a recent [AXe](https://github.com/cameroncooke/AXe) providing batch,
gesture, swipe, draw and touch for system input on Simulator. The installed
probe is relaunched for each case. Use the Simulator bundle ID again after a
device run.

```sh
export PROBE_ID=org.rechrom.scrollprobe
python3 "$P/replay.py" "$UDID" single double triple reverse cross --repeat 3
python3 "$P/replay.py" "$UDID" single burstSix catch --mode all --trace --quality
python3 "$P/replay.py" "$UDID" edgeTop edgeBottom edgeImpact edgeCatch edgeReverse --mode heavy --record
python3 "$P/replay.py" "$UDID" all
```

The runner waits for a fresh session and a decoded frame matching Ready.
Ready, the live readout and the default comparison use submitted BGRA
pixels on both platforms. The caption says "submitted". The report
measures submit-to-layer delay and counts assignments and discarded
handoffs separately. Actual display time is unknown.
Use a system display trace or recorded pixels for actual cadence.
The runner maps sample.json to the measured viewport while preserving angles.
Numbers between gestures are pauses in seconds. The requested plan and steps,
actual samples in scroll.csv, report.html and optional screen.mp4 are under
target/scroll-probe/runs. Inspect error.txt for rejected trials. AXe input
is synthetic. Compare delivered batches and timing across runs, even for
identical requests. A true two-finger handoff requires independent contacts.
Use the instructions and validate a physical recording with

```sh
python3 "$P/replay.py" --manual alternating
python3 "$P/replay.py" --manual "$run/scroll.csv" alternating
```

Use `takeover` for one handoff. The automated twoFinger case moves both
contacts together. To observe manual input on a booted simulator while the
runner records, pass the UDID followed by takeover or alternating.

### Replay the Mac requests

The default `--preset current` keeps [sample.json](sample.json) and its
390 × 664 pt content coordinates. The independent `--preset mac` uses the
original [sample-mac.json](sample-mac.json) with the same four-page Metal
probe, session checks and saved tail. Start with Ruler for the baseline.

```sh
python3 "$P/replay.py" "$UDID" --preset mac catch burstSix wide
python3 "$P/replay.py" "$UDID" --preset mac burstSix burstWithin burstOutside --legacy
```

| Case | Current | Mac |
| --- | --- | --- |
| catch | 160 ms gap then 90 pt over 480 ms | 50 ms gap then a stationary 240 ms press |
| burstSix | Six 90 ms swipes with 90 ms gaps | Six 160 ms swipes with 55 ms gaps |
| wide | One diagonal | Two opposing diagonals with a 50 ms gap |

Mac requests scale each axis of the 402 × 874 pt screen independently
and round to integer points. AXe must support `displays` and selected-screen
input. The runner checks orientation and width, then sends one inline
`batch` with the screen ID and UUID. Swipes use a vertically scaled 10 pt
delta. Burst swipes set both delays to zero. Multi-point paths use `draw`.
The original `--legacy` route omits screen selection and estimates screen
height as content top + height + 34 pt. Use `--axe PATH` to select a binary.
Mac runs have a `mac-` prefix. Compare `request.json`, `steps.txt`,
`commands.log` and the delivered touches before comparing positions.

The four standard fixtures have no scripts. Three additional scheduling
controls explicitly load separate variants. Compare single with blockingPan
and loaded with blockingLoaded. The blocking variant registers a non-passive
touchmove listener without canceling scrolling. Loaded runs a small animation
callback. Neither changes a scroll position.

With `-trace 1`, sort by `t` before inspecting the start of a drag. The
engine exports trace records when the recording drains. In `blockingTouch`,
`asyncTouch`, `documentTouch` and `touchAck`, `x` identifies the original
touch packet. An async packet still reaches the document, but its gestures
can proceed before `documentInput` ends. A blocking packet waits for
`touchAck`. Check the initial packets separately from later moves after
the compositor has accepted a scroll.

For `panDeferred`, `physicalBeginFrame`, `windowTick`, `windowExpected`,
`windowEmpty`, `windowPrepared` and `windowDraw`, `x` is the BeginFrame
sequence. Join `aggregate` (display BeginFrame in `x`) to `aggregatedSurface`
(producer BeginFrame in `x`) and output events by `sequence`. These IDs can
differ when damage arrives late. Several surfaces can contribute to a draw. Inspect
`traceDropped` before inferring that a missing event never happened.

To investigate checkerboarding, prefix a simulator replay with
`SIMCTL_CHILD_RECHROM_PROBE_TILE_TRACE=1` and pass `--trace`. Capture
ordinary timing separately because long pages emit geometry per layer.
`tileVisibleBottom`, `tileSkewBottom` and `tileInterestBottom` share a
timestamp per geometry update. Their `x` values are layer-space bottom
coordinates and `sequence` identifies the tree. Inspect `tileAssign` after
the update for the raster task count in `x` and the
`TileSchedulingStopReason` value in `sequence`. Zero tasks can mean the
previous viewport was already covered. `tileBytes` reports the resulting
memory usage. Compare with `tileStats`, `rasterTask` and the captured pixels
before attributing a visible gap to missing tiles.

## Analyze, inspect and export

```sh
python3 "$P/analyze.py" "$D/runs" --summary "$D/summary.json"
python3 "$P/analyze.py" "$D/runs" --mode commit --require-exact
python3 "$P/report.py" "$D/runs"
open "$D/runs/report.html"
python3 "$P/export_vectors.py" "$run/scroll.csv" -o "$run/vectors.json"
python3 "$P/verify_dynamics.py" "$D/runs" --clock commit
python3 "$P/verify_burst.py" "$D/runs"
python3 -B -m unittest discover -s "$P" -p 'test_*.py'
```

The generated HTML is self-contained. Select a recording and gesture, zoom,
hover or step to a difference. Inspect the pinned sequence and nearby rows.
The analyzer also writes analysis.json beside each log. Use `--max-error-px N`
for a nonzero budget. Strict mode requires valid movement per sequence.
Each side is rounded separately in device pixels. Only observations where
either side moved at least one pixel count toward agreement. No fitted
offsets, time shifts or future observations enter the score.

Current recordings use submission mode. The other comparisons below require
historical recordings with presentation timestamps.

| Analysis mode | Comparison |
| --- | --- |
| frame | UIKit and latest observed drawable sampled together at CADisplayLink callback |
| commit | UIKit modelTime sampled after CA commit and last drawable shown by that model time, iOS 18+ |
| submission | Decoded bitmap at output submission and latest UIKit model reading |
| presentation | Drawable presentedTime and latest UIKit model reading |

Use `--gesture 6` on a six-stroke recording to select stroke six and preserve
all five preceding inputs. Vectors retain the original sample times, batches,
observer pan, clock observations and initial state. Replay only raw touches
and clock data. Keep `host_pan_samples` for analysis. Compare the separate UIKit expectations and
recorded Rechrom output afterward. See [the evidence notes](UIKIT_REVERSE.md)
for the velocity, projection and boundary hypotheses. The two Python model
checks operate offline and never drive the app.

### Reuse original Mac recordings

Pass the original headerless `scroll.csv` to the same analyzer, report,
vector exporter and model checks. They detect the format before sorting.
Use `verify_dynamics.py --clock frame` when the log lacks commit samples.
The burst check uses the hardware lift-to-down gap and independent Changed
pan translations. It reports pan and release velocity errors in pt/s and
the unclamped target error in pixels.

Mac clocks retain seconds since scene creation. Touch coordinates remain
in surface points. The importer includes secondary presses and intermediate
lifts from `contact`, maps UIKit phases 3/4 to up/cancel 2/3 and subtracts
the lifting finger from the old active count. It preserves `rawEvent`,
`rawPhase` and `rawActive`. Recognizer and bridge phases have their own
numbering. Coalesced samples retain per-finger groups without invented
UIEvent IDs. Host `releaseStep` is in seconds.

Old `present` rows become `softwareSubmit` events for decoded, accepted
bitmaps. Frame and commit comparisons use the two readings at callback
time. A moving native position with an unchanged serial leaves a gap,
since failed decodes retained the previous value. The original model
times remain available for UIKit trajectory checks. The submission mode
uses the latest UIKit scroll or input reading. The report groups software
runs separately. Drawable presentation and GPU timing remain unavailable.

## Measurement contract

The generated Xcode target uses the normal locked Iteration Rust build
(`CARGO_BUILD_JOBS` defaults to 4), rechrom_create, BrowserLayout::MOBILE_TOP
and the shared IOSurface output.
Only the probe enables the scroll_probe feature and RC_SCROLL_PROBE hooks.
Pinch zoom is disabled in this comparison target. The production app retains
its usual input, scheduling, rendering and zoom behavior.

Both viewports have the full safe width. The transparent native scroll view
draws only its left half. ProbeWindow captures original window coordinates and
coalesced samples, calls UIKit, then forwards the same real contacts once to
RCSurface. A passive pan recognizer on the common parent belongs to Probe.
Its state, translation and velocity stay out of the browser. A contact slot survives
until lift. New downs precede lifts in one batch. Only the final lift ends the
sequence. An interrupted recording with missing touches is invalid.

fixtures/pages.py emits deterministic PNGs, static HTML and a matching UIKit
geometry manifest at build time. The left view creates only visible sections
plus a small margin. The right view parses the full document, including all
images, through Rechrom. The two sides use matching text and image boxes with
the ruler gutter on opposite sides. Font rasterization, shadows and UIKit
rendering can differ. There are no screenshot-backed browser pages.

The BGRA decoder scans the column 24 pt from the right. Each adjacent pair of
row colors identifies a boundary. The offset is row × 80 minus its position
in the viewport. A bottom-relative stamp checks the rendered flow height.
A separate inner mark checks the section origin. Readiness requires matching
dimensions, scale, toolbar height, origin, flow and visible main image edges.
The image check looks for the top edge of the actual local PNG within 48 pt
of its predicted position. Missing edges stay unknown. Layout failures are
logged independently of motion. The marker and images scroll in the same
section. The sparse white ratio and separate text and image edge contrasts
are diagnostics, with intentional white backgrounds and image content affecting
them. Use tileStats and a recording to investigate suspected checkerboarding.

### CSV fields

Read the header by name. All clocks use monotonic seconds. Positions are
points unless indicated. The serial writer buffers 64 KiB. Asynchronous
callbacks and trace draining can put rows out of time order. Join frames
by sequence. A failed decode yields NaN. Inapplicable fields can be zero.

| Events | Selected fields |
| --- | --- |
| session, ready, bounds | source 0–3 selects the table order above. Session includes OS, simulator and iosurface flags, and launch token. Area x, y, width, height, scale, rate, contentHeight, target for maximum offset |
| layout, anchor | y measured, target expected, valid accepted |
| input, contact | t and sampleTime from UITouch.timestamp, delivery arrival, x/y window points, phase 0/1/2/3 down/move/up/cancel, contact ID, batch, batchCount per contact, active, touchType, pressure, radius. Contact repeats only the last point |
| touchSample | Trace only. t is the final sample timestamp of the admitted touch packet identified by x |
| arbitrationStart | With forwarding, Gesture gate queued possible (x=1). Otherwise the initial window snapshot. Flags bit 1 means forwarding. |
| arbitrationChange | Window notification for comparison and cancellation. Phase 1 possible, 0 clear. Flags bit 0 means takeover. |
| arbitrationQueued, arbitrationGrant | Gesture gate queued and applied failure (x=6). Sequence is the original down packet ID. Valid requires a live contact. Batch is the latest touch dispatch. |
| panDelta | Trace only. Sequence matches touchSample.x. x holds the vertical gesture delta after touch ACK, before compositor scrolling |
| pan, nativePan, panVelocity | Recognizer state in phase, translation x/y, velocity vx/vy in pt/s |
| hostPan | Probe-only pan observation at touch delivery, hasPan, recognized, rebased, released, sampleTime, delivery, translation, velocity in pt/s |
| drag, scroll, release, endDrag, decelerate, settled | UIKit y and panX/panY. Release velocity is in pt/ms in content direction and target is projected y. Finger velocities have the opposite sign |
| frame, commit | Native y, latest rc, sequence, flags bits 0/1/2 for dragging, decelerating and tracking. Frame includes display and targetTime. Commit includes model, deadline and estimated targetTime |
| frameWait | Pre-commit drain, including trace-off runs. t first wait start or callback entry if no wait, duration to last return (zero if no wait), batchCount condition calls, delivery signal time or zero, deadline wait cutoff, sequence last assignment after drain. Flags bit 0 condition timeout, bit 1 budget exhausted with frame pending. |
| assigned, beforeCommit | Trace only. Output sequence immediately after assignment and latest assigned sequence at the pre-flush callback. The callback includes model, deadline and estimated targetTime |
| tick, fling | Browser host pulse with duration. For tick, active marks a display animation callback in this update. Optional trace gives engine release vx/vy in pt/s, current y velocity and first step in duration |
| aggregate, aggregatedSurface, swapAck | Display and participating surface BeginFrames, then the Viz ACK for the output sequence |
| render, submit | Completed software image and handoff with decoded y |
| skipped, unavailable | Discard before assignment or assignment with no presentation timestamp |
| gpuComplete, presented | Historical Metal traces only. GPU end with GPU duration and drawable presentation |
| quality, image | Inner marker y, sparse white x, edge contrast vx and scan duration. Image y is the worst recovered main image position, target the ruler, active/batchCount found/expected, vx/vy text/image contrast |
| rasterTask, compositorTick, rendererDraw, tileStats | Optional span durations and missing tiles in x. traceDropped and traceError indicate incomplete evidence |

Render-to-submit includes marker inspection and unlocking the IOSurface.
Historical Metal traces include drawable acquisition and encoding instead.
Overlapping worker spans cannot be summed as wall time. A repeated offset, missing presentation and skipped drawable
are separate facts. Callback, model and commit times do not establish when
UIKit pixels reached the physical panel. Input-to-presentation measures the
first observable motion after contact and cannot prove frame causality during
an already running fling. Record instrumented and clean trials separately.
