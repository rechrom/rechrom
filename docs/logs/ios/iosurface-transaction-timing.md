# Does returning from CATransaction.commit mean the frame was sent?

**Verified in QuartzCore.** An ordinary nested commit pops a level without
sending the image. A dirty outermost commit can send it before returning.
**Inferred for the explicit-commit build.** Updating two diagnostic labels after UIKit's
flush likely switches the browser between these paths every four or five
updates. The recording has no per-image send or scanout timestamps.

## Which interval did we measure?

One manual feed session on an iPhone 14 Pro running iOS 26.4, Iteration
build, 14 gestures, optional tracing off. The local arm64 Probe image has
UUID `830B2E18-5C9E-3C54-A04D-BCB4D9CAD19D`. Times use the monotonic host
clock. The [output](../../../crates/platform/platform_ios/ios/RCIOSurface.m)
records `submit` at worker handoff. In `-[RCIOSurface deliver]` the calls
to `begin`, `setContents:`, `commit` and `finish:` are at unslid addresses
`0x100010aa4`, `0x100010ac0`, `0x100010ac8` and `0x100010af0`. The last
one records `unavailable` after recycling. This interval includes dispatch
and bookkeeping. It does not isolate time inside `commit`.

All 1,856 submissions have a matching post-commit callback. Select the
second of two consecutive valid submissions in the same nonzero gesture
when the decoded offset changes by at least six device pixels. For these
1,589 samples the median time from `unavailable` to the current update's
[completion deadline](https://developer.apple.com/documentation/uikit/uiupdateinfo/completiondeadlinetime)
was 5.656 ms. The deadline concerns submission to the render server.
The CSV only timestamps the return path in the application.

## How the same calls can follow two paths

Time runs down. The label branch assumes no other intervening flush.

```text
             No open transaction        Label changes after UIKit flush
UIKit        afterCATransactionCommit   afterCATransactionCommit
Probe                                   setText -> implicit level 1
Rechrom      begin -> level 1           begin -> level 2
             setContents                setContents
             commit -> encode/send      commit -> back to level 1
             unavailable                unavailable
UIKit                                   later flush -> encode/send
```

**Verified in the binary.** All device addresses below are unslid,
QuartzCore arm64e 23E261, UUID `30C55B7E-F895-3BF6-AED1-290FC86E220D`.

- `+[CATransaction begin]` at `0x183f74644` pushes one explicit level.
  `+[CATransaction commit]` at `0x183f644e8` reaches `Transaction::pop`.
  The old depth of one takes `0x183f64560` to `Transaction::commit`.
  A deeper pop normally only frees the level. One exception at
  `0x183f64598` checks for a pending flush as nesting returns to one.
  `Transaction::flush` at `0x183f6dc28` can set that pending bit.
- For a dirty remote context the call at `0x183f6559c` enters
  `Context::commit_transaction`. The call at `0x183f3c50c` goes to
  `Render::Encoder::send_message`, then `Render::Message::send_message`
  at `0x183f8bdb8`. The call at `0x183f8be08` has Mach send arguments.
  The matching simulator call at `0x1e6908` resolves to `_mach_msg` via
  stub `0x2b903c`. A send does not acknowledge display.
- A dirty layer can open an implicit transaction. Follow `setNeedsDisplay`
  at `0x183f73450` through `setNeedsDisplayInRect:`, `Layer::mark` and
  `Layer::thread_flags_`. At depth zero `0x183f57424` calls
  `ensure_implicit`, which pushes a level and sets bit 0 at offset 0xcc.
- `flush_as_runloop_observer` at `0x183f74408` checks bit 3 at that offset.
  When set, the regular run-loop observer passes 1 and skips this flush.
  UIKit's `flushAsRunLoopObserver` at `0x183f7d6f0` passes 0 instead.

**Cross-check on Simulator.** arm64 26.3 build 23D8133, image-relative
addresses. UIKitCore UUID `F305BAE9-D353-3315-B495-FF836066D169`,
QuartzCore UUID `700E2DC3-E60D-3E4B-BE20-47CEC367F4BF`. The UIKit image
is from a different OS build. Its path is supporting evidence only.

- `UILabel setText:` at `0x16baef4` reaches `_invalidateLabelDisplay`
  for changed content. At `0x16b5ac0` it calls the superclass implementation
  of `setNeedsDisplay`. UIView forwards to the layer at `0x176a4f4`.
- The update scheduler installs an implicit transaction handler and sets
  both observer-disable flags at `0x10c61cc` through `0x10c61e4`. The
  handler at `0x10c76c0` marks update input changed. The regular update
  sequence calls the UIKit flush at `0x10c78d4`, then the observer-style
  flush at `0x11aa92c`. Returning to the run loop alone need not flush.

## What changes if the layer is marked before begin?

**Verified in source.** [FlutterMetalLayer.mm, lines 325–364](https://github.com/flutter/flutter/blob/df2f99c347cf048153998a8066f9884c18d8ab36/engine/src/flutter/shell/platform/darwin/ios/framework/Source/FlutterMetalLayer.mm#L325-L364)
calls `setNeedsDisplay` **before** the explicit transaction on the main
thread. The recorded Rechrom build started with `begin`. The [original review](https://github.com/flutter-team-archive/engine/pull/48226)
expressed uncertainty about the call's effect on dropped frames.

**Verified in device QuartzCore above.** On the ordinary layer path with
the 0x60000 mask clear, two separate pieces of state change.

1. At `0x183f72a8c` through `0x183f72a94`, `setNeedsDisplayInRect:` calls
   `mark` with 0x100 for this layer and 0x200 for ancestors. On the first
   mark with no transaction, the slow path at `0x183f5afc0` reaches
   `ensure_implicit`. It pushes a level at `0x183f5676c` and invokes the
   registered handler if present at `0x183f56794`.
2. `setContents:` clears 0x100 at `0x183f721ac` without popping that
   transaction. `needsDisplay` reads this exact bit at `0x183ff7c3c`.
   The display pass supplies masks 0x100 and 0x200 at `0x183f7aca4`.
   `collect_layers_` tests the first at `0x183f78a90` before adding this
   layer for display. A parent traversal can remain pending even when
   the layer itself no longer needs redrawing.

```text
No transaction on entry, ordinary path, numbers are nesting depths
Flutter    mark 0 -> 1    begin 1 -> 2    contents    commit 2 -> 1
Rechrom (recorded)        begin 0 -> 1    contents    commit 1 -> 0
```

**Inferred.** This order can make the Flutter handoff less dependent on
unrelated UIKit mutations. It can also defer delivery. The code provides
no guarantee of joining a particular UIKit update.

## Evidence of a periodic change

[ProbeController](../../../tools/ios_scroll_probe/Probe.m) calls
`displaySample:` from `afterCATransactionCommit`. In feed mode it writes
two labels whenever at least 1/30 second has elapsed since the last write.
The CSV `commit` time is sampled before this check. It is a UIKit phase
observation, distinct from the worker's submission and the CA send.

Sort by event time. Assign each row to the most recent `tick` (zero-based).
Replay the label gate on all `commit` timestamps, including the cached
idle one. The prior label time is unknown. Taking each of the first six
callbacks as the first refresh yields identical decisions after tick 149.
Exclude that prefix and require a following UIKit callback. This leaves
1,472 moving samples. All 329 inferred refreshes change a displayed value.

| Median or count | Label refresh inferred | Other updates |
| --- | ---: | ---: |
| Moving samples | 329 | 1,143 |
| Handoff to post-commit callback | 10.67 us | 59.79 us |
| Same interval under 20 us | 306 | 11 |
| Following tick to following UIKit callback | 689 us | 208 us |

When label writes were five ticks apart, 154 pairs contained eligible
samples on both the fourth and fifth ticks. The short interval occurred
on 2 fourth ticks and 143 fifth ticks. The effect follows the label gate
even as its phase changes. The 20 us split describes this recording only.

**Inferred.** A label invalidation can leave a parent transaction open.
The right-hand update then returns quickly and may travel with the next
UIKit update. In the label group the next UIKit post-flush callback was
a median 5.401 ms after `unavailable` and only 0.236 ms before the old
deadline. In 40 cases it followed that deadline. Those callbacks occur
after the flush, so this count cannot establish deadline misses. Alternating
delivery paths could cause uneven pacing even with regular worker output.

**Open.** No transaction depth, send timestamp, server latch or actual
presentation was recorded for this session. The following UIKit work also
includes label drawing. To isolate the effect, keep output and input unchanged
and move only the label writes before UIKit's ordinary commit. Compare actual
surface presentation intervals. The standalone browser lacks these labels.
This observation alone does not establish a browser-wide regression.

## Change after the recording

The browser and Probe now assign `contents` directly on the main queue.
[RCSurface](../../../crates/platform/platform_ios/ios/RCViewController.m)
returns `NSNull` for the backing layer's `contents` action and delegates
all other actions to UIKit. A changed image joins an existing transaction
or starts an implicit one. Delivery requests no redraw and issues no
explicit commit or flush. The Probe label timing is unchanged.

In this version, `unavailable` follows assignment and recycling. It can
precede even the first attempt to send the image. Compare the two builds
using displayed pixels or server presentation times. Check both cadence
and input latency since a later flush could add a refresh of delay.
