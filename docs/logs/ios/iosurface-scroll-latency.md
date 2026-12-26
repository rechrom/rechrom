# Why does smooth IOSurface scrolling follow a drag one update late?

**Before wait/wake.** UIKit committed the native scroll before Rechrom finished
drawing in all 597 comparable finger-down updates on the iPhone 14 Pro
Scroll Probe feed. After the UIUpdateLink pulse, the median time to
commit start was **0.015 ms**. The image took **3.327 ms**. Even though
596 images reached `layer.contents` before UIKit's completion deadline,
the app had already sent that update.

**Inferred impact.** In 534 associated pairs, the two transactions
reached consecutive display swaps, usually 8.34 ms apart. A steady
one-refresh delay can still look smooth. The trace does not establish
physical scanout time or the delay in the standalone browser.

**After wait/wake.** In 41 manual feed drags, 342 of 349 moving updates
had a new image. All 342 reached the layer inside the same pre-commit
callback. Seven had no new image, including three first movements.
The extra update at assignment is gone for the matched images. Actual
display timing still needs a swap trace.

## Decision for Rechrom

**Keep the browser core asynchronous. Bound the wait for a frame in
the iOS output adapter, just before Core Animation (CA) commits.**
The effect on visible latency remains unverified.

iOS 18+ implementation, time runs right. The vertical arrow is a wakeup.

```text
UIKit   pulse -> beforeCATransactionCommit [wait if needed] -> assign -> commit
                                                       ^
worker  receive -> scroll -> composite -> draw -> publish IOSurface
```

[RCIOSurface](../../../crates/platform/platform_ios/ios/RCIOSurface.m)
publishes the image before the display worker signals completion.
The [iOS adapter](../../../crates/platform/platform_ios/src/display.rs)
matches the exact tick and assigns `layer.contents` on the main thread.
Waiting for a queued main-thread callback would stall until timeout.
The iOS 26.2 SDK
(`UIKit/UIUpdateActionPhase.h`, lines 14-33) explicitly permits a bounded
wait for essential work and excludes nested RunLoops in update phases.

A no-damage reply from the window or cancellation releases the wait.
[Timeout](../../../apps/rechrom_ios/README.md#how-a-frame-reaches-the-screen)
preserves asynchronous delivery. The measured 5.460 ms margin to the
completion deadline cannot establish a safe wait budget.

**Acceptance.** Compare against asynchronous delivery with the same
input and rendering. Require earlier visible Rechrom motion without
delaying the native view or worsening p95 motion gaps or repeats.
Check first and sustained drags in feed, heavy and the browser. Both
sides can align simply because UIKit moved later.

<details>
<summary>Wait timing and sampling criteria</summary>

Same phone, iOS 26.4, Iteration Probe UUID
`832FCD85-AA97-3B4D-AAA8-1DD5EE2DEABF`, engine trace off. Join
`frameWait`, `tick` and `commit` by model time on the host clock. Require
a moving native offset, dragging, a recognized move from this gesture
within 8.34 ms before the tick and the next post-commit callback within
17 ms. Match one submission before the next tick or post-commit callback
of the next update, whichever comes first. Verify its sequence at the
end of the pre-commit drain. In 339 of 342 matches the two displacement
deltas agreed within one device pixel.

All 349 entered the condition wait. Median elapsed time was 2.673 ms,
p95 3.390 ms, maximum 3.879 ms, zero timeouts. Median signal to return
was 4.5 us, included in the wait. The wait includes lock reacquisition.

Across 3,469 pre-commit samples from the first contact, 20 timed out.
All preceded the first measured drag displacement in their gesture.
None produced a new image. Median wait was 7.036 ms, overshooting the
requested cutoff by 0.792 ms. One post-commit callback ran 0.070 ms
past UIKit's deadline. Avoid waiting on an input-only update without
a producer. A missing image alone does not establish why it was absent.

</details>

<details>
<summary>Earlier trace evidence, frame example and matching method</summary>

## One movement through two updates

Image 2528, gesture 29, both deltas -61 device pixels. Times increase down
in ms from the last UIKit touch sample used as the reference. Arrows mark
transaction flow. The assignment of visible content to swaps is inferred.

```text
   ms     App / layer model                  Render server / display
  0.000   UIKit sample
  9.911   window delivery
 10.071   recognized pan
 10.088   UIUpdateLink pulse
 10.101   CA 2732 starts, native moved
          right still holds 2527
 10.314   CA 2732 ends -------------------> 12.465 last receipt
 13.162   worker finishes 2528
 13.208   queues delivery
 13.225   layer.contents = 2528
          | 5.215 ms until next commit
 18.440   CA 2733 starts, right has 2528
 18.497   CA 2733 ends ---+
 18.667                   |                  render for 2732
 19.124   earlier update's deadline
 20.754                   +--------------->  last receipt for 2733
 27.009                                      render for 2733
 35.804                                      swap 7952687 (native move)
 44.144                                      swap 7952688 (right move)
```

The two commits can carry different generations of multiple layers. Each
swap covers the whole display. The trace has no per-layer image number at
scanout. The second app commit can even start before the server renders
the first, as above. Its **receipt** can still come later.

## Where the time went

Medians of paired differences, measured separately. Do not add medians.

| Interval | Median ms | N |
| --- | ---: | ---: |
| Window delivery to first commit start | 0.262 | 597 |
| Recognized host pan to first commit start | 0.036 | 597 |
| UIUpdateLink pulse to first commit start | 0.015 | 597 |
| Pulse to image finished | 3.327 | 597 |
| Pulse to contents assigned | 3.395 | 597 |
| Worker handoff to contents assigned | 0.017 | 597 |
| Assignment to next commit start | 4.999 | 597 |
| Assignment to completion deadline | 5.460 | 597 |
| Assignment to first associated server render start | 5.016 | 534 |
| Reference touch sample to first associated swap | 35.796 | 534 |
| Same sample to second associated swap | 44.136 | 534 |

Even the earliest image completion was 0.409 ms after the first commit
ended. A pulse at window delivery would typically buy only 0.244 ms.
In a separate earlier portion of the recording, none of 82 traced update
completions preceded the pre-commit callback. The engine trace ring filled
before the system capture. Those events cannot be joined to these 597
images. The common sample clock does not measure physical touch onset.

**Verified mechanism.** [RCViewController](../../../crates/platform/platform_ios/ios/RCViewController.m)
starts work at `beforeCADisplayLinkDispatch`. [RCIOSurface](../../../crates/platform/platform_ios/ios/RCIOSurface.m)
queues main-thread delivery, assigns contents and lets CA submit the change.
Core Animation [normally defers changes made after the regular flush](https://developer.apple.com/documentation/uikit/uiupdateactionphase/aftercatransactioncommit)
to the next update. The [completion deadline](https://developer.apple.com/documentation/uikit/uiupdateinfo/completiondeadlinetime)
does not trigger another flush. Disabling implicit animation controls
interpolation. It does not change the submission boundary. The small
handoff cost and the observed order rule out main queue delay as the
usual cause here. This path has no CAMetalLayer drawable acquisition.

A stable one-update offset can preserve every motion interval. See the
[older explicit-transaction build](iosurface-transaction-timing.md) for
a different question about irregular handoff. Its traces do not establish
that the smoothness improvement and this latency have identical causes.

## How to audit the inference

Manual iPhone 14 Pro, iOS 26.4.2 (23E261), Iteration Probe UUID
`3D5C1A9D-0EA6-3017-B701-BBC373CAFF4F`, local instrumentation over
`99c16eb03`. See the [Probe events](../../../tools/ios_scroll_probe/README.md).
The Instruments save failed. The recovered kernel recording retained
all 223,251 CA events through filtering and import. Use the time-info
origin and 125/3 ns per hardware tick for this capture.

1. Restrict drag-to-release updates to the 36 s overlap. Require native
   movement, a tick with matching model time, a recognized pan from that
   gesture within 8.34 ms before the tick, and a following update within
   17 ms. Four of 601 updates lacked a submission (gesture 99). For the
   other 597 across 87 gestures, take the sole worker submission before
   the earlier of next tick and next post-commit callback. Compare
   successive decoded image offsets with native offsets at 3x. No shift
   or displacement filter. 595 matched exactly and 596 within one pixel.
   Image 5614 moved 1 px against 22 px. Agreement alone says nothing
   about display timing.
2. Bracket each app commit with the Probe callbacks. Match the app thread's
   CA begin event `0x31ca0005` arg2 to Instruments transaction ID. Match
   context send `0x31ca01dd` (arg1 context, arg3 transaction) to receipt
   `0x31ca0034` (arg1 PID, arg2 context, arg3 transaction). Context
   multisets agree for all 3,739 transactions. Each movement's two
   commits have consecutive IDs. The next pre-commit shows the new image
   in 596 cases, with a clean predecessor in 595. Image 3048 arrived
   after both commits and 3049 replaced it by the following pre-commit.
3. Join begin arg3 to the frame-begin field of swap `0x31ca002c` (arg2).
   Check swap ID and time against Display Surface Swap and Frame Lifetimes
   within 1 us. Require old then new image at pre-commit, receipt before
   server render and render before swap. In 151 pairs both markers were
   unique, including 22 first movements and 129 later ones. All 151 had
   a matching input timestamp on the first transaction.
4. For repeated markers require equal numbers of commits and swaps,
   a single origin thread, chronological pairing and the next receipt
   after the preceding render began. Check the first render after each
   receipt independently. The expanded set includes 77 first movements
   and 457 later ones across 85 gestures. In 404 of 534 the first CA
   input timestamp exactly matched the reference. CA can retain earlier
   input times. Treat this wider association as weaker evidence.
5. No gap or adjacency filter. 533 differences rounded to 8.34 ms and
   one to 20.85 ms (2500). All 534 swap ID differences were one.
   Leave the other 63 unscored. Even a unique match identifies system
   swaps, with layer membership inferred from app state. The method
   conditions on two distinct associated swaps and cannot estimate the
   prevalence of merged transactions or prove physical scanout.

**Selection check.** Ignore the frame markers and look up the first
server render beginning after the last receipt of each transaction.
Across all 597 pairs the IDs differed by one in 595 and were equal in
two (2502, 3966). This measures the earliest observed opportunity only.
It does not assign a display timestamp to those two or to any other
unresolved pair.

**Binary cross-check.** Simulator QuartzCore arm64 26.3 (23D8133),
UUID `700E2DC3-E60D-3E4B-BE20-47CEC367F4BF`, image-relative offsets.
`CA::Transaction::commit()` at 0x128880-0x1288c0 reads input time
(+0xc0), transaction ID (+0xc8) and frame begin (+0xb0).
`set_frame_begin_time` at 0x1292d4 and `set_frame_input_time` at
0x12b988 preserve earlier nonzero times. `CA::Context::commit_transaction`
at 0xfaad4-0xfab04 uses +0xc8 for the context event. This explains why
a timestamp can repeat. The device ran another build. The event joins
above check this interpretation against the device data.

**Why a second flush is uncertain.** In the 534 pairs the shortest
observed gap from assignment to server render was 0.468 ms. A manual
[flush](https://developer.apple.com/documentation/quartzcore/catransaction/flush%28%29)
can submit unrelated UIKit changes. Even an early server receipt does
not establish that both transactions will share a swap.

</details>

See [Flutter and WebKit drag timing](flutter-webkit-drag-timing.md) for
Flutter's nested loop and the alternative of moving retained pixels.
