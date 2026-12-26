# Why can a single Metal canvas look smooth while mixed motion stutters?

**Observed.** The old Rechrom Metal output sustained 119.91 images/s with
4.61 ms median drawable wait while the surrounding UIKit cards stood still.
Moving the cards produced 79.84 images/s in the same p6 recording. In p1,
even a repeating Core Animation animation with zero new app transaction
sends in the measured window reproduced the alternating cadence. This
rules out a per-refresh app transaction as a prerequisite. The internal
policy deciding when a drawable is offered again remains open.

## What game engines actually do

**Verified in source.** A game can render its world, HUD and controls into
one changing surface. A UIKit host can remain in place throughout. The
ordinary Metal paths still use the same public drawable pool.

- [Godot 4.8's Apple view](https://github.com/godotengine/godot/blob/4.8-stable/drivers/apple_embedded/godot_view_apple_embedded.mm#L218-L282)
  can drive drawing with CADisplayLink. Its
  [Metal surface](https://github.com/godotengine/godot/blob/4.8-stable/drivers/metal/rendering_context_driver_metal.cpp#L115-L265)
  gets a drawable on demand and schedules presentation, optionally with
  a minimum duration. A minimum duration cannot promise an earlier image.
- [SDL GPU's Metal backend](https://github.com/libsdl-org/SDL/blob/c7d312e3b2b3fc5cd68019c9e511631fc4ed1f25/src/gpu/metal/SDL_gpu_metal.m#L4458-L4491)
  checks work in flight and calls nextDrawable. Its
  [ordinary submission](https://github.com/libsdl-org/SDL/blob/c7d312e3b2b3fc5cd68019c9e511631fc4ed1f25/src/gpu/metal/SDL_gpu_metal.m#L4654-L4683)
  uses presentDrawable. GPU fences track command work. Drawable availability
  also depends on the display system.
- Apple documents [waiting for a drawable](https://developer.apple.com/documentation/quartzcore/cametallayer/nextdrawable%28%29)
  and shows [uneven game presentation](https://developer.apple.com/videos/play/wwdc2018/612/).
  Those examples establish the general risk. The specific timing below
  comes from our own reproduction.

## Can the app's transaction alone explain the change?

The historical iPhone 14 Pro recordings used iOS 26.4.2 (23E261).
The minimal app in p1 used UIUpdateLink, a worker retaining the latest
pending tick, an opaque full-width CAMetalLayer, presentsWithTransaction
off and independent command buffer presentation. The worker used a model time selected
before acquiring a drawable. It prepared bands at 420 pt/s and
waited until the configured preparation target if early. G replaced the
blit with a GPU clear. These are synthetic workloads without browser layout,
gameplay or real touch input.

**Observed.** Each row covers 90 system swaps, from UI tick 70 inclusive
to tick 160 exclusive within a p1 cycle. Starting at 70 leaves the transition
and two residual K transactions near ticks 61 and 62 outside the window.
CA counts app transaction sends. Each row has the same number of server
receipts as sends. Acquisitions, present requests and distinct positive
presentedTime samples also agree in count within each window. Counts are
independent per event stream. The three time columns are medians in ms.

| Cycle | Other motion / Metal work | CA | New images | Get vs Y | GPU | Submit to shown |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 13 C | Still / blit | 0 | 90 | -7.917 | 1.456 | 24.499 |
| 14 K | Repeating CA animation / blit | 0 | 60 | +0.381 | 1.369 | 24.531 |
| 15 K | Repeating CA animation / blit | 0 | 60 | +0.384 | 1.389 | 24.537 |
| 16 A | Per-tick UIView transform / blit | 90 | 60 | +0.369 | 1.362 | 24.552 |
| 17 A | Per-tick UIView transform / blit | 90 | 60 | +0.388 | 1.335 | 24.542 |
| 8 G | Per-tick UIView transform / clear | 90 | 90 | +0.389 | 0.830 | 16.213 |
| 9 G | Per-tick UIView transform / clear | 90 | 90 | +0.378 | 0.799 | 16.201 |

K installs a repeating translation on the card layer. The server can
continue animating without fresh app transactions. Across both K cycles
from tick 22 onward, 198 images came from 296 ticks. The 196 within-cycle
intervals split evenly between one and two refreshes (79.94 images/s).
The slower cadence survives including the residual transactions.

## How the three surfaces set the pace

Follow the verified surface order X, Y, Z, X'. X' reuses X's storage.
Time increases to the right. Zero is when Y replaced X on screen. A
negative get time means the app could queue X' before that replacement.
The [earlier GPU timeline](metal-drawable-recycling.md) distinguishes
getting the drawable from starting a write to its backing storage.

```text
          get X'        Y shown      X' shown     Two image intervals
C         -7.92 ms  ->  0        ->  +16.68 ms    2 refreshes
K, A                    0  -> get at +0.38 ms
                           ->        +25.02 ms    3 refreshes
G                       0  -> get at +0.38 ms
                           ->        +16.68 ms    2 refreshes
```

C and K had almost identical submit-to-display times. In K the later get
moved submission by a refresh. In G the shorter submission-to-display
interval made up the difference. Thus per-tick transactions alone are
also insufficient to predict the slowdown. G demonstrates the shorter interval
in this recording only. Another clear run (p4 G)
averaged 79.75 images/s with 24.61 ms median submit-to-display. In p4 S,
copying only one row reduced median GPU time to 0.010 ms and still gave
79.94 images/s. S measured cadence only, with deliberately incomplete
pixels.

## Why the motion shook

**Observed.** In p6 cycles 3 through 15, take ticks from 22 onward and
form adjacent positive presentation pairs within each cycle. All 708 C
pairs advanced one model tick in one display period. In A all 548 pairs
had opposite short and long intervals. At 420 pt/s the implied motion was

```text
Pairs   Model time advanced   Nominal displacement   Time between images
  275           8.34 ms              3.50 pt                 16.68 ms
  273          16.68 ms              7.01 pt                  8.34 ms
```

These are model displacements, without pixel rounding. The worker kept
the latest pending tick while blocked. A smaller step arrived after a
longer hold and a larger step after a shorter hold. Median GPU duration
was 1.31 ms in C and 1.40 ms in A. The submit-to-display median was
24.55 and 24.54 ms respectively. A separate hidden-cards run (p5 X)
had 194 intervals, all one refresh, and 4.58 ms median drawable wait.

## Trace checks and limits

For p1, join app and server CA events by context and transaction ID.
All 3,093 sends matched, with one additional receipt across the recording.
The recorded clock runs at 24 MHz. Use the swap timestamp in the server
event payload and match each positive presentedTime to a unique swap
within 1 microsecond. Verify surface ID and the three-surface rotation.
Instruments marked every matched image with an available classification
in the table as Direct. Five cycle 14 images lacked a matching classification.
The Direct label alone does not distinguish these cadences.

**Inferred.** Keeping all motion in one surface can avoid the second
independently changing layer in this reproduction. A game with native
overlays can encounter different conditions. Neither engine source nor
these recordings establish a general fullscreen guarantee, an advantage
for a particular display link, or an iOS scheduling exception for games.

**Open.** Identifying the internal decision requires correlating the
actual per-image release dependency and presentation target with the
server branch on the affected swaps. The trace establishes when the
app got storage and when pixels appeared. It cannot distinguish every
reason for that timing. Count independently changing system surfaces
when evaluating embedded Rechrom. Two logical Pages can share one output.
The current IOSurface contents path has a separate transaction handoff.
