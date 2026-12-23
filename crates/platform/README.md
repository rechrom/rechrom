# Embedding a Page

The application selects providers in `apps/rechrom/src/main.rs`. An embedder
can depend on `browser` and `platform` alone. It can also use
`platform_system::services()` for the current target without creating a
desktop event loop.

| Lifetime | Input from the host | Browser owner |
| --- | --- | --- |
| Browser context | `PlatformServices` supplies fonts, media, pointer devices, colors, user agent facts, available parallelism, deadline timers and thread initialization | `BrowserContext` shares these services, network options and executors across pages |
| Page and its local frames | `InputPreferences`, `RendererTheme` and `CompositorPreferences` in the page environment | The widget installs input conventions on document attachment and passes the initial compositor configuration through `ProxyImplInit` |
| Window | `WindowServices`, `PlatformWindow` and `WindowEventLoop` supply system operations and events | The application owns tabs, controls, navigation and surface routing |
| Window on a display | `DisplayProvider::screen_info()` reads the monitor nearest this window | The UI sequence delivers the current `ScreenInfo` to all pages of the window |
| Output surface | `OutputDevice` prepares a render target and presents buffers | The window presentation sequence owns the device until the surface is released |
| Display timing | `VSyncProvider` delivers monotonic `VSyncTick` samples | `ExternalBeginFrameSource` owns frame sequence numbers, demand and delivery |

## Standalone hosts

Start with `PlatformServices::default()` for portable defaults, or override
individual fields on the system bundle. For example, a host can set an
overlap cap for page scrolling before creating a Page.

```rust
let mut services = platform_system::services();
services.input.scroll.page_overlap_limit = Some(40);
let host = browser::CreatePageHostEnvironmentWithPlatform(800, 600, &services);
```

With a shared `BrowserContext`, use `context.page_environment(size)` and
`context.create_page(host, client, scripting)`. Override the host's input
settings before creation. A navigation reuses the same widget settings.
Editing behavior and locale can still change through
`PageHostInput::InteractionTextSettings`. A custom loader or JavaScript
runtime can use the lower-level `Page::CreateWithThreads` constructor.

## Connecting a display

The UI sequence receives three independent capabilities in `WindowBinding`.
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

## Rendering preferences

* `ExecutionContextPreferences` supplies native line endings, the gzip
  header OS byte and the preferred WebGPU canvas format. A dedicated worker
  inherits the creator's gzip setting. User-Agent strings are independent.
* The frame carries its theme into style resolution and layout. Painting uses
  the text theme from the same fragment's document. The media controls style
  sheet cache distinguishes the desktop and mobile variants.
* The font backend supplies its metric policy. A catalog can retain immutable
  mapped bytes behind `SharedFontBytes`. The host owns the mapping until the
  last consumer releases it.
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
