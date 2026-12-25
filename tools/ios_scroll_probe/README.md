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

Change the launch arguments to select a page. The same options work on a phone.

| -mode | Workload | 384-row document |
| --- | --- | --- |
| ruler (default) | Alternating native green and browser blue rows, three-digit numbers | 384 labels |
| article | Bilingual travel notes, headings, paragraphs, figures, quotations and lists | 96 images |
| feed | Cards, avatars, thumbnails, multiple text lines, rounded corners and shadows | 192 images |
| heavy | Feed with extra thumbnails, nested clips, opacity, gradients, SVG and layer promotion hints | 480 images |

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
xcrun devicectl device process launch --terminate-existing --device "$DEVICE_UDID" "$PROBE_ID" -mode heavy -rows 384 -trace 1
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

The runner waits for a fresh session and a decoded, presented frame matching
ready. It maps sample.json to the measured viewport while preserving angles.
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

| Analysis mode | Comparison |
| --- | --- |
| frame | UIKit and latest observed drawable sampled together at CADisplayLink callback |
| commit | UIKit modelTime sampled after CA commit and last drawable shown by that model time, iOS 18+ |
| submission | Decoded bitmap at Metal submission and latest UIKit model reading |
| presentation | Drawable presentedTime and latest UIKit model reading |

Use `--gesture 6` on a six-stroke recording to select stroke six and preserve
all five preceding inputs. Vectors retain the original sample times, batches,
host pan, clock observations and initial state. Pass only the input and clock
data to the system under test. Compare the separate UIKit expectations and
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

The generated Xcode target uses the normal locked, single-job Iteration Rust
build, rechrom_create, BrowserLayout::MOBILE and the platform's CAMetalLayer.
Only the probe enables the scroll_probe feature and RC_SCROLL_PROBE hooks.
Pinch zoom is disabled in this comparison target. The production app retains
its usual input, scheduling, rendering and zoom behavior.

Both viewports have the full safe width. The transparent native scroll view
draws only its left half. ProbeWindow captures original window coordinates and
coalesced samples, calls UIKit, then forwards the same real contacts once to
RCSurface. The browser pan recognizer observes the common parent independently.
Neither native velocity nor offset drives the browser. A contact slot survives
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
| session, ready, bounds | source 0–3 selects the table order above. Session includes OS, simulator flag and launch token. Area x, y, width, height, scale, rate, contentHeight, target for maximum offset |
| layout, anchor | y measured, target expected, valid accepted |
| input, contact | t and sampleTime hardware time, delivery arrival, x/y window points, phase 0/1/2/3 down/move/up/cancel, contact ID, batch, batchCount per contact, active, touchType, pressure, radius. Contact repeats only the last point |
| pan, nativePan, panVelocity | Recognizer state in phase, translation x/y, velocity vx/vy in pt/s |
| hostPan | Actual host observation at the Rust bridge, hasPan, recognized, rebased, released, sampleTime, delivery, translation, velocity in pt/s |
| drag, scroll, release, endDrag, decelerate, settled | UIKit y and panX/panY. Release velocity is in pt/ms in content direction and target is projected y. Finger velocities have the opposite sign |
| frame, commit | Native y, latest rc, sequence, flags bits 0/1/2 for dragging, decelerating and tracking. Frame includes display and targetTime. Commit includes model and deadline |
| tick, fling | Browser host pulse with duration. Optional trace gives engine release vx/vy in pt/s, current y velocity and first step in duration |
| render, submit, gpuComplete, presented, skipped | Software frame handoff, Metal submission with decoded y and CPU commit duration, GPU end with GPU duration, actual drawable presentation, or skipped feedback |
| quality, image | Inner marker y, sparse white x, edge contrast vx and scan duration. Image y is the worst recovered main image position, target the ruler, active/batchCount found/expected, vx/vy text/image contrast |
| rasterTask, compositorTick, rendererDraw, tileStats | Optional span durations and missing tiles in x. traceDropped and traceError indicate incomplete evidence |

Render-to-submit includes drawable acquisition and encoding. GPU duration
covers this command buffer's blit. Overlapping worker spans cannot be summed
as wall time. A repeated offset, missing presentation and skipped drawable
are separate facts. Callback, model and commit times do not establish when
UIKit pixels reached the physical panel. Input-to-presentation measures the
first observable motion after contact and cannot prove frame causality during
an already running fling. Record instrumented and clean trials separately.
