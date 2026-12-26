# Why did Rechrom scrolling shake, then feel one frame late?

**Two effects were visible on the iPhone 14 Pro.** With independent Metal
presentation, small scroll steps sometimes stayed on screen twice as long
as large ones. With asynchronous IOSurface delivery, motion could look
regular while following the finger one refresh late. The two paths missed
different opportunities to present a frame.

**Current result.** In 41 manual Scroll Probe feed drags, the iOS adapter
assigned all 342 available images before UIKit committed that update.
Seven of 349 moving updates had no new image, including three first
movements. We still need display evidence to quantify the improvement
on screen and in the standalone browser.

## Why the Metal image shook

A minimal app moved bands at 420 pt/s behind UIKit cards. Only the cards'
motion changed. With still cards, all 708 adjacent image pairs advanced
one model tick per refresh. With moving cards, the worker kept the newest
tick while waiting for a drawable. All 548 pairs alternated out of phase.

| Pairs | Model step | Expected movement | Time between displayed images |
| ---: | ---: | ---: | ---: |
| 275 | 8.34 ms | 3.50 pt | 16.68 ms |
| 273 | 16.68 ms | 7.01 pt | 8.34 ms |

**Observed.** Throughput fell from 119.91 to 79.84 images/s. Median GPU
time changed from 1.31 to 1.40 ms. The worker got the reusable drawable
about one refresh later. GPU completion, surface reuse and presentation
are separate events.

**Inferred.** Direct display can keep the original surface in use during
scanout. Compositing into another surface can allow earlier reuse. In a
separate run, declaring the same pixels nonopaque selected composition
and restored regular intervals. Opaque frames also ran smoothly when the
display rejected direct presentation. Opacity alone cannot predict cadence.
The precise server decision that delayed reuse remains open.

## Why the smooth path lagged

On the feed, UIKit committed the native offset before the worker finished
in **597 of 597** comparable updates. From the UIUpdateLink pulse, median
time to commit start was 0.015 ms and time to image completion was 3.327 ms.
596 assignments beat UIKit's completion deadline, but the app sent no
further update before the next regular commit. In 534 pairs we could
associate with display swaps, the swaps were consecutive, usually 8.34 ms
apart. The remaining 63 pairs were unresolved.

Time runs right from the pulse. The second row shows the intended submission.

```text
Before   pulse -> commit N (native) -> assign -> commit N+1 (Rechrom)
After    pulse -> wait for worker   -> assign -> commit N (both)
```

## What changed

On iOS 18+, [RCSurface](../../../crates/platform/platform_ios/ios/RCViewController.m)
uses UIUpdateLink and waits once, if needed, in `beforeCATransactionCommit`.
The [window](../../../crates/browser/browser_app/src/window_runtime.rs)
signals completion after the display worker returns or when all expected
pages have replied without damage. The [iOS adapter](../../../crates/platform/platform_ios/src/display.rs)
matches the source timestamp so a late signal cannot release a newer tick.
The main thread [takes the latest complete IOSurface](../../../crates/platform/platform_ios/ios/RCIOSurface.m)
directly. Late images retain queued delivery. No nested RunLoop, forced
flush or change to scroll physics is required.

| Moving drag updates | Median | P95 | Maximum | Timeouts |
| ---: | ---: | ---: | ---: | ---: |
| 349 entered the condition wait | 2.673 ms | 3.390 ms | 3.879 ms | 0 |

Signal to return took a median 4.5 microseconds, included above.
**Remaining risk at gesture start.** Across 3,469 pre-commit samples
after first contact, 20 waits timed out before the first measured drag
movement of their gesture. None yielded an image. Median elapsed wait
was 7.036 ms, 0.792 ms beyond the requested cutoff. Check whether a
producer owed an image before waiting on these updates.

**Acceptance.** Compare absolute touch-to-visible time on both sides.
Delaying UIKit can also make the two sides align. Check first movement,
sustained drag and reversal in feed, heavy and an embedded browser. Track
P95 motion gaps, repeats and local jumps alongside latency.

<details>
<summary>Controls, alternatives and reverse-engineering evidence</summary>

- **Other motion.** A repeating server animation produced 60 Metal images
  in 90 swaps without a new app transaction. A still overlay produced 90.
  Two browser Pages can share a single output. Count changing system
  layers when comparing a browser with a [game canvas](https://github.com/godotengine/godot/blob/4.8-stable/drivers/metal/rendering_context_driver_metal.cpp#L115-L265).
- **Independent presentation.** ImageQueue can sample an image after a
  UIKit transaction reaches the server. In p6, 265 matched images trailed
  their originating UIKit tick by one swap and 275 by two. In r2, all
  1,246 matched nonopaque images trailed by one. Neither worker-side
  `nextDrawable` nor a Metal scheduling acknowledgement holds UIKit open.
- **Clock choice.** A single-source CAMetalDisplayLink browser trial
  recorded 119.7 acquisitions, 113.0 requests and 58.3 displayed surface
  changes per second over 15 seconds. Opacity also changed from baseline.
  The trial cannot establish an API frame-rate cap.
- **Transaction nesting.** A nested `CATransaction.commit` normally pops
  one level. An outer dirty commit can send the changes. In an earlier
  explicit-commit build, short handoffs coincided with Probe label updates.
  Transaction depth was unmeasured. The current view disables only the
  `contents` action and lets UIKit commit.
- **Other engines.** [Flutter's prototype](https://github.com/flutter/flutter/pull/193073)
  processes Flutter tasks while delaying the commit. The iOS 26.2 SDK
  (`UIKit/UIUpdateActionPhase.h`, lines 14-33) permits bounded waits for
  essential work and excludes nested RunLoops in update phases.
  [WebKit](https://github.com/WebKit/WebKit/blob/30221bde4cea6f77cd5cbc3516b42265d24f2045/Source/WebKit/UIProcess/API/ios/WKWebViewIOS.mm#L234-L266)
  moves existing content in a native scroll view while new tiles arrive.
  Rechrom would need independent positioning for page content and chrome.

**Verified in device QuartzCore.** arm64e 23E261, UUID
`30C55B7E-F895-3BF6-AED1-290FC86E220D`, unslid virtual addresses.
`finish_update` retains the detached surface at page +0x10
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
<summary>How to audit the timing</summary>

- **Metal.** iPhone 14 Pro, iOS 26.4.2 (23E261), synthetic motion.
  In p6 cycles 3-15, start at tick 22 and pair consecutive positive
  `presentedTime` values within each cycle. For reuse, follow the same
  IOSurface three submissions apart. Relative to the replacement image,
  median acquisition moved from -7.905 ms (701 still) to +0.383 ms
  (527 moving). Match drawable times to unique swap times within 1 us.
  The repeating-animation control used p1 ticks 70-159. The nonopaque
  comparison used r2 cycles 2-14 from tick 22.
- **Earlier feed.** Iteration Probe `3D5C1A9D-0EA6-3017-B701-BBC373CAFF4F`.
  Four of 601 updates lacked submissions. Join CA begin arg3 to swap arg2,
  then verify context sends and receipts by transaction ID. 151 pairs
  had unique markers and 383 depended on chronological ordering. These
  identify system swaps with layer membership inferred from app state.
- **Wait/wake feed.** Iteration Probe `832FCD85-AA97-3B4D-AAA8-1DD5EE2DEABF`,
  iOS 26.4, engine trace off. Join [Probe events](../../../tools/ios_scroll_probe/README.md#from-touch-samples-to-the-display)
  by model time on the host clock. Require dragging, native movement, a
  recognized move within 8.34 ms before the tick and the following update
  within 17 ms. Match one submission before the earlier of next tick and
  next update's post-commit callback. Check its sequence at pre-commit.
  In 339 of 342 matches, displacement differed by at most one device pixel.
  This checks movement only. Wait time includes lock reacquisition.

The [original investigation at 5c7832551](https://github.com/rechrom/rechrom/tree/5c78325517e1ed867dec767834a8f27c7281c268/docs/logs/ios)
preserves the detailed matching rules, example timelines and binary
addresses for the earlier builds.

</details>
