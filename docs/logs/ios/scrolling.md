# How can Rechrom keep scrolling smooth and responsive at 120 Hz?

In one Scroll Probe recording on an iPhone 14 Pro, Rechrom moved exactly
as far as UIScrollView in **595 of 597** drag updates. It missed UIKit's
transaction in **all 597**. We had made the cards move smoothly, yet they
still felt a step behind the finger.

At 120 Hz, an extra refresh costs **8.33 ms**. We traced two ways to lose it.

- **Uneven motion.** Waiting for a Metal drawable made short and long
  steps arrive at the wrong intervals. We now draw into reusable IOSurfaces.
- **Steady lag.** UIKit could commit before the worker finished drawing.
  On iOS 18+ the main thread can briefly wait for the image before commit.

In 41 manual feed drags after the change, all 342 matched images reached
the layer in the current update. We still need to measure how much earlier
the browser's pixels reach the screen.

## Who moves the cards?

[Scroll Probe](../../../tools/ios_scroll_probe/README.md) delivers the same
real touch to a native scroll view and a full Rechrom browser. The left
side can move existing layers by changing the view's bounds. On the right,
the scroll offset is baked into the browser image. Until a new image
arrives, UIKit has only the old pixels to display.

Arrows follow one update through the [iOS app](../../../apps/rechrom_ios/README.md).
Only Probe has the native branch. Core Animation (CA) commits both layer
changes together when the new image arrives in time.

```text
UIKit main       UITouch batch --------------------> native bounds change
                   |                                         |
                   v                                         |
                 contacts + pan     UIUpdateLink pulse       |
                   |                  |                      |
Browser host       +-> input -------> BeginFrame             |
                         |              |                    |
Page document       DOM reply           |                    |
                         | if needed    |                    |
Page compositor          +----------> scroll / fling         |
                                        |                    |
Window (Viz)                 collect Page frames             |
                                        |                    |
Display worker              aggregate -> draw -> publish     |
                                                   | wake    |
UIKit main       beforeCATransactionCommit <-------+         |
                   |                                         |
                   +-> layer.contents ----> CA commit <------+
                                                |
System                                    render server -> display swap
```

The browser aggregates its address bar and document into **one** output.
Two Rechrom Pages can therefore behave differently from a browser embedded
beside an independently moving UIKit view.

## Getting the right movement into the frame

**Touch and lift.** UIKit can deliver several samples together.
[RCSurface](../../../crates/platform/platform_ios/ios/RCViewController.m)
keeps their contact IDs and timestamps separate from delivery time. A
passive recognizer adds one cumulative translation per batch. Applying
that translation on top of the historical deltas would double the motion.

A quick flick can first register as a pan *at lift*.
[Rechrom](../../../crates/interaction/interaction_input/src/ui/events/gesture_detection/scroll_view_pan.rs)
can use its own recognizer's release velocity in that case. It computes
inertia, repeated-flick gain and edge resistance independently of the
native reference. In one [UIKit study](../../../tools/ios_scroll_probe/UIKIT_REVERSE.md)
all 26 projected stops matched. A correct landing can still hide a jump
on the first inertial step.

**First frame after idle.** UIUpdateLink can fire before browser demand
arrives. Losing that pulse costs a refresh. Letting it overtake the move
draws the previous offset. The [frame source](../../../crates/browser/browser_app/src/begin_frame_source.rs)
retains the pulse, queues it behind input and sends one BeginFrame identity
through input, the compositor and Viz. A stale request to go idle cannot
cancel a queued batch.

**Cancelable input.** When a page can prevent scrolling, the
[input queue](../../../crates/browser/browser_app/src/page_runtime/input_frame.rs)
can defer the pulse until the matching document reply or one fifth of the
interval from frame start (1.67 ms at 120 Hz), capped by the frame deadline.
New moves cannot restart the timer. Expiry releases the pulse while gesture
cancellation rules still apply.

**Composition.** The [Page compositor](../../../crates/browser/browser_app/src/page_runtime.rs)
applies scroll deltas and advances a fling using model time. Each expected
Page registers before [Viz](../../../crates/browser/browser_app/src/window_runtime.rs)
handles the tick. Otherwise an older change could trigger a draw before
the new offset arrives. Viz waits for a frame or a no-change reply from
each producer, subject to a deadline. The [display worker](../../../crates/browser/browser_app/src/display.rs)
aggregates and draws the window. Probe decodes the offset from markers in
those pixels. Their time on screen is still unknown.

## Why the right side shuddered

The old worker chose a model time, prepared pixels, waited in
`nextDrawable`, then encoded a copy and called `presentDrawable` and
`commit`. Metal queued images independently of UIKit. Even after GPU
completion, an image can be waiting for display or still in use by it.

**Controlled reproduction.** We removed the browser, gestures and physics.
A worker moved bands at 420 pt/s on a full-width opaque CAMetalLayer.
We changed only whether the overlaid UIKit cards moved. With still cards
all 708 adjacent pairs advanced one model tick per refresh. With moving
cards the worker kept the latest pending tick while blocked on a drawable.
All 548 pairs showed the following mismatch.

| Pairs | Model advance | Step at 420 pt/s | Gap between presentations | Apparent speed |
| ---: | ---: | ---: | ---: | ---: |
| 275 | 8.34 ms | 3.50 pt | 16.68 ms | 210 pt/s |
| 273 | 16.68 ms | 7.01 pt | 8.34 ms | 840 pt/s |

The eye sees a small step after a long pause, then a large step almost
immediately. The average speed hides a **fourfold swing**. Output fell
from 119.91 to 79.84 images/s. Median GPU work rose only from 1.31 to
1.40 ms. Median submission to presentation stayed at 24.55 and 24.54 ms.

**Where did a refresh go?** Follow the same storage through three buffers
X, Y, Z. X' reuses X. Time runs right in ms from Y replacing X on screen.
These are medians from the same recording.

```text
                         Y shown
                            |
Still    get X' at -7.905 -> 0 -----------------> X' shown +16.680
Moving                      0 -> get X' +0.383 ----------> X' shown +25.020
```

The worker lost its early opportunity to **queue** X'. GPU writes started
after Y appeared in both cases. At one transition the GPU finished at
+2.041 and +2.007 ms respectively, yet X' appeared a refresh later.
Optimizing the blit alone could miss the entire delay.

**Why opacity looked like a fix.** Direct display lets the display hardware
read a layer's original surface. Compositing it into another image can free
the original earlier. Declaring the same pixels nonopaque restored regular
intervals in a separate run. Opaque output also ran smoothly when the system
declined direct display. We observed the change in reuse timing. Which
server decision held each surface remains open.

Even smooth nonopaque Metal images followed their originating UIKit update
by one swap in all 1,246 matched cases. We still had to investigate latency.

## Why a smooth drag still felt late

We moved [software output](../../../crates/platform/platform_ios/src/output.rs)
directly into an IOSurface. Both paths use shared pixel storage. What
changed is **who chooses the next writable image and who submits it**.

| Stage | Earlier CAMetalLayer | Current [IOSurface adapter](../../../crates/platform/platform_ios/ios/RCIOSurface.m) |
| --- | --- | --- |
| Acquire | Wait for the layer to offer a drawable | Check spare surfaces with `IOSurfaceIsInUse`, allocate if busy |
| Draw | Blit into the drawable on the GPU | Write BGRA rows at the mapped stride |
| Submit | Server samples Metal's ImageQueue independently | Main thread assigns the latest complete image to `CALayer.contents` |
| Observe | Positive drawable `presentedTime` | Assignment only, display time unavailable |

At rest the view keeps the front image and up to two spares. It can replace
a pending image instead of queueing stale frames. The swap acknowledgement
at handoff frees a Viz scheduling slot. Reuse still requires a separate
check, and Core Animation may combine several assignments into one.

**Finishing before the deadline could still be too late.** We queued
delivery to the main thread and let UIKit commit normally. Image 2528
and the native view both moved 61 device pixels. Time runs down in ms
from the last recorded touch sample. The swaps are system events.
Which layer moved in each swap is inferred from the app and server traces.

```text
    ms   Earlier feed drag, gesture 29
 0.000   UITouch sample
 9.911   Window receives the batch
10.071   Pan recognized
10.088   UIUpdateLink starts work
10.101   CA 2732 begins with new native bounds and old image 2527
10.314   CA 2732 ends
12.465   Server has received 2732
13.162   Worker finishes image 2528
13.225   Main thread assigns 2528 to layer.contents
18.440   CA 2733 begins with image 2528
18.667   Server renders 2732
19.124   UIKit completion deadline for the earlier update
20.754   Server has received 2733
27.009   Server renders 2733
35.804   Swap 7952687   native movement
44.144   Swap 7952688   Rechrom movement
```

Across 597 matched updates, the median pulse-to-commit-start interval
was **0.015 ms**. The image took **3.327 ms**. Handoff to assignment took
only **0.017 ms**. Starting at window delivery would typically buy 0.244 ms.
The main queue was fast. The transaction was already gone.

596 assignments beat UIKit's [completion deadline](https://developer.apple.com/documentation/uikit/uiupdateinfo/completiondeadlinetime).
The median margin was 5.460 ms. The deadline does not trigger another
[flush](https://developer.apple.com/documentation/uikit/uiupdateactionphase/aftercatransactioncommit).
We saw no further context submission before the next regular commit.
In 534 pairs we could associate with swaps, 533 were 8.34 ms apart and
one was 20.85 ms apart. The remaining 63 pairs are unresolved.

## How we get the image into the current update

UIUpdateLink gives us two callbacks. We start browser work at
`beforeCADisplayLinkDispatch` and let the main thread wait briefly at
`beforeCATransactionCommit`. The browser keeps running. Time runs right.

```text
Earlier   pulse -> commit N ----------> assign image -> commit N+1
Worker    pulse -> scroll -> draw -> publish -> signal
                                                 |
Current   pulse -> beforeCATransactionCommit [wait] -> assign -> commit N
```

- **Arm before dispatch.** The [adapter](../../../crates/platform/platform_ios/src/display.rs)
  arms a condition variable before dispatch. It remembers early completion
  and matches the source timestamp so a late signal cannot wake the next
  update.
- **Wake without the main queue.** The display worker signals after the draw
  attempt. Viz can finish early when all expected Pages report no damage.
  Waiting for a queued main-thread assignment would block the very thread
  needed to run it. The callback takes the latest complete image directly.
- **Bound the cost.** Skip the wait for unrecognized input. For an armed
  update, wait once until the earlier of 1 ms before UIKit's completion
  deadline and 75% of the estimated period after the pulse (6.25 ms at
  120 Hz, capped at 12.5 ms). The OS can resume the
  thread later. On expiry, take what's ready and leave late delivery queued.
  iOS 16 and 17 use CADisplayLink without this pre-commit wait.

**Observed after the change.** Another manual feed drag, image 1981,
gesture 25. Both sides advanced 141 device pixels. Same time origin and
units as above, from a separate recording with no system swap trace.

```text
    ms   Wait/wake feed drag
 0.000   Last UITouch sample
10.060   Recognized pan delivered
10.074   UIUpdateLink pulse
10.086   UIKit enters the condition wait
12.451   Worker publishes image 1981
12.456   Worker signals
12.460   Main thread returns from wait
12.463   Layer assignment and recycling complete
12.526   UIKit post-commit callback observed
```

Across 349 moving updates, the wait took **2.673 ms median**,
3.390 ms at P95 and 3.879 ms maximum, with no timeouts in that sample.
Median signal-to-return time was 4.5 microseconds, included above. All 342
matched images reached the layer inside the same pre-commit callback.
339 moved within one device pixel of UIKit.

## What would prove the browser feels faster?

**Both sides can align because UIKit moved later.** The new trace establishes
earlier assignment within the update. To check the cost to the host and
the gain for Rechrom, compare absolute sample-to-visible latency on each side
with and without the wait. Check the first drag, sustained motion, lift,
repeated flicks, reversal and catching a fling. Track P95 gaps, repeats
and local tile jumps in feed, heavy, the browser and an embedded view.
The last UIKit sample also leaves hardware contact latency unmeasured.

<details>
<summary>Other approaches we tried or studied</summary>

- **Change the clock.** UIUpdateLink's `modelTime` drives motion and
  `estimatedPresentationTime` predicts a target. Neither promises an image.
  In a 15 s CAMetalDisplayLink browser trial we counted 119.7 acquisitions,
  113.0 present requests and 58.3 displayed surface changes per second.
  Opacity also changed. This cannot establish an API frame rate cap.
- **Force a transaction.** A nested `CATransaction.commit` normally pops one
  level. Only the outer dirty transaction may send the change. Probe label
  updates coincided with short handoffs in the explicit-commit build. The
  nesting depth was unmeasured. Disabling the `contents` action prevents
  interpolation. It gives no control over the submission time.
- **Move scheduling earlier.** [Flutter's input change](https://github.com/flutter/flutter/pull/191444)
  can request a frame during touch delivery. Its separate [prototype](https://github.com/flutter/flutter/pull/193073)
  runs Flutter tasks while holding the commit open. Our worker can finish
  independently, so a condition variable suffices. The iOS 26.2 SDK
  (`UIKit/UIUpdateActionPhase.h`, lines 14-33) allows bounded waits for
  essential work and excludes nested RunLoops in update phases.
- **Move existing pixels.** [WebKit](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/UIProcess/API/ios/WKWebViewIOS.mm#L234-L266)
  can move its native viewport while new tiles arrive. Translating Rechrom's
  whole output would move the address bar too. That design needs separately
  positionable content and controls.

</details>

<details>
<summary>Metal controls and what the binary establishes</summary>

iPhone 14 Pro, iOS 26.4.2 (23E261), synthetic motion. For p6 cycles 3-15,
from tick 22 pair consecutive positive `presentedTime` values within each
cycle. Match to unique swaps within 1 us. For reuse follow a surface three
submissions apart (701 still, 527 moving). The GPU example uses ticks
1129 and 1130. In p6, 265 matched images followed their originating UIKit
swap by one swap and 275 by two. The nonopaque comparison used r2 cycles
2-14 from tick 22.

In p1 ticks 70-159, a repeating server animation produced 60 Metal images
in 90 swaps with zero new app transactions. Still cards produced 90.
In p4 a one-row blit took 0.010 ms median GPU time and produced 79.94
images/s. That control deliberately omitted most pixels.

**Verified in device QuartzCore.** arm64e 23E261, UUID
`30C55B7E-F895-3BF6-AED1-290FC86E220D`, unslid virtual addresses.
`finish_update` retains the detached surface at display page +0x10
(`0x183f4ef9c`). `can_update_` checks swap progress (`0x183f6ce04`).
After detachment, `render_contents_background` marks occupied slots
(`0x183f0b37c`). For sampled slots, `CAShmemImageQueueCopyImageInfo`
selects a progress counter (`0x183f6ee20`).

```text
slot bit 24 or queue bit 53 set -> finished_update    -> check last sample
otherwise                       -> composited_update -> check last sample
```

The recordings lack live slot flags. The branch explains a possible
dependency. It cannot identify which check delayed an individual frame.
Opacity and transaction presentation use separate bits (`0x183fe00b0`).
The nested commit depth check is at `0x183f64560`.

</details>

<details>
<summary>How to audit the two drag recordings</summary>

Both used an iPhone 14 Pro and the Iteration Probe. Join
[Probe events](../../../tools/ios_scroll_probe/README.md#from-touch-samples-to-the-display)
by model time on the host clock. Require dragging, native movement, a
recognized move within 8.34 ms before the tick and a following update
within 17 ms. Match one submission before the earlier of next tick and
the next update's post-commit callback. Compare unshifted displacement
at 3x. The two recordings cover different gestures.

- **Earlier feed**, iOS 26.4.2, `3D5C1A9D-0EA6-3017-B701-BBC373CAFF4F`.
  597 matches in 601 updates. Join CA begin arg3 to swap arg2 and verify
  context sends and receipts by transaction ID. 151 pairs had unique
  markers and 383 relied on chronological ordering. Selecting distinct
  swaps leaves the frequency of merged transactions unknown.
- **Wait/wake feed**, iOS 26.4, `832FCD85-AA97-3B4D-AAA8-1DD5EE2DEABF`,
  engine trace off. Match the submitted sequence at the end of the
  pre-commit drain. Wait duration includes lock reacquisition.
  The post-commit callback reports app progress only.

The [original investigation at 5c7832551](https://github.com/rechrom/rechrom/tree/5c78325517e1ed867dec767834a8f27c7281c268/docs/logs/ios)
preserves the matching rules, example timelines and binary addresses.

</details>
