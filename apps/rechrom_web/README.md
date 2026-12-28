# Rechrom for the web

This package embeds one Rechrom application in a canvas. The application
creates the desktop browser UI and loads a separate document into its active
tab. Rechrom handles DOM, JavaScript, layout, paint, compositing and input.
The outer browser supplies Fetch, Workers, timing and Canvas 2D presentation.

## Build

From the repository root with the pinned Rust toolchain, run

```sh
rustup target add wasm32-wasip1-threads
bash apps/rechrom_web/build.sh
```

The build places the ES module, worker entry point, WASI adapter and WASM
binary together in `target/web/`. Keep these four files in the same directory.
To create a local npm tarball run `npm pack` from the output directory.

## Embed

Give the canvas a CSS width and height. Serve the files over HTTPS or
localhost with the following response headers. Serve the binary as
`application/wasm`. The shared memory used by Rust threads requires
cross-origin isolation.

```http
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Embedder-Policy: require-corp
Cross-Origin-Resource-Policy: same-origin
```

```js
import { createBrowser } from './rechrom.js';

const browser = await createBrowser({
  canvas: document.querySelector('canvas'),
  url: new URL('./welcome.html', location.href).href,
  onTitle(title) { document.title = title; },
});
// Call browser.dispose() when removing the canvas.
```

See [browser-in-browser](../../examples/browser-in-browser) for a complete
example and local HTTP server.

## Host boundary

Each instance shares one WebAssembly memory among its own workers. One worker
owns the application event loop. A thread created by the engine runs
`wasi_thread_start` in another worker with that memory. The outer UI thread
does not block on Rust. The host supplies animation frames on demand, copies
the rendered RGBA buffer before releasing its lease, and reports that Canvas
does not expose a physical presentation timestamp.

The shared network service admits requests by priority and applies request
policy on each hop. The Web adapter sends one prepared request through Fetch.
It exposes the response headers first, reads the decoded body only when
requested, and aborts the transfer when the loader drops it. Fetch does not
expose redirect targets in manual mode. This adapter rejects redirects so
no hop can silently bypass the shared policy.

This experimental host is intended for trusted examples on a dedicated
origin. Its network provider accepts same-origin GET requests without
credentials or redirects. No HTTP proxy is included. Raw sockets, host files,
system clipboard access, persistent profiles and native dialogs are
unavailable. Keyboard input currently covers direct keys without IME
composition. A primary pointer maps to mouse input. The Web host needs a
browser with WASM threads, tail calls, module workers and Fetch byte streams
with BYOB readers.
