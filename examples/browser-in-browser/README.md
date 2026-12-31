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

### Troubleshoot a verification loop

In the outer browser's Network panel, preserve the log and check the response
headers of the failing `/proxy/` request. Cloudflare marks a
[Challenge Page](https://developers.cloudflare.com/cloudflare-challenges/challenge-types/challenge-pages/detect-response/)
with `cf-mitigated: challenge`. A 403 with `X-Rechrom-Error: origin-denied`
comes from the relay. Check the origin of each redirect and required resource
against the server configuration. Do not share the session or exchange headers.

If Fetch receives a Challenge Page for a relay endpoint, the example stops sending
heartbeats and reports the route and Ray ID when available. A background
Fetch cannot show an interactive page. For deployments behind Cloudflare,
see [Turnstile pre-clearance](https://developers.cloudflare.com/cloudflare-challenges/challenge-types/challenge-pages/#compatibility-limitations)
on the host page. A challenge inside the exchange is rendered by Rechrom.

To check the guest browser, run this separate local diagnostic session
with the standard QuickJS build and open `http://127.0.0.1:8090/`.

```sh
node examples/browser-in-browser/server.mjs --port 8090 \
  --url https://debug.challenges.cloudflare.com/ \
  --allow-origin https://challenges.cloudflare.com \
  --allow-origin https://fonts.googleapis.com --allow-origin https://fonts.gstatic.com \
  --allow-origin https://www.cloudflare.com
```

Opening the [same tool](https://debug.challenges.cloudflare.com/) directly
tests the outer browser. Compare the two results using Cloudflare's
[troubleshooting guide](https://developers.cloudflare.com/cloudflare-challenges/troubleshooting/challenge-solve-issues/).

For a temporary loopback port and redacted diagnostics, run
`node examples/browser-in-browser/cf-check.mjs`. The separate
`node examples/browser-in-browser/google-check.mjs` launcher opens
`https://www.google.com/` and allows the static origins `www.gstatic.com`,
`fonts.gstatic.com` and `ssl.gstatic.com` over HTTPS. The Google launcher
also allows `https://recaptcha.google.com` for the human verification
frame listed in [Google's CSP guidance](https://developers.google.com/recaptcha/docs/faq).
The Google check also allows the two HTTPS origins `play.google.com` and
`ogads-pa.clients6.google.com` observed during a home page load. These
permissions cover all paths on each origin. The launcher does not submit
searches or interact with verification widgets.

Each launcher starts its own loopback relay. It does not inherit the settings
of another running relay. Both accept `--port` and repeated `--allow-origin`
arguments, for example `--allow-origin https://static.example.org`. Supply
only trusted origins. The initial URL and diagnostics stay fixed. Unknown
options are errors. The standalone server's defaults are unchanged.

After building the example with QuickJS, run
`python3 apps/rechrom_web/tests/redirect_fragment.py` to check redirect
fragment handling. The test uses Python Playwright, Chromium and two
loopback origins. It compares the document URL, referrer and HTTP request
targets, including a Location ending in an explicit empty fragment.

Both launchers enable the server's optional `--diagnostics` flag.
The `rechrom.relay.rejection` channel reports the relay's own refusals
before forwarding, using only `outcome: rejected`, `relayStatus` and a
fixed reason. The server does not log rejected destinations. A local
`relayStatus` of 429 means the session hit its concurrent request limit.
An upstream `status` of 429 appears in the exchange log instead. Requests
rejected by the HTTP server before reaching the relay, or by a reverse
proxy in front of it, must be checked at that layer.

The `rechrom.relay.exchange` channel is separate. Each admitted
exchange reports one terminal outcome. The `status` field describes the
upstream response headers when available. A `forwarded` outcome means
the relay finished writing the response, including error responses.
It says nothing about the verification result.

- `finishedMs` is the elapsed time since server diagnostics started.
  Subtract `durationMs` to estimate when the relay began forwarding.
  Overlapping requests can finish out of order.
- `navigation` is true for a reported navigation (including frames), false
  for a known non-navigation mode, and null for missing or unrecognized
  metadata. It does not identify the initiator or prove user interaction.
- For navigations with an HTTP(S) referrer, `referrerMatch` compares that
  referrer to this request. `same-path-and-query` and `same-path` require
  matching origins and paths. The latter means the query strings differ.
  Otherwise the result is `different`. A referrer can be shortened by policy
  or carried across a redirect. The comparison uses the referrer of this
  request only. Neither the URL nor the referrer is recorded.
- `contentEncodingPresent` reports the presence of the response field. It
  does not indicate whether a body was received or decoded.

For incomplete exchanges, check `outcome`.

- `client-closed` means the connection to the relay closed first.
- `proxy-tunnel` indicates failure to establish an outbound proxy tunnel.
  The proxy's status, if available, appears separately as `proxyStatus`.
- `upstream-error` and `upstream-incomplete` distinguish request errors
  from a response cut short after headers. Timeouts and session closure
  have their own outcomes.

If a failure occurs before the relay sends headers, check the outer
`X-Rechrom-Error` field. Once streaming starts, the status and headers
cannot change. Check the terminal outcome even if you see HTTP 200.

On networks that require an outbound proxy, use Node's
[environment proxy support](https://nodejs.org/api/http.html#built-in-proxy-support)
with `NODE_USE_ENV_PROXY=1` and include loopback in `NO_PROXY` for local tests.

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
8 MiB upload limit and 32 KiB encoded metadata limit. The HTTP exchange endpoint rejects
CONNECT and protocol upgrades.

### Optional WebSocket relay

Install the example's pinned `ws` dependency with
`npm ci --ignore-scripts --prefix examples/browser-in-browser`. Enable a
specific socket origin separately from HTTP. A public teaching sheet
linked by [its author](https://bbs.wps.cn/topic/101686) is one example.

```sh
node examples/browser-in-browser/kdocs-check.mjs --allow-socket https://www.kdocs.cn
```

Paste the public sheet URL in the guest address bar once the browser is
ready. A viewing link can expire or change permissions. Only the local
server accepts `--allow-socket`. The named HTTPS origin must already be
allowed for HTTP. Loopback fixtures may use HTTP on 127.0.0.1. Each socket
requires a live browser lease and a matching guest page origin. Sessions
share the existing request cap. The relay limits each message to 8 MiB,
does not follow redirects or forward any cookies, and closes sockets on
lease expiry. It provides no raw TCP tunnel.

For local tests, run `node --test examples/browser-in-browser/*.test.mjs`
and `python3 apps/rechrom_web/tests/websocket.py`. The Python test needs
aiohttp, Playwright, Chromium and a built standard example. Set `CHROMIUM`
to the host executable if needed.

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

## KDocs sign-in check

Build the standard Web example, then run
`node examples/browser-in-browser/kdocs-check.mjs`. Open the printed loopback
URL in a browser supporting WebAssembly threads. The document list redirects
to the WPS account page. The launcher uses the same relay and redacted
diagnostics as the other manual checks. It does not enter credentials,
accept agreements or request SMS codes. Use a test account and enter any
codes only in the WPS page. Leave the terminal open while using the demo.

The origin list covers sign-in and common WebOffice viewer hosts. To check a
shared document, paste its HTTPS link into the guest address bar. Other
document hosts and regional CDNs may require explicit HTTPS origins via
`--allow-origin`. Never enable arbitrary destinations or allow local desktop
bridge ports. The service can require verification or refuse a request.
The optional socket relay has been tested for anonymous viewing. Access to
private sheets and collaborative editing remain unverified.
