# Rechrom for Android

The Kotlin Activity owns the Android lifecycle. The Rust entry creates one
`browser_app::Application` with `BrowserLayout::MOBILE` and touch zoom.
The browser Page shares its floating address bar, load progress and tab
preview cards with iOS. Android insets the single SurfaceView for system
bars, display cutouts and the keyboard before Rechrom lays out the Page.
The [platform adapter](../../crates/platform/platform_android) owns Android
input, display timing, software output, JNI and clipboard access.

Android and iOS use the same mobile touch preferences, gesture recognizer,
fling curve, braking and elastic overscroll. Android supplies MotionEvent
contact IDs, DIP coordinates and historical samples. Choreographer timestamps
share the same scene clock. Native pan observations are optional. Android
does not run an additional gesture detector or scroller.

## Build, install and launch

Use a Linux x86-64 or macOS build host with rustup, JDK 17 or 21, the
[Kotlin command-line compiler](https://github.com/JetBrains/kotlin/releases/tag/v2.0.21)
2.0.21 and `zip` on PATH. Set `ANDROID_HOME` to the Android SDK and install
these SDK components using Android Studio or the SDK command-line tools.

```bash
sdkmanager "platform-tools" "platforms;android-35" "build-tools;35.0.0" "ndk;27.3.13750724"
```

Connect an unlocked Android 11+ device with USB debugging enabled, or start
an Android 11+ emulator. From the repository root, run

```bash
./apps/rechrom_android/run.sh
```

The script selects the device ABI, installs the matching Rust standard library
with rustup if needed, builds the iteration library, links the JNI host,
packages and signs the APK, then runs `adb install -r` followed by
`am start -W`. With multiple devices use `--device SERIAL` from `adb devices`.
Set `ANDROID_NDK_HOME` to select another installed NDK or
`ANDROID_BUILD_TOOLS` to select another Build Tools version.

To build without an attached device, choose one ABI per invocation.

```bash
./apps/rechrom_android/run.sh --build-only
./apps/rechrom_android/run.sh --build-only --abi x86_64
```

The default build targets `arm64-v8a` (`aarch64-linux-android`). The other
target is `x86_64-linux-android`. The APK is written to
`target/android/<abi>/iteration/Rechrom.apk`. This is a development build.
Keep `target/android/debug.keystore` to update an existing installation.
An installation signed with a different key requires the original signing key
to update in place. The browser profile is stored in the app's private files
directory. Uninstalling the app deletes that profile.

## Device checks

With the APK installed on an unlocked portrait emulator, use Python 3 and
Pillow to check the displayed page, focus, text input and scrolling. The test
uses an ephemeral `adb reverse` mapping to a local fixture and saves screen
captures under `target/android/screenshots`. Set `ANDROID_SERIAL` if needed.

```bash
python3 apps/rechrom_android/tests/smoke.py
```

The activity handles HTTP and HTTPS links. Launch a specific page with

```bash
adb shell am start -W -a android.intent.action.VIEW -d https://example.org/ -n org.rechrom.android/.MainActivity
```

Test scrolling, pinch zoom and the tab menu. Use an IME to
compose Chinese text and check copy/paste. Rotate with the keyboard visible,
background the app, and return to the same tab. The browser should resize its
surface to the available space and retain the document. System Back first
dismisses transient UI, then navigates history or closes the active tab.
For startup diagnostics use `adb logcat -s Rechrom AndroidRuntime libc`.

This host uses the NDK software buffer path and Android system fonts.
External drag and drop, file selection and a native color picker are not
connected. The app requests only the Internet permission.
