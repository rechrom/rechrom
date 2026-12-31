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
                 contacts + gate    UIUpdateLink pulse       |
                   |                  |                      |
Browser host       v                  v                      |
Page compositor    pan + velocity   BeginFrame               |
                   |                  |                      |
Page document      DOM ACK if needed  |                      |
                   |                  v                      |
Page compositor    +----------------> scroll / fling         |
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

**Touch and lift.** The earlier adapter sent both raw touches and a UIKit
pan translation. A change of origin could leave exactly 10 pt between the
two. At 3x, converting the contact through single-precision coordinates
could turn that gap into 9.99999 pt. Rechrom then charged its 10 pt drag
threshold a second time. In gestures 31 and 32 of the wait/wake recording,
the first two moving updates fell short by 30 device pixels in each drag.

[RCSurface](../../../crates/platform/platform_ios/ios/RCViewController.m)
now sends raw contacts and timing. [Rechrom](../../../crates/interaction/interaction_input/src/ui/events/gesture_detection/scroll_view_pan.rs)
decides when to start dragging. A quick flick can cross the threshold at
lift. The [velocity tracker](../../../crates/interaction/interaction_input/src/ui/events/gesture_detection/velocity_tracker.rs)
uses the final real sample of each delivery, including the initial press.
Counting every coalesced sample would shorten the time covered by the
velocity filter. The page still receives the full history. Probe retains
a separate UIKit observer for comparison.

**Why two drags can finish apart.** The 23D8133 arm64 simulator has
two separate 10 pt checks. The pan tests displacement from touch-down.
The system recognizer sums absolute changes per axis (+0xc52c74), so a
reversal can trigger arbitration before the pan qualifies.

```text
SpringBoard   total travel >= 10 pt on either axis
                -> run-loop check relative to CA commit
                -> no active system recognizers? send / process
backboardd    combine touch stream decisions -> notify waiting windows
UIKit         process state change -> resolve the window gate dependency
```

**Who sets the gate?** SpringBoard registers first-touch and edge gestures
(+0x603b38). The edge test reads private digitizer flags (UIKitCore
+0xc52f9c). At 10 pt, the manager checks active recognizers (+0xc5abec).
With none active it requests send/process (+0xc5ad34). A pending edge
swipe can request send/defer (+0xc5a024). Both deliver touches. Only the
latter asks the app to hold recognition. A winning system gesture can
instead cancel app touches.

`backboardd` merges the streams' dispatch modes and ambiguity recommendations
(+0x785c0). On first down, with stream clients and no competing digitizer
contacts, it assumes ambiguity if the event is newer than the last system
clear timestamp (+0x745cc). This handles a race with SpringBoard. It sets
`systemGesturesPossible` when the final recommendation is 1 (+0x75188,
+0x71f5c) and can send a separate clear event (+0x75440). The public touch
samples omit the other clients' decisions and their order.

In phone traces, all 65 browser and 38 Settings clear events fell between
ordinary states 1 and 0 for the same window. The no-active-recognizer
marker preceded 62 and 38 respectively within 5 ms. This timing association
cannot identify the releasing recognizer in each Probe drag.

**One update, two possible orders.** UIKit wakes the run loop (+0x107044c).
The status event bypasses the ordinary sample-time check via flag 0x40
(+0x12b59e8). In a browser phone trace, 1,204 of 1,283 touch dispatches
matched an event-thread record by exact timestamp. All 1,204 and all 65
matched state changes ran in the first update after receipt. Their median
queue times (6.32 and 7.19 ms) overlap. Adding them would double-count time.

```text
60 updates    clear pending -> dispatch touch
 5 updates    dispatch touch while pending -> clear pending
```

In 57 of the first 60 the sample even predates the previous dispatch.
Sample age alone cannot tell us if the system has cleared the gesture.

**Without arbitration.** The compositor recognizes motion on
arrival. Each axis subtracts 10 pt once, measured from touch-down.
At exactly 10 pt the tap is cancelled and the page stays still.
A blocking page can still consume the touch. BeginFrame uses the latest
allowed movement and advances inertia. A system cancellation ends the
gesture, so an edge drag may move content briefly before UIKit takes over.

```text
sample   delivered   finger Y   Rechrom delta
 8 ms      18 ms      -15 pt       -5 pt   first 10 pt absorbed
16 ms      26 ms      -30 pt      -15 pt
24 ms      34 ms      -27 pt       +3 pt   reversal
```

We tried using the delivery time of the threshold crossing as a proxy
for system clearance. In this example the 16 ms sample predates the
18 ms delivery. The experiment reset the origin at -30 pt and the first
visible movement could be the reversal. Delivery time cannot tell us
whether UIKit blocked this particular pan.

We replayed 22 phone recordings with immediate, unconsumed touch replies.
We grouped movement by recorded display callbacks before lift.

| First movement relative to UIKit | Earlier | Same update | Later |
| --- | ---: | ---: | ---: |
| Direct displacement (ungated control) | 607 | 41 | 0 |
| Pending until fresh input (retired) | 143 | 456 | 49 |

The retired rule matched more UIKit starts but introduced 49 late starts.
These counts measure recognition on recorded input before presentation.
In 607 of 648 drags the native pan began with zero translation after
touch-down. In 604 of those, measuring from that position reproduced
every subsequent vertical offset before lift to the device pixel.

**What resets the origin?** A pan requests that system gestures fail
(UIKitCore +0xc77dc0). The window gate can require that dependency
(+0xc91c9c). Ordinary touches carry `systemGesturesPossible` (+0x1075434).
When it clears without cancellation, the gate fails (+0xc914d8). Other
recognizers can also block a pan.

```text
ordinary pan    subtract slop -> request Began
  ready         send the remaining translation
  blocked       on unblock, zero translation before sending actions
caught fling    Began can precede slop -> subtract slop on a later move
```

Gestures +0xc604 checks the previous phase for `blocked` before calling
`gestureNodeWillUnblock:` (+0xc68c). UIKitCore sets bit 40 (+0xc71fa0),
consumes it before actions (+0xc6d500), then calls `setTranslation:` with
`CGPointZero` (+0xc792f0). A scroll view can request Began on touch-down
during deceleration (+0x170eea8) and remove slop later (+0x170f6c0).

When a grant releases a blocked Began, rebase even if the finger has
yet to cross 10 pt. In two catches on a 3x phone, the finger moved 22 px
before the grant. Keeping the down origin gave the browser a persistent
22 px lead each time. Replaying the same contacts and gate events with
the corrected origin matched 1,149 of 1,149 vertical pan samples across
84 in-bounds starts, up from 1,096. The replay used recorded browser
edge crossings to stop inertia. It compares drag translation only.

The retired rule started two updates late in 38 drags. In 9, UIKit sent
the excess with Began. In 29, Began had already fired and Changed carried
the excess. All 29 followed a decelerating frame, as did 507 drags with
a later zero Began. Deceleration alone cannot predict the reset.

**Window clearance and pan evaluation can be separate.** On the 26.3
simulator, Probe observed `_UIWindowSystemGestureStateChangedNotification`
and read the window's possible bit. Granting in the callback started 10
of 12 drags one move early. In one fast drag the clear came between moves
1 and 2. UIKit took move 2 as the origin and first scrolled on move 3.
Always deferring also lost 2.33 pt on a slow drag that crossed from 9.33
to 12.33 pt **after** clearance.

**Order decides the origin.** On 23D8133 the window creates a Touch
gate and a Gesture gate. Only the latter orders the pan. We recorded
both gate callbacks and the native pan independently in 13 drags.

```text
9   pan requests Began -> gate queues failure -> applies -> unblock -> zero
3   gate queues failure -> pan requests Began -> applies -> keep excess
1   gate queues failure -> applies -> pan requests Began -> keep excess
```

In one slow drag the gate queued failure at 98.907 ms, the pan requested
Began at 99.508 ms, and failure applied at 99.654 ms. Waiting only for
application would lose 2.33 pt. Interrupting an active fling can request
Began on down, before the first move. The same ordering rule covers both.

The [iOS window](../../../crates/platform/platform_ios/ios/RCGestureWindow.m)
observes the Gesture gate's queued and applied phases. A pending decision
can arrive before the view receives the down. The window binds it to the
first contact in that dispatch. A system takeover cancels the sequence.
Rechrom computes pan displacement and speed from its own input. The
callbacks are private, so a UIKit update could break this integration.

In a 60 Hz simulator replay before moving the adapter into the browser,
[`--arbitration`](../../../tools/ios_scroll_probe/README.md) matched 20/20
starts and 786/786 cumulative drag positions. With forwarding disabled,
all seven control drags started two or three move packets early.

The heavy single flick still disagreed on 54 of 155 moving updates.
The first 2 px difference appeared after lift, even though both sides
released at 1,755.54 pt/s. One timeout held the previous image for a
53 px error. We compared assigned images with UIKit offsets. These
observations cannot establish panel latency.

**Release.** The pan tracker estimates velocity from delivered contacts.
Only recognized drag actions participate in the second blend (75% previous,
25% current). At lift, the compositor reports actual content travel on
each enabled axis. A vertical page cannot use sideways speed to qualify
for free motion (250 pt/s) or a fast flick (600 pt/s). Repeated flicks
multiply displacement using the length of that travel. The first step
checks the latched node again after any deferred hit test.

**What breaks a run of fast flicks?** Verified in UIKitCore 23D8133,
arm64 simulator, UUID F305BAE9-D353-3315-B495-FF836066D169.
Offsets below are relative to the image base for ordinary scrolling.

```text
_beginTrackingWithEvent: +0x17062e0    catch live motion within 1 s of lift
_updatePanGesture        +0x16f2334    check enabled axes even at zero travel
_endPanNormal:           +0x16f441c    clear gain and count outside bounds
                         +0x16f4a60    count a fast lift or clear both
```

A reversal or a nonzero speed below 130 pt/s breaks continuity during
the pan. A fast lift (at least 600 pt/s before the release blend) can
then start a new run. The fourth qualifying flick gets the first boost.
Using an 80 ms gap between scroll deltas lost both the initial velocity
and the distinction between a delayed start and a slow one.

In a 120 Hz feed recording on iOS 26.4, flick 51 began at 14.8 pt/s
with zero travel. Counting from 51 gave gains of 1.576 and 2.270 on
54 and 55. Skipping only that initial velocity check in replay gave
5.026 and 6.413. Flick 119 began at 239.6 pt/s and kept its boost
despite 83.4 ms from down to the first sample that moved the page.

Replaying contacts and grants through the input code matched 84/84
interior targets to the pixel, up from 75/84. This projects travel from
the recorded lift offset and estimates stretch from the last assigned
Rechrom image. It does not measure presentation or edge collisions.

An elastic return starts at lift delivery. Rounding that time to a nearby
refresh moved the origin by up to half an interval. For free motion, the
last delivered move and lift determine the initial step. If that timing
is unavailable, the curve uses elapsed time since admission. A previous
display callback alone cannot tell us which move reached the screen.

In four old Probe recordings, offline replay with a vertical target removed
7 false starts in 289 in-bounds releases. All 272 nonzero native vertical
release velocities matched within 1 pt/s, including stretched releases.
Some boosted first steps still traveled farther after earlier recognition.
This comparison excludes browser input queuing and display latency.

**One draw does not always advance inertia.** On a simulator flick
both sides released at 645 px and 2555.5 pt/s. One UI update dispatched
no display link. The next native step covered 117 px in about 15.6 ms.
Rechrom counted the full 16.7 ms and covered 126 px. In UIKitCore
23D8133, `_startTimer:` stores media time (+0x16ff49c). A display
callback replaces it with the update stamp even for a skipped integration
(+0x16fd8b8, +0x16fe0c8).

The adapter marks display callbacks on the existing BeginFrame. The
release step still runs on lift. Without a display callback the next
step measures from delivery, and later input-only pulses leave the clock
alone. Probe used to forward touches before UIKit dispatch while the
browser waited for view callbacks. Both now use the same window entry
and the same demand-driven display link. Probe still has a reference
scroll view and instrumentation, so matching its offsets alone cannot
establish the browser's touch-to-display latency.

**A ready image can still miss a turn.** In one drag, the page was
ready after 0.31 ms. Viz drew 36 ms later on a new pulse. The source
deadline had passed before input arrived. We removed an experiment that
allowed a late draw until the predicted presentation time. That estimate
does not tell us when the system stops accepting work for the frame or
how much time remains to draw it.

**First frame after idle.** UIUpdateLink can fire before browser demand
arrives. Losing that pulse costs a refresh. Letting it overtake the move
draws the previous offset. The [frame source](../../../crates/browser/browser_window/src/controller/begin_frame_source.rs)
retains the pulse, queues it behind input and sends one BeginFrame identity
through input, the compositor and Viz. A stale request to go idle cannot
cancel a queued batch.

On the 23D8133 simulator, 237 of 238 moving updates in a reversing feed
drag logged nonblocking touch admission after the update callback began.
All 238 produced the current offset in that update. We joined the window
BeginFrame through the aggregated surface to the pixel offset and layer
assignment before commit. A separate catch replay missed three of 25 moving
updates. Each tick already exceeded the wait cutoff by 3.5–7.3 ms. All three
deltas were correct and the images arrived in the following update. A
callback boundary does not establish when a pixel appeared on screen.

**Cancelable input.** When a page can prevent scrolling, the
[input queue](../../../crates/browser/browser_window/src/controller/page_runtime/input_frame.rs)
can defer the pulse until the matching document reply or one fifth of the
interval from frame start (1.67 ms at 120 Hz), capped by the frame deadline.
New moves cannot restart the timer. Expiry releases the pulse while gesture
cancellation rules still apply.

**Composition.** The [Page compositor](../../../crates/browser/browser_window/src/controller/page_runtime.rs)
applies scroll deltas and advances a fling using model time. Each expected
Page registers before [Viz](../../../crates/browser/browser_window/src/controller/window_runtime.rs)
handles the tick. Otherwise an older change could trigger a draw before
the new offset arrives. Viz waits for a frame or a no-change reply from
each producer, subject to a deadline. The [display worker](../../../crates/browser/browser_window/src/controller/display.rs)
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

UIUpdateLink starts one browser frame at `afterCADisplayLinkDispatch`.
The main thread can wait briefly at `beforeCATransactionCommit`.
The worker can finish the frame independently.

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
  attempt. A touch batch requests an impl frame directly. Routing that request
  through `SetNeedsAnimate` also scheduled document work on every contact.
  When input interrupts a fling, cc can still keep a `LATE` deadline open
  for a possible new tree. With no draw scheduled, the window releases UIKit
  once each expected Page has replied or reported that its input left the
  active tree idle. This preserves Viz's real acknowledgements and deadlines.
  Animation-only frames still wait for the document.
  Waiting for a queued main-thread assignment would block the very thread
  needed to run it. The callback takes the latest complete image directly.
- **Bound the cost.** For each dispatched UIUpdateLink frame, wait once
  until the earlier of 1 ms before UIKit's completion
  deadline and 75% of the estimated period after the pulse (6.25 ms at
  120 Hz, capped at 12.5 ms). The OS can resume the
  thread later. On expiry, take what's ready and leave late delivery queued.
  iOS 16 and 17 use CADisplayLink without this pre-commit wait.

**Observed with the first wait/wake implementation.** Feed image 1981,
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
339 moved within one device pixel of UIKit. For those 342 updates, the
median age of the last touch sample was 9.93 ms at window dispatch and
12.84 ms at layer assignment. The first interval was shared by both sides.
Neither timestamp measures when the screen changed.

**Lift exposed a gap in that measurement.** The original wait depended on
the pan still being recognized. The last touch cleared that flag before
the pulse, even when a final movement was pending. In the same 41 drags,
all 36 moving lift updates skipped the wait. In every case the worker
submitted after the post-commit callback. The next update could replace
that image before CA sent it. We now arm the wait independently of gesture
state. The effect at lift still needs a new recording.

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

Both used an iPhone 14 Pro and the Iteration Probe. They predate the
raw-touch refactor and the change to wait on lift. Join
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
