# Browser in browser

This example loads the [Web package](../../apps/rechrom_web) in a full-window
canvas. The outer page owns the canvas and startup status. The address bar,
tabs and `welcome.html` document are rendered by Rechrom.

The default build uses the outer worker's `Intl` services and Binaryen's
`wasm-opt -Oz`. Use `--dedup` for the lighter Binaryen pass that merges
duplicate functions when optimizing for Brotli delivery. Pass `--no-intl` for basic Unicode and JavaScript support
without ECMA-402, or `--full-intl` for bundled ICU4X services. Both options
remove the host Intl imports and omit `intl.js`. Follow the
[Web build instructions](../../apps/rechrom_web/README.md#build) to install
Binaryen, or pass `--compact` to the build script to skip that step.
Run these commands from the repository root.

```sh
rustup target add wasm32-wasip1-threads
bash examples/browser-in-browser/build.sh
python3 examples/browser-in-browser/serve.py
```

Open [localhost](http://127.0.0.1:8080/). Use the supplied server for the
cross-origin isolation headers required by WebAssembly threads. A different
port can be selected with `--port`.

Click **Run JavaScript** inside the inner page. Each click updates the button
and document title. QuickJS is the default. Try scrolling and resizing the canvas. The Python
server uses the default credential-free, same-origin GET adapter.

For a **trusted local page** you can run the inner scripts in the outer
browser's VM. Rechrom still owns the document and all pixels in the canvas.

```sh
bash examples/browser-in-browser/build.sh --compact --host-script --minimal-web-api --no-intl
python3 examples/browser-in-browser/serve.py
```

This experimental mode requires JSPI. Guest code has access to Worker
capabilities. See [host script limits and the Chromium test](../../apps/rechrom_web/README.md#experimental-host-javascript-runtime).

## Node relay

Node 22 or newer, no npm dependencies. From the repository root run

```sh
bash examples/browser-in-browser/build.sh --compact --minimal-web-api --no-intl
node examples/browser-in-browser/server.mjs
```

Open <http://127.0.0.1:8080/>. The Node server enables the relay on the
home page and reserves `/proxy/*` for HTTP requests and session management.
By default it starts a second loopback server on an ephemeral port for
`welcome.html`. Check the inner address bar and click **Run JavaScript**.
For direct Fetch at the same URL, run the Python server instead.

For a site you operate, specify its initial URL and every extra origin
needed for subresources and redirects. Use the standard build if the site
needs images or other features omitted by the minimal preset.

```sh
node examples/browser-in-browser/server.mjs --port 8080 \
  --url https://app.example.org/ --allow-origin https://static.example.org
```

The server admits only the initial origin and repeated `--allow-origin`
entries. Each entry allows **all paths** on that origin. Use dedicated, trusted
origins without privileged network access. Rechrom requests one HTTP hop at
a time. The relay uses Node's HTTP and HTTPS agents, streams both directions
with backpressure, and forwards only the inner request headers. The outer
request is a same-origin POST. The base64 JSON `X-Rechrom-Exchange` header
carries request or response metadata, preserving duplicate fields and
redirects. The outer Fetch decodes the body. Treat these headers as sensitive.

### Session and capacity

Each example browser opens one proxy session shared across its tabs. The
opaque token stays in memory. A heartbeat every 30 seconds renews a 90-second
lease. Closing the browser deletes it. Expired leases reject new exchanges
immediately and the reaper cancels outstanding work within five seconds.
A suspended tab may miss heartbeats and need a reload. Cookies and login
state belong to the Rechrom profile. Agents share idle sockets across sessions
so avoid upstreams using connection-bound authentication.

The process defaults to 512 sessions, 32 outstanding exchanges per session
and 192 overall, including work queued by the agents. Saturation returns
429 or 503. Each protocol has up to 128 sockets with 64 per origin and 8
idle sockets per origin. Requests have a 45-second absolute deadline,
8 MiB upload limit and 32 KiB encoded metadata limit. This example supports
HTTP(S), with no CONNECT, protocol upgrades or WebSocket tunneling.

### Hosting

Node listens on loopback. Put it behind an HTTPS reverse proxy on a dedicated
origin. Preserve Host, Origin and the private relay headers. Configure header
buffers of at least 64 KiB, disable buffering and caching for `/proxy/*`,
and preserve COOP/COEP for the app. Serve static assets including Wasm from
the same build. For example, with the reverse proxy already configured, run

```sh
node examples/browser-in-browser/server.mjs --public-origin https://demo.example.org \
  --url https://app.example.org/ --allow-origin https://static.example.org
```

Public mode requires HTTPS upstreams and rejects the experimental
`--host-script` build. Keep authentication, per-user rate limiting, egress
filtering (including private networks and metadata services) and request log
redaction at your deployment boundary. An Origin check and the relay lease
do not authenticate a user. Sessions are process-local. Route each browser's
session, heartbeats and exchanges to the same instance if running replicas.
Restarting an instance discards its leases.

Run the local regression suite with `node --test examples/browser-in-browser/relay.test.mjs`.
