# Embedding a browser window or Page

The desktop executable selects providers in `apps/rechrom_desktop/src/main.rs`.
The shared application in `crates/browser/browser_app` depends on the
`platform` contracts. An embedder can depend on `browser` and `platform` alone. It can also use
`platform_system::options()` for the current target without creating a
desktop event loop.

`ContextOptions::desktop_maximum_page_scale` sets the desktop pinch limit.
Portable contexts use 4×. System contexts on macOS use 3×. Pages with a
mobile viewport start with a 5× maximum, subject to viewport constraints.
Disabling pinch keeps the initial page scale fixed at 1×.

| Lifetime | Input from the host | Browser owner |
| --- | --- | --- |
| Browser context | `ContextOptions` supplies HTTP transport, fonts, media, pointer devices, colors, user agent facts, available parallelism, deadline timers and thread initialization | `BrowserContext` shares these services, network options and executors across pages |
| Page and its local frames | `InputPreferences`, `RendererTheme` and `CompositorPreferences` in the page environment | The widget installs input conventions on document attachment and passes the initial compositor configuration through `ProxyImplInit` |
| Window | `WindowServices`, `PlatformWindow` and `WindowEventLoop` supply system operations and events | The application owns tabs, controls, navigation and surface routing |
| Window text input | `TextInputProvider` connects the native text client to one window | The focused Page owns the text, selection and composition |
| Window on a display | `DisplayProvider::screen_info()` reads the monitor nearest this window | The UI sequence delivers the current `ScreenInfo` to all pages of the window |
| Output surface | `OutputDevice` acquires a single-use `OutputFrame` | The window presentation sequence owns the device until the surface is released |
| Display timing | `VSyncProvider` delivers monotonic `VSyncTick` samples | `ExternalBeginFrameSource` owns frame sequence numbers, demand and delivery |

## HTTP transport

The kernel owns [the transport contracts](../base/network_transport/src/lib.rs).
Both providers implement one exchange. The network service controls admission,
cookie access, CORS, CSP, redirects and response limits.

```text
             browser_app
                  |
             transport
                  |
          network_transport
             ^         ^
             |         |
      platform_http  platform_web
       Hyper + TLS     Fetch
```

Desktop, iOS and Android inject socket pools through
`platform_system::options()`. The pool reports the actual peer before
sending a request, including on a reused connection. The Web host injects
anonymous same-origin Fetch and rejects redirects that Fetch cannot expose.
A transfer reads only when polled. Dropping it cancels the exchange.

Standalone services and loader options default to offline. Local resources
remain available. To load an HTTP URL, pass host services to
`browser::page::OpenUrlWithOptions` or `browser::RenderUrlWithOptions`
(with the synchronous presenter enabled). Direct loader callers set
`DefaultURLLoaderOptions.backend` to `services.http.clone()`. The synchronous
HTTP helpers also take explicit options.

## Choosing the window controls

`browser_app::layout::BrowserLayout` describes the window in logical units.
`browser_app` provides [layout presets](../browser/browser_window/src/layout.rs).
`BrowserLayout::DESKTOP` includes a tab strip. Android and iOS use
`BrowserLayout::MOBILE` for the floating bottom controls and tab previews.
`BrowserLayout::MOBILE_TOP` reserves a compact top row for hosts such as
Scroll Probe. All presets use the same
[BrowserView](../browser/browser_window/src/controller/views/mod.rs) and the same
navigation, editing, tab and menu components.

A host can change the order and size of the controls when constructing its
window. For example, this layout moves the tab counter before the address field.

```rust
use browser_app::layout::{BrowserLayout, NavigationButton::*};

let mut layout = BrowserLayout::MOBILE;
layout.navigation.before_address = &[Back, TabCount];
layout.navigation.after_address = &[NewTab, Menu];
let options = browser_app::Options {
    layout: Some(layout),
    ..Default::default()
};
```

Each button has one owner. When a tab strip is present it already provides
the tab picker and new-tab button. `Application::new` rejects duplicate
controls. The layout stays fixed for the window lifetime. `BrowserView` computes
the content origin, input offsets and surface bounds from the same row
heights at the current display scale.

The shared Rust components retain their state across frames. A private
adapter presents them on a script-disabled Page. A title update changes
the matching label while the address field and the loading icon stay
mounted. The application supplies neither markup nor update callbacks.

For host-drawn controls, use `Options::default()` or `options.layout = None`.
`browser_app` skips the controls Page and gives the whole supplied surface to
web content, with its input origin at the top left.

## Hosts with their own UI loop

The [iOS application](../../apps/rechrom_ios/README.md) creates one
`Application` per scene. Its [Rust entry](../../apps/rechrom_ios/src/lib.rs)
calls `rechrom_ios::create_application(services, user_data_dir, notify)`
on the UI sequence. The native [platform_ios](platform_ios) adapter
supplies the window binding, CADisplayLink, Core Animation output and
UIKit text client. Web content allows pinch by default (`Options::touch_zoom`).
Desktop and canvas hosts keep the widget's CSS width at every pinch scale.
The mobile applications also enable `viewport_enabled` (wide layout and
fit-to-width) and `viewport_meta_enabled` (author viewport settings).
Browser controls keep their own fixed visual viewport.

The [Android application](../../apps/rechrom_android/README.md) creates the
same mobile application once per Activity. The [Android adapter](platform_android)
binds its SurfaceView to a replaceable ANativeWindow, translates MotionEvent
and InputConnection callbacks and requests Choreographer ticks on demand.
Surface destruction suspends the window. The next surface reuses its tabs
and supplies fresh metrics. The shared font provider queries the Android
system matcher for font files, face indices and variation axes.

Use `browser_app::Application` for a browser window with tabs, navigation,
input routing and presentation. An existing run loop can drive the application
directly. Keep the application on the UI sequence. The notifier can run on
any thread and must enqueue work for later delivery on that sequence.

```rust
use platform::host::window::WindowEvent;
use browser_app::{Application, Options};
use std::sync::Arc;

let mut app = Application::new(
    Options { address: "https://example.org/".into(), ..Options::default() },
    services,
    Arc::new(move |message| ui_queue.post(message)),
)?;
app.handle_event(&window, WindowEvent::Attached(binding));
```

* Supply a `PlatformWindow` for each event. Deliver queued messages as
  `WindowEvent::Message(message)`. Send touch and gesture packets through
  `WindowEvent::Input`, physical keys through `WindowEvent::Keyboard` and
  native edits through the window's `TextInputProvider`.
* Mobile pans start immediately by default. A host that arbitrates gestures
  can send `WindowEvent::TouchArbitrationChanged` on the same ordered
  sequence as touch events. Use the first down's nonzero
  `unique_touch_event_id` as `start_id` for the entire sequence. Send
  `Pending` before that down or before the pan starts, then `Granted`
  when the system applies its decision. If the host separately reports
  enqueuing that grant, send `GrantQueued` then. Only requests already
  blocked remain pending until `Granted`. System takeover uses the
  existing touch cancel. No synthetic contact is needed.
* On backgrounding send `Suspended`. Keep the binding and the application
  alive. On foregrounding send `Resumed(metrics)` with current pixel size,
  scale and content safe area. Send focus separately using `Focused`.
  The display provider reports the current monitor. A native display link
  can stop sampling in the background.
* When the window closes, deliver `Exiting` and call `app.finish()?`.
  Dropping the application also stops the host. The default options use an
  ephemeral profile and disable the DevTools listener and crash report files.
  Supply a writable `user_data_dir` for persistent storage.
* Hosts with a blocking `WindowEventLoop` can use `browser_app::run`.
  `run_headless` takes window services and a clock factory for offscreen output.

The [external loop regression](../../apps/rechrom_desktop/tests/embedded_window.rs)
checks content height and presented pixels for both the mobile toolbar
and a host with no toolbar, before and after a monitor change during suspension. Run it with
`cargo test -p rechrom_app --test embedded_window`. The shared application's unit
tests live in `cargo test -p browser_app --lib`.

## Connecting a text client

Supply a [`TextInputProvider`](platform/src/text_input.rs) in
`WindowBinding::text_input`. Create one `ImeCommands` per window and share
it with the native callbacks. The application connects it at attachment.
On the UI thread, send `SetComposition`, `CommitText`, `FinishComposition`,
`SetSelection` or `ReplaceText` in native event order. These commands enter
the same browser queue as keys and pointer events. A native client that
mirrors edits locally can use `send_with_sequence` and match the echoed
`TextInputState::ime_sequence` before applying a reply.

The application routes edits to the focused Page, including the address
field. On an editor change it calls `cancel_composition` on the old native
client before publishing the new caret and state. Discard the old preedit
without sending a commit. `update_geometry` takes window-local logical
coordinates. `update_state(None)` clears the editor. Offsets use UTF-16
code units, relative to the preedit for `SetComposition` and to the start
of the field for selection and replacement.

## Standalone pages

Start with `ContextOptions::default()` for portable defaults, or override
individual fields on the system bundle. For example, a host can set an
overlap cap for page scrolling before creating a Page.

```rust
let mut options = platform_system::options();
options.input.scroll.page_overlap_limit = Some(40);
let host = browser::CreatePageHostEnvironmentWithOptions(800, 600, &options);
```

Set `BrowserContext::options` to the chosen bundle and reuse the context
across Pages. A window host captures `WindowServices::page_services()?` on
the UI sequence. Its `PageServices` value carries text preferences, cursor
size, time zone and factories for document-local services. The document
sequence borrows the value in `PageConfig::platform`. The constructor
`PageConfig::new(context, width, height, platform)` sets both borrowed fields.
The Page receives no window handle. A host without a window binding can use
`PageConfig::standalone(context, width, height)`.

The view supplies its scale and a `display::DisplayProperties` value for the
screen and safe area. Page preferences come from the embedder. Send updates
with `PageHostInput`, including `TextPreferences` for editing behavior and locale.
See [embedding a Page](../browser/README.md#embedding-an-independent-page)
for the minimal constructor and lower-level options.

## Connecting a display

The UI sequence receives three display capabilities in `WindowBinding`.
It retains the display provider, moves the output device to the presentation
sequence and connects VSync to the current screen. A monitor can serve several
windows. Moving one window updates its display and clock while keeping its
output surface alive.

For a standalone page, set the screen before creating the page. A fixed
`ScreenInfo` also implements `DisplayProvider`.

```rust
use platform::display::{ScreenInfo, ScreenRect};
let mut host = browser::CreatePageHostEnvironment(800, 600);
let mut screen = ScreenInfo::new(ScreenRect::new(0, 0, 1920, 1080), 1.0);
screen.available_rect = ScreenRect::new(0, 24, 1920, 1056);
host.environment.screen_info = Some(screen);
```

Send `PageHostInput::ScreenInfo(screen)` on a monitor change, even when
the viewport size stays the same. All local frames share screen coordinates
in DIPs, including negative desktop origins. Each frame keeps its own layout
viewport. Send the widget size and effective scale through `ResizeViewport`.
Use `PageHostInput::SafeAreaInsets` for the content view's CSS pixel insets.
The OS work area only affects `screen.avail*`.

A desktop host can send `WindowEvent::DisplayChanged` when monitor properties
change. If the monitor is temporarily unavailable, the app retains the last
valid reading. A host without a monitor starts with a virtual screen sized
to the initial window.

## Acquiring and presenting a frame

The display calls `OutputDevice::acquire_frame(FrameRequest)` for native,
Web and headless windows. The request carries output size and scale, the
presentation sequence and Viz damage in device pixels. Each device declares
`OutputDevice::Target`, the resource its renderer understands. For example,
a texture device can return `request.bind(texture, framebuffer_damage, submit)`
with a texture, its context and synchronization state held together by the
target. The renderer borrows it through `frame.target_mut()`.

`WindowBinding<T>` defaults to `dyn PixelBuffer` for the current browser
software renderer. Software devices use `request.bind_software` with a
buffer that supplies pixels, row stride and pixel format. A GPU-only target
can implement the frame contract without a CPU mapping. Drawing to one
requires a renderer that understands that target type.

Report any extra pixels that have lost their previous contents in
`framebuffer_damage`. Use an empty rectangle for a current buffer and
`request.bounds()` when previous contents are unknown. The renderer combines
this repair with the current scene damage. `SoftwareBuffer::acquire` handles
the single-buffer case, including skipped sequences, scale and size changes.

After drawing, `OutputFrame::present` consumes the frame and passes its
original target, clipped damage, swap acknowledgement and presentation
feedback to the bound operation. Keep only successfully submitted storage
for reuse. Dropping a candidate before submission releases its resources
without acknowledging a swap. Invalidate outstanding submissions when the
surface changes. An acknowledgement releases the scheduler slot. Presentation
feedback separately reports the display timestamp or why it is unavailable.

## Rendering preferences

* `ExecutionContextPreferences` supplies native line endings, the gzip
  header OS byte and the preferred WebGPU canvas format. A dedicated worker
  inherits the creator's gzip setting. User-Agent strings are independent.
* The frame carries its theme into style resolution and layout. Painting uses
  the text theme from the same fragment's document. The media controls style
  sheet cache distinguishes the desktop and mobile variants.
* The font backend supplies its metric policy. A catalog can retain immutable
  mapped bytes behind `SharedFontBytes`. The host owns the mapping until the
  last consumer releases it. Web can instead retain a `PlatformFont` and its
  Skia typeface on the same handle. The worker measures glyphs and fills
  masks through Canvas 2D on demand. Both layout and raster use the same
  per-face mapping from Unicode scalars to glyph IDs.
* On Linux, `BrowserSystemFontProvider` owns a `LinuxFontHost`. It resolves
  `MatchGeneric` through Chrome's Linux family preferences for the content
  script. The host and `LayoutLocale` share the script mapping in `text_break`.
  Named families use Skia's direct Fontconfig matching rules. Local sources
  match a PostScript or full name, and contextual fallback checks coverage
  and language. `OpenFace` remains a separate request.
* The compositor uses one configuration on the main and impl threads.
  `BrowserControlsMode` selects the controls metadata to send. Scroll curves,
  property trees and surface synchronization stay in the rendering pipeline.

## Adding a platform

* Put native calls in a target package. Select target dependencies in the
  embedding. Keep the `platform` contracts and normal dependencies of
  `browser` independent of any concrete implementation.
* Supply fixed host conventions as values. Keep command matching, editing,
  wheel conversion, page steps and tile selection with their engine owners.
  Use a provider for a live device, an OS operation or a subscription.
* A `TimerProvider` creates one `DeadlineTimer` per pool or fallback clock. Its two operations
  wait for a deadline and signal work. The executor picks the earliest
  task and rechecks it on every wake, including early or coalesced wakes.
* Translate native clock times at the display boundary. Enqueue the pulse on
  the host sequence. Page and compositor work runs on their own sequences.
* Test two different host configurations in the same process. The
  `iframe_lifecycle` regression covers widget settings after navigation and
  `runtime_consumers_use_injected_platform_services` checks dependencies.
