# Rechrom for iOS

The native target in [Rechrom.xcodeproj](Rechrom.xcodeproj) links the Rust browser as a static library. Each UIKit scene creates one `browser_app::Application` using `create_application` and `BrowserLayout::MOBILE`. Both the controls and the document are Rechrom Pages. UIKit supplies the window, a Core Animation surface, display timing, touches, an input client and the system pasteboard.

The rendering surface implements UIKit’s `UITextInput` protocol directly. It stays first responder while the scene is active. When a Page reports an editable field, UIKit presents the system keyboard unless the field has `inputmode="none"`. Both the address bar and web forms share this path. The Page owns the text, selection and composition, and acknowledges edits so a delayed update cannot replace a newer candidate. No hidden native text editor or BrowserEngineKit entitlement is required for this input path.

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
