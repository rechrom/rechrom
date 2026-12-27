# Scroll model and evidence

## Rechecking the original image

The supplied observations concern the **arm64** UIKitCore in iOS 18.6 Simulator, build 22G86, UUID `B884823E-A2D6-35D0-B824-1F812A7D7BC1`. The reference devices were an iPhone 16 Pro simulator and a physical iPhone 14 Pro. The locations below came from that investigation. They have not been independently verified on a Mac in this change.

Run from the repository root on a Mac with the runtime mounted. To select a specific copy, pass its UIKitCore file as a positional argument.

```sh
mkdir -p target/scroll-probe
python3 tools/ios_scroll_probe/inspect_uikit.py > target/scroll-probe/inspection.txt
```

The tool prints slice UUIDs, checks the arm64 UUID, finds the Mach-O text base and prints a short instruction window around each recorded offset. It exits on a mismatch. A new runtime requires fresh identification of the functions and constants. A matching UUID checks the location only. Inspect register values, control flow and constants before drawing conclusions. No disassembly or symbol lookup runs inside either app.

For a runtime check, use the probe's own `scrollViewWillEndDragging:withVelocity:targetContentOffset:` and `scrollViewDidScroll:` delegate callbacks as LLDB breakpoints. Capture the backtrace during release and deceleration. The supplied trace goes through the display-link update, the smooth-scroll update and its synchronous update before changing the content offset. Record performance in a separate run without a debugger pause.

| Mechanism | Evidence in the supplied 22G86 investigation | Where to check it |
| --- | --- | --- |
| Two velocity filters | `0x98f838`, `0x1356588`, `0x1358d1c`. Interval weights 0.8/0.2 and 0.75/0.25 give 0.60/0.35/0.05 on three intervals | Compare independent Pan samples with the native recognizer and release callbacks |
| First displacement | `0x1358834`, `0x1358f50`. A gap strictly between 0.8 and 2.4 maximum-refresh periods can advance one period | Compare delivery times, release and the next two model updates |
| Repeated flicks | `0x1369434`, `0x1356924`, `0x1358ad0`, `0x1359050`, `0x1356aa0`, `0x1356c58` | Inspect interrupted bursts, slowdowns, reversal and each axis independently |
| Projection and time integration | `0x1357d10`, `0x136142c`, `0x13610b8`. Short intervals use the second-order expansion, switching to exp below −0.5 | Compare adjacent updates, including skipped frames and refresh changes |
| Resistance | `0x13678d4`, `0x1367ab8`. Coefficient 0.55 | At 726 pt and 3×, check 120 pt and 440 pt raw pull against −181 and −545 device pixels |

The normal public deceleration rate is 0.998 per millisecond. Treat the 10 pt slop, 250 and 17,000 pt/s limits, 1 s continuity window, 600 and 130 pt/s burst thresholds, 10 pt/s stopping threshold, gain function and −0.01005/ms return envelope as **model parameters** requiring device checks. The exact sub-frame collision time is estimated from the unused fraction of the delta. The early reverse and rebase rules, sparse velocity samples, low-speed inward release, negative half-pixel rounding and two-finger handoff also need contact recordings. A unit test using those parameters validates implementation consistency, without proving framework equivalence.

## Measured cases to keep separate

The Mac investigation used vertical, non-paging scroll views at the normal rate. The deceleration stack ran through `_smoothScrollDisplayLink:`, `_smoothScrollWithUpdateTime:` and `_smoothScrollSyncWithUpdateTime:` before `setContentOffset:`. These observations are specific to the supplied runs.

* The 22G86 release path skipped its second velocity blend when the previous velocity vector was zero. On an approximately 62 ms device flick, recognition first arrived at lift. The independent pan reported −1709.604908 pt/s and the delegate reported +1.709604908 pt/ms. Check for a spurious drag before the first inertial step.
* In the fast, straight runs the first three gains were 1. The next three were 1.9, 3.15 and 4.95 with selected-screen input, and 1.875, 3.1875 and 4.9875 with legacy input. The delivered gaps of 772 ms and 1394 ms gave fourth gains of 1.875 and 1 respectively. The projection matched all 26 delegate targets to a pixel, including eight accelerated releases. This result measures target prediction only.
* For those runs, after n ≥ 3 qualifying flicks, the gain was `min(16, gain_at_down + (1 + (n - 3)/2) × min(0.9, abs(axis_translation)/240))`. The delegate velocity stays unscaled. Check impact separately. One 3.25× device fling started at 433⅔ pt, crossed the top on step four and reached −28⅓ pt.
* An in-range device drag with a final 223.74 pt/s update and approximately 109.87 pt/s blended speed released at zero. A pull 1 pt beyond the top retained an inward 69.80 pt/s. Check the boundary after the last drag, since that drag and lift can arrive in one refresh.

## Release after a gap (iOS 26.3 Simulator, 23D8133)

The pan recognizer rotates velocity samples on movement (+0xc78c98). Ending a recognized pan (+0xc79cf4) leaves those samples intact. The scroll view reads the recognizer at +0x16f43e8. In an isolated release check, a 1500 pt/s pan retained its speed through a 500 ms gap without moves. One additional move at the same position gave 1425 pt/s on release. Two gave zero inside the bounds and 900 pt/s while stretched. A physical hold can deliver further moves. Compare the actual event sequence when replaying a hold. The 80 ms history cutoff applies only to Rechrom’s raw-sample fallback.

## Scheduling and output

The baseline already had touch identity, coalesced samples, DOM ACK filtering, a weighted velocity tracker, fling and elasticity controllers, and separate swap and presentation callbacks. It routed software frames to the main thread for CGImage creation and layer assignment. The new surface uses shared Metal buffers and blits on the existing output sequence. The layer is configured on the main thread. The probe reads pixels only for the isolated target. Keep the normal app free of the probe preprocessor definition.

A recognized blocking Pan keeps the compositor pulse pending until the matching document ACK arrives or `frame_time + interval / 5`, whichever comes first. The deadline is 3.33 ms after frame start at 60 Hz and 1.67 ms at 120 Hz. Regular impl work can continue. The main thread never waits for this decision. Metal output remains asynchronous and the Mac experiment’s software bitmap waits are absent. The one-second repeated-swipe qualification window governs input only.

Compare `single` with `blockingPan` and `loaded` with `blockingLoaded` under the current preset. Hold the device, refresh rate, page, build profile and recording options constant. Check cancelled and uncancelled pans separately, then sustained motion and release. Record CPU time and main-thread stalls with Instruments alongside the probe CSV.

During comparison keep model time, touch sample time, delivery, GPU completion and drawable presentation distinct. Native delegate and commit observations describe the UIScrollView model. A displayed Metal frame can be compared to that model at the same timestamp, but this comparison alone cannot establish when native pixels lit up. Panel-level claims require an external observation of both halves. Keep all original rows and compare unshifted trajectories first.
