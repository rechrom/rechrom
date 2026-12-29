# Rechrom for iOS

The native target in [Rechrom.xcodeproj](Rechrom.xcodeproj) links the Rust
browser as a static library. Each UIKit scene creates one
`browser_app::Application` using `create_application` and the mobile layout.
The browser Page owns the floating address bar, tab switcher and menus.
Its JavaScript handles address submission and navigation buttons through
a private WebIDL interface on the active `<web-contents>` element. Rust
routes commands to the selected tab and rejects stale document targets.
Each tab owns an independent WebContents. The main element's first
nonempty layout supplies the initial widget size in device pixels.
Subsequent changes resize the selected tab, including its pending Page.
The tab switcher reuses the last submitted Viz surfaces in passive
instances of the same element. Preview transforms never resize a tab.

The browser Page marks its active element with the private `native-input`
attribute. Layout publishes that element's bound Surface and visible box
along with the foreground controls marked `data-input-overlay`. These
regions describe the browser UI's axis-aligned rectangles. Mark any new
interactive overlay that covers the content. Passive previews have no route.

BrowserWindow selects the target on first contact using the published regions.
Touch and arbitration never wait for a browser Document task or JavaScript.
The sequence stays with its original widget, even across a control. With
a zero origin the packet passes through unchanged. Otherwise only widget
coordinates are translated, including coalesced and predicted samples.
Keep the original timestamps and the child compositor's frame admission.
The Scroll Probe keeps its top row
under the measurement strip.

UIKit supplies the window, an output layer, display timing, touches, an
input client and the system pasteboard.

The rendering surface implements UIKit’s `UITextInput` protocol directly. It stays first responder while the scene is active. When a Page reports an editable field, UIKit presents the system keyboard unless the field has `inputmode="none"`. Both the address bar and web forms share this path. The Page owns the text, selection and composition, and acknowledges edits so a delayed update cannot replace a newer candidate. No hidden native text editor or BrowserEngineKit entitlement is required for this input path.

The tab draws across the full window, including the areas behind the
translucent controls. The layout viewport runs from the top safe edge to
the resting toolbar. This keeps sticky headers below the status bar and
lets the last line scroll above the toolbar. When the keyboard opens, the
toolbar rises and only the visual viewport shrinks. It can pan to reveal
the focused field while the layout viewport and CSS viewport units stay
stable. Pages can observe the change through `window.visualViewport`.

The status bar normally overlays a gradient. When an opaque fixed or
sticky header spans the top edge, the browser Page extends its solid
background into the top inset. The tab reports color changes through
`WebViewClient` after a read-only hit on the prepared main frame. This
follows WebKit’s `LocalFrameView::fixedContainerEdges` design. UIKit
chooses the status bar contrast.

The browser UI fills the resting inset. The tab commits the same optional
color to cc. During a top bounce, cc fills only the exposed background
between the resting edge and the inner viewport’s drawn origin. Both
edges use the current frame’s transforms, so the extension follows the
elastic return without a browser UI update on each frame.

## Scrolling and display

Build with the iOS 18 SDK or newer. Each window injects one frame source via
`VSyncProvider`. On iOS 18 and later, `UIUpdateLink` observes the first touch
after idle and requests continuous updates while the browser needs frames.
UIKit's `modelTime` drives motion and `estimatedPresentationTime` supplies the
display target. A demand-driven `CADisplayLink` marks updates that advance
deceleration. It never dispatches a second BeginFrame. On iOS 16 and 17
it supplies the frame itself. Scroll Probe samples this same display
link and saves its recording on a timer so idle measurement requests no
extra frames.

In both apps, `RCGestureWindow.sendEvent:` forwards each contact to
`RCSurface` before UIKit dispatches the event to recognizers and views.
The browser uses the original hit view. Probe maps its reference viewport
to the browser surface. View callbacks still handle plain `UIWindow`
embedders and UIKit cancellation.

The [input adapter](../../crates/platform/platform_ios/src/input.rs) forwards
raw contacts, coalesced samples, sample timestamps and delivery timing.
Rechrom owns drag recognition, velocity and inertia. It measures each axis
from touch-down and consumes 10 pt once. The velocity tracker uses the last
real sample in each delivery. The page retains the full history.

The app enables system gesture arbitration in
[`RCGestureWindow`](../../crates/platform/platform_ios/ios/RCGestureWindow.m).
The window forwards the Gesture gate's pending, queued and applied decisions.
A pan that requested recognition while blocked starts at the position where
it was released. A pan requested after the grant was queued keeps its excess
movement. A system takeover cancels the touch. Only Scroll Probe installs a
separate pan recognizer for comparison.

This uses private UIKit callbacks observed on the iOS 26.3 simulator.
They can change between OS builds and pose an App Store review risk.
If the gate or required callback signatures are missing, the app keeps
immediate recognition. A plain UIWindow also keeps immediate recognition.

### How a frame reaches the screen

The browser and Scroll Probe share the same [software output](../../crates/platform/platform_ios/src/output.rs)
and [IOSurface implementation](../../crates/platform/platform_ios/ios/RCIOSurface.m).

```text
Display worker    acquire IOSurface -> lock -> draw BGRA -> unlock -> handoff
                                                                         |
Main queue        CALayer.contents <- latest complete IOSurface <---------+
```

The worker writes a complete frame into the mapped rows at the pitch returned
by IOSurface. After handoff it acknowledges the swap to Viz. The main queue
assigns the newest completed image directly to `CALayer.contents`. This
joins the current transaction or opens an implicit one. Core Animation
controls when it commits. [RCSurface](../../crates/platform/platform_ios/ios/RCViewController.m)
suppresses the action for `contents` only, leaving other view animations
to UIKit.

On iOS 18+ every dispatched UIUpdateLink frame uses the same bounded
wait in `beforeCATransactionCommit`, including touch-down and lift.
Gesture recognition has no role in this decision. The display worker signals
after the draw attempt. When no draw is scheduled, the window can wake
UIKit once each expected Page has acknowledged the frame or reported
that its input batch left the active tree idle at a cc `LATE` deadline.
Viz still waits for the real Page submission or acknowledgement.
Animation-only frames retain the normal wait. Both wake paths identify
the update by its source timestamp. The browser never waits for UIKit and no
nested RunLoop runs. The main thread takes the newest complete image
directly. Late images still use the queued delivery path.

The requested wait cutoff is the earlier of 1 ms before UIKit's completion deadline
and 75% of the estimated refresh interval after the pulse (12.5 ms maximum).
Wakeup can occur after this cutoff. See the [scrolling investigation](../../docs/logs/ios/scrolling.md)
for measured wait times, display cadence and the earlier Metal path.

Each view retains at most three IOSurfaces at rest, one on the layer and
two spares. An image superseded before delivery gets first priority.
Otherwise the worker tries the oldest spare first. It checks
`IOSurfaceIsInUse` before every reuse and allocates a temporary surface
if neither spare is available. The cache drops excess references as frames
retire, so no timer or extra refresh is needed to shrink it. Core Animation
can keep its own references. Resize and suspension clear both spares and
invalidate pending images.

Superseded and invalidated frames report `DiscardedBeforePresentation`.
Assignment reports `BackendHasNoTimestamp` because Core Animation can combine
updates. Use display events or recorded pixels to measure cadence.

The [standalone scroll probe](../../tools/ios_scroll_probe/README.md) compares a native reference view and a real Rechrom page using the same contacts. It has its own bundle ID, storage and entry point.

## Simulator

Use an Apple Silicon Mac with full Xcode selected, an available iOS 16 or newer simulator, rustup and the repository's pinned Rust toolchain. Open Xcode once to finish installing its tools and the iOS runtime. From the repository root, run

```sh
./apps/rechrom_ios/run.sh
```

The script installs the Rust target if needed and builds the Rechrom target in the Iteration configuration with the selected Xcode’s `iphonesimulator` SDK. It uses `simctl` to boot the selected device, install the app and launch it. The SDK and runtime can have different versions. For example, Xcode can compile with SDK 26.5 and install the app on an iOS 18.6 simulator.

The script reads the minimum OS from the project and prefers a booted iPhone, then an iPhone on the newest available runtime, then an iPad. If only a compatible runtime exists, it creates a single iPhone using a device type supported by that runtime. It never downloads a runtime or erases a device. To select an existing device explicitly, run

```sh
xcrun simctl list devices available
./apps/rechrom_ios/run.sh simulator <simulator-udid>
```

The application is in `target/ios-xcode/Build/Products/Iteration-iphonesimulator/Rechrom.app`. Installing an update preserves the existing profile. To inspect the sandbox, run

```sh
xcrun simctl get_app_container <simulator-udid> org.rechrom.browser data
```

Cookies, local storage, IndexedDB and the script cache use the existing browser profile in `Library/Application Support/Rechrom/Default`. Removing the installed app also removes its sandbox.

## Device

Pair and unlock an arm64 iPhone or iPad, enable Developer Mode and sign in to Xcode with a development team. Choose a unique bundle ID you can sign. Run

```sh
xcrun xctrace list devices
DEVELOPMENT_TEAM=YOUR_TEAM_ID RECHROM_BUNDLE_ID=your.domain.rechrom \
  ./apps/rechrom_ios/run.sh device <device-udid>
```

This uses Xcode automatic signing, then installs and launches with `devicectl` (Xcode 15 or newer). The device needs to trust your developer certificate. The app has a single scene with multiple browser tabs.

## Xcode and testing

For Xcode Run, install the target(s) from the repository root with `rustup target add aarch64-apple-ios-sim aarch64-apple-ios`, open the project and select the **Rechrom** scheme. Set the development team and `RECHROM_BUNDLE_ID` for device builds. The build phase runs Cargo with the locked dependencies and the iteration profile. It selects the target from Xcode's SDK, even when both destinations use arm64.

XCTest requires an eligible Xcode run destination. For the UI test, use an iPhone simulator with the software keyboard enabled. Disable **I/O → Keyboard → Connect Hardware Keyboard** if XCTest cannot type.

```sh
./apps/rechrom_ios/run.sh test
```

The test serves a document on loopback inside the UI test runner, types its URL, edits a form, checks screenshot pixels before and after scrolling, opens and closes a tab, and rotates the screen. Screenshots are attached to the test results under `target/ios-xcode/Logs/Test`.

Select the Simplified Chinese Pinyin QWERTY software keyboard before running the suite. `testNewTabPinyinCandidate` selects “你好” in the new tab search field. `testPinyinCandidate` covers the address bar and a web input, then refocuses the web input to verify the value persisted. Both check the Page value and rendered glyphs separately and skip when the expected keyboard is unavailable.

For manual device checks, switch to the Chinese Pinyin keyboard, compose and change candidates, confirm a candidate and delete one character. Check copy, cut and paste through the edit menu. Pinch an image or a zoomable page and interrupt a fling with a second touch. Rotate while editing, background the app and return, then relaunch to check persisted website data.
