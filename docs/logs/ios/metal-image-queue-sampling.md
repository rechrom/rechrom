# Can an independent Metal image join a swap after a UIKit commit?

**Observed.** Yes, in these recordings. A Metal request issued even
after server receipt of a Core Animation (CA) transaction could join
the swap associated with that transaction. This did not recover the
update that produced the image. In the old opaque p6 workload 540
matched Metal images followed their own tick's UIKit swap by one or
two refreshes. Smooth nonopaque Metal also followed by one refresh in
r2. Both workloads used synthetic motion on iPhone 14 Pro, iOS 26.4.2
(23E261). These counts measure relative timing in the minimal app.
They cannot determine physical finger latency in the browser.

## The two different transactions

**Observed.** p6 image 452. Times increase downwards in milliseconds
from the UIUpdateLink callback that chose its model time. Arrows show
which update and surface went to which system swap.

```text
   0.000   Tick 452 moves UIKit cards and requests Metal bands
   0.063   App sends transaction 455
   2.508   Server receives 455
   8.859   Server update 7342454 begins
   8.959   App sends transaction 456 from the following tick
  10.842   Server receives 456
  11.438   Server assigns older surface 643 -> swap 6628338
  12.508   App obtains surface 646 for image 452
  12.749   CAMetalDrawable present event for 646
  13.947   GPU ends
  17.140   Server update 7342455 begins
  20.194   Server assigns surface 646 -> swap 6628339
  25.981   Swap 6628338, frame marker from 455
  34.320   Swap 6628339, frame marker from 456, image 452 shown
```

Image 452 is exceptional in two respects. Its worker was late even
before drawable acquisition and it is the only p6 match in which the
server had already received the paired transaction before the app got
the drawable. Across 524 p6 images whose actual swap also has an
identifiable app transaction, all 524 drawable acquisitions followed
the app send for that swap. One followed server receipt. The other 16
images lack a matched transaction for their actual swap.

## Where the server samples

**Verified in disassembly.** Device QuartzCore arm64e, 23E261, UUID
`30C55B7E-F895-3BF6-AED1-290FC86E220D`. Addresses are unslid VAs.
The independent [producer path](metal-drawable-recycling.md) inserts a
queue image and can notify the server separately. The consumer has this
path during layer preparation.

```text
CA::Render::Updater::prepare_layer0
  -> CAShmemImageQueueCopyImageInfo(queue, ..., update, ...)
       -> inspect slot state and compare times
       -> update_image_sample(..., slot, update, ...)
            record sample count and last update ID in slot
  -> use sampled texture for this update
```

- At 0x183ece984 and 0x183ece9b8-0x183ece9e0 the updater reads the
  update ID and calls the queue sampler with the update and timing data.
- The sampler scans slots at stride 0xa0, checks state, compares times
  and can call the sample helper at 0x183f6f328 or 0x183f6f388. See
  0x183f6ec80-0x183f6ecd8 and 0x183f6ef30-0x183f6f0d0 for branches.
- At 0x183f70424-0x183f70438 the helper sets slot state 0x11111111,
  increments the count at +0x54 and writes Update +0x110 to slot +0x58.
  The first sample also records the ID at +0x5c (0x183f70490).
- The present event is in CAMetalDrawable present (0x183ff5490).
  The later layer event is in IOMFBDisplay::fb_swap_set_layer
  (0x183f4c6a0, 0x183f4c6c8). Neither timestamps the sample instruction.

## Timing across the runs

The minimal app moves native cards and selects a model time for the
worker on the same UIUpdateLink tick. The worker keeps the latest
pending tick. Use cycle index 3-15 in p6, moving A only, and 2-14 in
r2, nonopaque O only. Start at tick index 22 within each cycle. All
indices start at zero. Count every eligible tick before matching.

| Run | Ticks | Unmatched CA marker | No image after matching CA | Same swap | +1 | +2 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| p6 opaque | 833 | 20 | 273 | 0 | 265 | 275 |
| r2 nonopaque | 1284 | 38 | 0 | 0 | 1246 | 0 |

Medians in ms from each tick, measured independently.

| Group | Worker ready | Server update for CA | Got drawable | Present event | CA swap | Metal shown |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| p6 +1 | 5.68 | 8.81 | 9.69 | 9.97 | 25.96 | 34.30 |
| p6 +2 | 5.70 | 8.80 | 17.97 | 18.28 | 25.96 | 42.64 |
| r2 +1 | 4.94 | 8.81 | 9.85 | 10.15 | 25.96 | 34.30 |

In 539 of 540 p6 cases the worker entered the drawable wait before
the server update associated with its tick and returned after it began.
In 264 of 265 one-swap cases the present event still preceded the
first framebuffer layer event of that update. All 540 images finished
on the GPU before the update that ultimately included them began.
The submit and display clocks alone cannot identify the selection
instruction or the first eligible update.

**Interpretation.** A CA send leaves a window for a later independent
image. The eventual framebuffer assignment is too late to use as a
submission deadline. The evidence leaves the exact selection time
open, including eligibility and GPU dependencies. No per-slot sample
timestamp was captured. The [current contents path](iosurface-scroll-latency.md)
missed a different boundary in its own recording. The two studies
cannot establish a latency improvement from switching the backend.

## Does nextDrawable hold the UIKit commit open?

**Observed.** The caller waited on a rendering thread in the old Metal
recordings. The main thread kept submitting. In the historical browser
capture browser-212544, all 702 complete wait intervals and all 3,011
acquisition events were on window-display. A main-thread UIKit update
marker fell inside 238 intervals. This capture had no matching CA begin
events, so use p6 to check commits directly. The separate probe-213344
capture had 1,448 acquisitions on window-display and no wait markers.

In p6, pair wait start/end events 0x31ca0141/142 by thread, discarding
one unmatched end. All 1,656 complete intervals were off main. Of 400
intervals longer than 8.34 ms, 387 enclosed at least one entire main
thread CA commit (0x31ca0005 through 0x31ca0006). An interval counts
one pass through the wait logic. One acquisition can require multiple
passes. The following example uses ms from tick 456, increasing down.

```text
   Time       Main thread                     Render worker
   0.083      Send CA 459
   5.436                                      Wait begins
   8.442      Begin CA 460
   8.488      Send CA 460
   8.539      End CA 460
  16.791      Begin CA 461
  16.833      Send CA 461
  16.879      End CA 461
  17.912                                      Wait ends
  17.926                                      Acquire surface 646
```

In p6 moving-card cycles 3–15 from index 22, take the 540 positive
presentations matched to CA swaps. Restrict waits to each measured
drawable call. In 264 of 265 one-swap cases a wait contained one complete
main-thread commit. In 274 of 275 two-swap cases the waits contained
two. The median time inside the drawable call outside the marked waits
was 0.026 and 0.029 ms respectively. Main-thread progress during these
intervals rules out a main-thread barrier lasting the whole wait.

**Verified separately in Simulator.** QuartzCore arm64, iOS 26.3
(23D8133), UUID `700E2DC3-E60D-3E4B-BE20-47CEC367F4BF`, image-relative
addresses. At 0x1a1ce8 nextDrawable calls the locked acquisition routine.
If get_unused_drawable at 0x19f59c returns null, the code releases the
layer lock at 0x19f5a8. The wait markers bracket a state check and a
possible dispatch_semaphore_wait at 0x19f68c. A collectable notification
can signal that semaphore at 0x19eef8. A ready signal can skip sleeping.
The wait path has no observed main-thread test.

A separate usleep(1000) loop at 0x19f788-0x19f7bc rechecks visibility.
Compare layerDidBecomeVisible: at 0x1a1db4 and ImageQueue::set_visible
at 0x2f844 with the tests starting at 0x19f3b4. The constant at 0x2c5718
is 1/120 s. This is a separate path from the marked waits. Simulator
instructions do not prove which branch the device executed.

**Implication.** Holding the main thread before the first commit is an
explicit app policy. With transaction presentation enabled, Metal and
a contents assignment can target the same CA update if both are ready
in time. A caller blocked in nextDrawable has no such guarantee. The
current RCIOSurface worker can allocate when both spare surfaces are in
use. It posts the latest image for main-thread assignment without a
render barrier. No device comparison here applied the same barrier to
both backends.

## What waits after presentDrawable?

**Verified in Simulator.** Metal arm64, 23D8133, UUID
`34AD2ECB-83B7-3DC2-BB50-30DB4802E637`, and the QuartzCore image
above. The ordinary command-buffer route has two callbacks. The
second callback can pace later submissions on the Metal queue.

```text
Worker       presentDrawable(drawable) -> commit()
Metal        command buffer scheduled -> drawable.present()
QuartzCore   insert image -> immediate or deferred acknowledgement
Metal queue  wait for acknowledgements -> continue submitting
Display      use eligible image once its scheduled writes are safe
```

- In Metal, the ordinary branch of `-[_MTLCommandBuffer presentDrawable:]`
  installs a scheduled handler at 0x148260. On success the block calls
  `present` at 0x1483b8. The method also sets `_hasPresent`, increments
  `_numPresentWaits` and registers a present-scheduled handler at 0x1482b0.
- In `_submitAvailableCommandBuffers`, the queue reads this count at
  0x14c550-0x14c55c. After submitting the batch (0x14c640), it can
  wait once per count on `_presentScheduledSemaphore` at 0x14c68c.
  The second handler signals this semaphore at 0x1483e8. The error
  path can also signal it at 0x1483a8.
- QuartzCore calls `CAImageQueueInsertImage_` at 0x19e6d4. One branch
  calls `didScheduledPresent` at 0x19e8ec. Another records an insertion
  seed at 0x19e8c0. In `layer_composited` the seed test at 0x1a2948
  through 0x1a2960 can lead to the same callback at 0x1a2980.
  The callback invokes registered blocks at 0x19cfe4. Cleanup also
  has a release path. A signal alone cannot timestamp scanout.

**Observed on device.** For each of the 1,786 matched images above,
the main-thread CA commit ended before the worker requested a drawable.
The present entry was off main and preceded GPU completion in every
case. It preceded reported GPU start in 1,784 cases. Median elapsed time
from our scheduled handler to the present marker was 2.96 microseconds
in p6 and 3.46 in r2. The phone trace identifies present entry. It
does not identify the semaphore signal or which branch the device took.

For r2 image 731 the main commit ended at +0.158 ms, the worker got a
drawable at +10.017, and the pre-submit stamp was +10.110. The scheduled
handler ran at +10.285 and present entry was +10.288. GPU execution ran
from +10.664 to +12.044. CA and Metal swaps were +25.929 and +34.269.

**Interpretation.** The Metal queue can wait for acknowledgement of a
request already made. The display must respect GPU writes already
scheduled. Neither mechanism holds an application CA transaction open
while a worker prepares a future request. Independent presentation can
still reach an update after its CA transaction has been sent, as in
image 452. See Apple's [command-buffer presentation](https://developer.apple.com/documentation/metal/mtlcommandbuffer/present(_:)),
[drawable dependencies](https://developer.apple.com/documentation/metal/mtldrawable/present())
and [transaction policy](https://developer.apple.com/documentation/quartzcore/cametallayer/presentswithtransaction).

**Clock correction.** In these captures `submit` precedes the pair of
API calls. The app records `gpu` as GPUEndTime and `gput` as the duration.
Use `gpu - gput` for GPU start. An earlier join added the duration twice
when computing GPU end. Correcting image 452 to +13.947 ms leaves both
swap IDs and all gap counts unchanged.

## Reproducing the join

Use existing app CSV and Instruments kdebug CA exports on the device
clock (24 MHz). The event numbers below are low bits under 0x31ca0000.
Match a unique CA begin (0x05) between consecutive ticks. Join its
third argument to the second argument of the swap (0x2c). Check app
send (0x1dd) and server receipt (0x34) by process, context and transaction.
For each swap join layer events (0x84) by swap ID and their fourth argument
to update begin (0x0d). Check that receipt precedes update begin.

Independently match positive drawable presentedTime to a unique swap
payload time within 1 microsecond. Match the present event (0x150)
by surface between submission and the earlier of reuse or display.
Compute the swap ID difference without a gap filter. In all p6 pairs
plane 16 on the Metal swap matched the requested surface and differed
on the earlier CA swap. Composited output in r2 can have another ID.
The CA marker establishes the associated system swap. Exact native
pixels at scanout are inferred from the app's transform and event order.
