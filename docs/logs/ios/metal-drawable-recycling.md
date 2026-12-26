# Why can a fast Metal frame appear a refresh late?

**Observed.** In a 120 Hz iPhone recording, moving UIKit cards over an
opaque Metal layer shifted drawable acquisition and submission by about
one refresh. At two transitions the GPU finished the new work at nearly
the same time as before, yet the result appeared 8.34 ms later. The trace
locates the delay before submission. The exact reason the system held the
drawable remains open.

## Setup

The historical p6 workload used an iPhone 14 Pro running iOS 26.4.2
(23E261). A minimal app drove a worker through UIUpdateLink and the
[Rechrom Metal output path](../../../crates/platform/platform_ios/ios/RCMetal.m).
The worker drew horizontal bands at 420 pt/s without browser layout, scroll
physics or a native position feed. The comparison changed the transform of
the UIKit cards. The Metal layer stayed opaque and full width.

```text
Front view                         Layer order, front to back

+-------------+-------------+      +-------------+
| UIKit cards | Metal bands |      | UIKit cards |   still (C) or moving (A)
| with gaps   | in motion   |      +-------------+
+-------------+-------------+      +---------------------------+
                                   | Full-width CAMetalLayer   |
                                   +---------------------------+
```

The two visible halves overlap in layer space. The regular browser's controls
and document are [Rechrom Pages](../../../apps/rechrom_ios/README.md).
Counting Pages alone cannot establish the same UIKit overlay arrangement.

## Evidence

Follow one IOSurface across reuse. X is the old image, Y the next Metal
image that replaces it, and X' the new content written into X's surface.
Time zero is Y's recorded presentation. All times below are milliseconds.
The diagram shows event order for ticks 1129 and 1130, with time increasing
to the right. Spacing is schematic.

```text
                            Y presented
                                 |
1129  wait -> get X -> submit    | -> GPU starts -> ends -> X' at +16.68
1130  wait ----------------------|-> get X -> submit -> GPU -> X' at +25.02
                                 0
```

| p6 tick | Wait starts | Get X | Submit | GPU starts | GPU ends | X' shown |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1129 | -12.961 | -7.829 | -7.797 | +0.796 | +2.041 | +16.680 |
| 1130 | -12.414 | +0.324 | +0.364 | +0.823 | +2.007 | +25.020 |
| 1975 | -12.542 | -7.828 | -7.797 | +0.804 | +2.112 | +16.680 |
| 1976 | -12.514 | +0.419 | +0.450 | +0.912 | +2.086 | +25.020 |

Both pairs straddle a change in system composition work. All four waits
began before the early display check at about -8.8 ms. A late request
cannot explain these two transitions. The first longer wait preceded the
first repeated right-side image. The table compares successive reuse
opportunities, each with its own Y. X' shown is a time relative to Y,
not the interval between consecutive presentations.

For the steady comparison, match the same IOSurface three submissions
apart, require valid presentation times and matching wait and display
records, then select direct-layer records from cycles 3 through 15 with
within-cycle index at least 22. These are correlated frames from one
recording. The following values are medians.

| Overlay | Matched rows | Get X | GPU starts | X' shown |
| --- | ---: | ---: | ---: | ---: |
| Still | 701 | -7.905 | +0.734 | +16.680 |
| Moving | 527 | +0.383 | +1.032 | +25.020 |

All 701 still-overlay submissions preceded Y. In all 1,228 rows the command
buffer's GPUStartTime followed Y. An application can receive a drawable and
queue work well before that work starts. Some moving-overlay requests were
already late, so the steady medians alone cannot establish causality.

## Interpretation

**Verified in the binary.** QuartzCore arm64e, build 23E261, UUID
`30C55B7E-F895-3BF6-AED1-290FC86E220D`. Addresses below are unslid virtual
addresses for this image. A display page here is a display-server record.
It has no relationship to a Rechrom Page.

```text
IOMFBDisplay::finish_update
  |
  +-- Page +0x20  composition fence
  |     Current swap and fence pass the fallback checks
  |     -> clear fence, advance composited_update
  |     -> detached surface reference remains
  |
  +-- Page +0x10  retained detached Surface
        Full page checks pass, including a newer swap when present
        -> advance finished_update and composited_update
        -> drop this page's surface reference
```

- On a direct path, `detach_layer` stores the input Surface in the detached
  layer at +0x18. `finish_update` submits it as a display layer, increments
  its reference count and stores it in Page +0x10
  (`0x184208cf0`, `0x183f4eef0`, `0x183f4ef9c-0x183f4efb0`).
- `can_update_` selects the newer of the current and following page's swap
  IDs. The fallback can advance only composition progress. Full completion
  releases the page's Surface reference (`0x183f6ce04-0x183f6ce38`,
  `0x183f6d7cc-0x183f6d808`, `0x183f6cf2c-0x183f6d034`). A following page
  can keep the same Metal image. Dropping one reference does not establish
  when the app received a drawable.
- After successful detachment, `render_contents_background` sets bit 24 on
  every occupied ImageQueue slot, including older entries
  (`0x183f0b37c-0x183f0b3b0`). The queue's current detached flag is a
  separate bit, 59. Reinsertion writes fresh slot flags at `0x183ff8cd0`.
- For slot state `0x11111111`, `CAShmemImageQueueCopyImageInfo` selects a
  progress counter before attempting to clear the state
  (`0x183f6ee20-0x183f6ee58`). Other eligibility checks still apply.

```text
slot bit 24 OR queue bit 53?
  yes -> finished_update     --+
  no  -> composited_update   --+--> reached last sample update?
                                      no  -> keep slot on this path
                                      yes -> try state change
```

**Inferred.** A display layer can still use a surface after the compositor
finishes. A per-slot mark can protect older images even if the layer later
changes mode. Reprocessing the overlapping region could mark outstanding
slots and close the earlier submission opportunity. The recording lacks
the slot flags and progress counters at the decision point. It cannot
establish that bit 24 caused every observed delay.

There is no universal requirement to hold the CPU until Y appears.
`CAMetalDrawable waitOnCommandQueue:` can enqueue a shared-event wait
(`0x18416f8f0-0x18416f928`). The trace does not identify the synchronization
mechanism used for every command.

## Did nonopaque Metal join UIKit's transaction?

**Verified.** In the older r2 Cadence Lab recording, both modes used
`presentDrawable:` and command buffer `commit` on a worker with
[`presentsWithTransaction`](https://developer.apple.com/documentation/quartzcore/cametallayer/presentswithtransaction)
off. Both moved the UIKit overlay. Switching the opacity declaration left
the BGRA pixels unchanged. In the same device QuartzCore image as above,
`CAMetalLayer didChangeValueForKey:` writes two independent flags at
private offset 0x128.

```text
opaque                   bit 2 -> image flag 0 -> texture opacity
presentsWithTransaction  bit 5 -> image flag 2 on the transaction path
```

- The masks are 0x04 and 0x20 at `0x183fe00b0-0x183fe0104`.
  For untimed presentation with bit 5 clear, `layer_private_present_impl`
  selects 0x02 at `0x183ff72e8`. Bit 2 and the pixel format affect the
  low bit at `0x183ff7310-0x183ff732c`. The call at `0x183ff761c` inserts
  the image. The branch to `Layer::set_commit_needed` at `0x183ff7930`
  requires image flag 2 with flag 1 clear (`0x183ff7880-0x183ff78c8`).
  Queue insertion can independently notify the server through
  `CAImageQueuePing_` at `0x183ff8d84`.
- `update_texture_flags` uses the low bit or a texture-specific check
  to set bit 4 of byte 0x0d (`0x183f70708-0x183f707cc`).
  `detach_contents` checks this bit and a geometry exception before
  returning reason 2 (`0x184001388-0x18400139c`). Instruments reported
  that opacity was required in the nonopaque segments.

**Observed.** r2 on iPhone 14 Pro, iOS 26.4.2. Match presented callbacks
to display intervals within 2 ms, require four neighbors on each side
with the same route, and match X across three submissions using surface
IDs and display swaps. Times use the same Y reference as above. The read
column counts matched compositor commands that read the previous X.
Intervals use adjacent Metal presentation timestamps rounded to 0.01 ms.

| Opacity and display route | Reads X | Median get X (ms) | 8.34 ms | 16.68 ms |
| --- | ---: | ---: | ---: | ---: |
| YES, direct | 0/879 | +0.359 | 439 | 440 |
| YES, display rejected direct | 338/338 | -7.744 | 338 | 0 |
| NO, composed | 1389/1389 | -7.756 | 1389 | 0 |

In the direct group X was the first display surface. In both composed
groups the display used a different surface. In cycles 6 and 12 the
route changed while opacity stayed YES. The selected rows exclude
transitions and cannot establish uninterrupted cadence for the whole run.

**Inferred.** Compositing can release the input image earlier because
scanout uses the composite. This explains how independent submissions
could sustain a regular cadence here. The [later IOSurface path](iosurface-transaction-timing.md)
changes transaction ownership in the app. Neither observation establishes
that the two paths latch UIKit and browser content in the same refresh.

## Implications for Rechrom

- See [the CAMetalDisplayLink investigation](metal-display-link.md) for the
  distinction between earlier recycling and starting work with a drawable.
- In [Scroll Probe](../../../tools/ios_scroll_probe/README.md), compare
  moving presentation intervals and pixel displacement separately from
  [scroll physics](../../../tools/ios_scroll_probe/UIKIT_REVERSE.md).
  Matching offsets alone cannot establish smooth delivery.
- Join drawable acquisition, submission, GPU timestamps and positive
  presentedTime by output sequence. Follow the surface across reuse.
  Keep Viz ACK and source-buffer reuse separate from drawable availability.
- Check the actual layer overlap before applying this finding to an embed.
  These observations do not establish a general UIUpdateLink defect or a
  universal fix through opacity, BeginFrame timing or buffer count.

## Open questions

Which counter did the delayed slot actually read? A trace showing that the
slot was unmarked, queue bit 53 was clear and composition progress had
already reached its last sample would undermine the proposed explanation.
In that case, check subsequent eligibility and notification timing. Treat
the private layout above as evidence specific to this build. Keep runtime
code independent of these offsets and flags.
