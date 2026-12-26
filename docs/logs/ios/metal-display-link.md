# Should CAMetalDisplayLink drive iOS BeginFrames?

**Recommendation.** Keep the UIUpdateLink default. In one manual browser
scroll on an iPhone 14 Pro, the single-source CAMetalDisplayLink trial
issued 113 present requests/s and displayed 58.3 frames/s. The largest
loss occurred after submission. The cause of the display cadence remains
open.

## What the earlier experiment measured

The p3 minimal app on an iPhone 14 Pro (iOS 26.4.2, 23E261) moved UIKit cards
over a full-width opaque Metal layer. UIUpdateLink supplied model samples.
CAMetalDisplayLink supplied drawables. Both links requested the screen's
maximum rate as their preference. Each Metal update needed a fresh UI sample.

```text
UIUpdateLink ---------> latest model sample ------+
                                                  |
CAMetalDisplayLink ---> drawable -----------------+--> fresh sample?
                                                        yes -> worker
                                                        no  -> return
```

**Observed.** The system trace contains 1,535 drawable acquisitions on the
link thread. For each acquisition after the first, count UI callbacks since
the preceding acquisition. Match a present request by surface ID from the
current acquisition until the next. The first request predates the trace's
first acquisition and is excluded. These are acquisition markers before
delegate delivery, not a count of delegate calls.

| UI callbacks between acquisitions | Intervals | Matched present requests |
| ---: | ---: | ---: |
| 0 | 767 | 0 |
| 1 | 1 | 1 |
| 2 | 766 | 766 |

The acquisition, UI and request events were `0x31ca014c`, `0x2b8701e9` and
`0x31ca0150`. No `0x31ca0141` wait-start event appeared on that thread.
This covers a workload that submitted on only half the opportunities.

A separate count uses the app's positive drawable presentation timestamps.
The latency preference followed four segments at 1, four at 2 and four at 1.
Each segment contained 168 UI samples. Exclude indices 0 through 21, then
compare consecutive presented frames within each segment. The tolerance
around 16.68 ms is 0.5 ms.

| Requested latency (frames) | Submits | Positive timestamps | Intervals near 16.68 ms |
| ---: | ---: | ---: | ---: |
| 1 | 585 | 573 | 564 / 565 |
| 2 | 292 | 292 | 288 / 288 |

**Inferred.** The retained generator and adjacent source revision return
early when the latest UI sample has already been consumed. That condition
fits every matched interval. The exact p3 source snapshot is missing.
Changing the latency preference retained this condition. Neither setting
isolated a Metal-only clock. The [drawable recycling study](metal-drawable-recycling.md)
used a different workload and cannot serve as a clock-only control.

## What the link changes

**Verified in QuartzCore.** On the arm64e image identified in the recycling
study, `CAMetalLayerShouldDispatchLink` checks available capacity before
dispatch (`0x18416ea68-0x18416eb18`, unslid). A collectable notification
can request deferred dispatch (`0x18416e9c0-0x18416e9f8`). This can move
the resource check ahead of work started by the callback.

Both `MetalLinkItem::dispatch_` and the regular `nextDrawable` path reach
the same acquisition routine at `0x18400485c`. Installing the Metal link
token can set queue bit 53 (`0x184170928-0x184170948`). That bit selects
the stricter progress check even when slot bit 24 is clear. The opportunity
is to schedule work when a drawable is offered. Earlier recycling and a
fixed refresh rate are not guaranteed.

## Single-source device trial

This trial used a single browser clock. Each Metal update supplied a
drawable. [RCMetal](../../../crates/platform/platform_ios/ios/RCMetal.m)
kept the resource local. The [iOS provider](../../../crates/platform/platform_ios/src/display.rs)
forwarded only timing through [VSyncProvider](../../../crates/platform/platform/src/vsync.rs).
The [current build](../../../apps/rechrom_ios/README.md#how-a-frame-reaches-the-screen)
uses IOSurface for both the browser and Scroll Probe.

```text
CAMetalDisplayLink update (drawable ready)
  |
  v
VSyncProvider -> BeginFrame -> input -> compositor -> Viz
                                                       |
                                                       v
                                  render -> blit -> present -> commit
```

The trial requested one frame of latency and set the Metal layer opaque.
The baseline used a nonopaque Metal layer. A comparison between those two
builds changes both variables. It cannot attribute a result to clock choice
alone. A later rendering task can take a newer unused offer. With no offer,
the output reports a discard. The slot is cleared on pause, resize and
disconnect. There is no second acquisition or UIKit sample requirement.

### Review criteria

- Let demand arm the link. Touches update input and can wake an idle link.
  A fling or animation can advance without new touches or a new UIKit tick.
  Preserve first-touch responsiveness. Never wait on the UI thread.
- Keep native resources in the iOS output layer. Associate each offer with
  its surface generation and display opportunity. Consume it once or release
  it promptly on supersession, no damage, missed deadlines, resize or pause.
  Avoid a second `nextDrawable` call and an accumulating queue of offers.
- Keep the animation timeline monotonic. The
  [Metal update](https://developer.apple.com/documentation/quartzcore/cametaldisplaylink/update)
  carries a presentation estimate and a separate
  [present deadline](https://developer.apple.com/documentation/quartzcore/cametaldisplaylink/update/targettimestamp).
  Neither acknowledges display. Preserve the distinction when mapping into
  VSyncTick and tracking the deadline in iOS. The existing tick has no
  dedicated deadline field.
- Check the actual scheduling point. Metal's
  [command-buffer present](https://developer.apple.com/documentation/metal/mtlcommandbuffer/present(_:))
  calls the drawable's present method after scheduling. An early CPU commit
  alone cannot prove that the present deadline was met.
  [preferredFrameLatency](https://developer.apple.com/documentation/quartzcore/cametaldisplaylink/preferredframelatency)
  accepts 1 or 2 as requests. The system can take longer.
- Retain the existing UIUpdateLink path on iOS 18+ and CADisplayLink on
  earlier supported systems as comparison and fallback paths. Select one
  source per surface. Keep swap ACK, GPU completion and presentation separate.

### Single-source trial result

**Observed.** A 15-second Metal System Trace attached to the running browser
during manual scrolling on iOS 26.4.2 (23E261). The requested maximum and
preferred rate were 120 Hz. Rates use elapsed time from the first to the
last event in each series. Arrows follow the frame toward the screen.

```text
Acquisition marker  ->  Present request  ->  Displayed surface change
    119.7/s                 113.0/s                  58.3/s
    1,893 markers           1,787 requests           920 full intervals
```

Match the four acquired IOSurface IDs to Instruments'
`displayed-surfaces-interval`. Of 920 intervals, 919 were direct to display.
Of 919 successive start-time gaps, 898 were near 16.68 ms, 15 near 33.36 ms,
two near 41.70 ms and four near 50.04 ms. None were near 8.34 ms.
The desired presentation times on the 921 recorded swaps also showed a
16.68 ms median gap. Those swaps cannot tell us the targets of skipped frames.

**Verified in QuartzCore.** On this build, `layer_presented` checks the
update seed and time before writing `presentedTime` (unslid
`0x184017e50-0x184017ea0`). The trace event `0x31ca0145` includes the status
on both paths (`0x184018130-0x184018154`). Status 2 wrote the time 923 times.
Status 3 skipped the write 864 times. Grouping by the event's time payload
gives 923 groups, each with one successful write. In 746 groups one other
drawable was skipped, and in 59 groups two others were skipped. Counting
every handler invocation as a displayed frame would almost double the rate.
Handler events and complete display intervals have different trace boundaries.

**Inferred.** The earlier two-clock sample check cannot explain this run.
The browser submitted nearly twice as often as the display selected a new
surface. Direct display was active through almost the entire sample.
The trial also changed opacity and switched animation sampling from UIKit
model time to callback time. Without a matched baseline this trace cannot
isolate any one change or establish the panel's physical refresh rate.

### Was the GPU still busy when the display server updated?

**Observed with an inferred ID mapping.** Join each request to the latest
acquisition of its surface and to its Metal completion by command buffer ID.
Align the acquisition sequence with drawable IDs using gaps where Rechrom
made no request. This gives 1,783 matches. Cross-check the successful
feedback against complete display intervals within 1 ms. All 919 comparable
surface IDs agree. Four requests at the trace boundaries lack a full match.

For each request, inspect the first display server update starting after
it (events `0x31ca000d` and `0x31ca000e`). Count a layer assignment only
when `0x31ca0084` identifies a browser surface on its display layer.

| Event relative to that update | Shown | Skipped |
| --- | ---: | ---: |
| Matched requests | 921 | 862 |
| Metal completion before update start | 898 | 857 |
| Browser layer assigned during update | 882 | 0 |
| Median time from completion to update start | 3.30 ms | 3.43 ms |

**Interpretation.** In 835 of 862 skipped cases, Metal completed over 1 ms
before the update began. The server continued to run updates between swaps.
An update can end without assigning a new browser surface. Its start time
does not establish the link's present deadline. This recording lacks the
per-offer deadline and predicted presentation time needed to tell whether
the earlier decision was about eligibility, timing or refresh policy.

## What did Flutter change on iOS?

**External evidence.** [Flutter issue 134959](https://github.com/flutter/flutter/issues/134959)
reports 8 ms CADisplayLink ticks alongside 8 and 16 ms drawable intervals,
and blocking on the next acquisition. The discussion links to the
[custom layer implementation](https://github.com/flutter-team-archive/engine/pull/48226)
and the [switch to that default](https://github.com/flutter-team-archive/engine/pull/54121).
The mixed intervals resemble the earlier Probe case. They do not explain
why this browser trial had zero 8 ms display intervals.

**Source review, Flutter 3.50.4.** Arrows follow one ordinary frame.

```text
CADisplayLink -> VsyncWaiterIOS -> Animator -> layer tree
                                                 |
                                                 v
CALayer.contents <- main thread <- IOSurface <- Impeller
```

The [clock][flutter-clock] requests 60/120/120 when configured for 120 Hz.
The [animator][flutter-animator] passes the target time to BeginFrame and
retries on a later tick if its two-slot Metal frame pipeline is full.
The [default layer selection][flutter-selection] leads to a
[CALayer subclass][flutter-header]. Its [nextDrawable][flutter-layer]
wraps a texture from a pool of up to three IOSurfaces. It tracks GPU
completion separately from surface use. The main thread assigns the
surface to layer contents inside a Core Animation transaction. This
custom drawable returns zero for presentedTime.

**Implication.** Compare clocks with output held constant. A Flutter-style
output would change buffer ownership, presentation and observability at
once. Evaluate it separately for native view embedding. Use system display
events to measure that path.

[flutter-clock]: https://github.com/flutter/flutter/blob/3.50.4/engine/src/flutter/shell/platform/darwin/ios/framework/Source/VSyncClient.swift
[flutter-animator]: https://github.com/flutter/flutter/blob/3.50.4/engine/src/flutter/shell/common/animator.cc
[flutter-selection]: https://github.com/flutter/flutter/blob/3.50.4/engine/src/flutter/shell/platform/darwin/ios/rendering_api_selection.mm
[flutter-header]: https://github.com/flutter/flutter/blob/3.50.4/engine/src/flutter/shell/platform/darwin/ios/framework/Source/FlutterMetalLayer.h
[flutter-layer]: https://github.com/flutter/flutter/blob/3.50.4/engine/src/flutter/shell/platform/darwin/ios/framework/Source/FlutterMetalLayer.mm

## What would justify switching?

Compare the current path with the single-source candidate on the same phone,
layer geometry, opacity, workload and input. Record offers, accepted ticks,
no-damage skips, expired offers, submissions, GPU times and actual presentation
times separately. Account for every skipped offer. Compare the moving overlay
with a static one, then check feed, heavy and the browser on a long page.

Look for fewer repeated frames and alternating one- and two-refresh gaps,
consistent displacement and no increase in first-touch or sustained input
latency. Check idle wakeup, variable refresh and resize. A steady callback
rate or a shorter acquisition wait alone cannot establish smoother scrolling.
