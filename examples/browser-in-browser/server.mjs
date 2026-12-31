// Local example and optional reverse-proxy backend. Serve only the built
// example and only relay to origins explicitly chosen by its operator.
import http from 'node:http';
import { subscribe } from 'node:diagnostics_channel';
import { existsSync, readFileSync } from 'node:fs';
import { open } from 'node:fs/promises';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { pipeline } from 'node:stream';
import { createRelay } from './relay.mjs';

const { values } = parseArgs({ options: {
  port: { type: 'string', default: '8080' },
  url: { type: 'string' },
  'allow-origin': { type: 'string', multiple: true, default: [] },
  'allow-socket': { type: 'string', multiple: true, default: [] },
  diagnostics: { type: 'boolean', default: false },
  'public-origin': { type: 'string' },
} });
const publicOrigin = values['public-origin'];
const base = fileURLToPath(new URL('../../', import.meta.url));
const site = resolve(base, process.env.CARGO_TARGET_DIR || 'target', 'examples/browser-in-browser');
if (!existsSync(resolve(site, 'rechrom/rechrom.wasm'))) {
  throw new Error('Build the example with bash examples/browser-in-browser/build.sh first');
}
if (publicOrigin) {
  if (new URL(publicOrigin).origin !== publicOrigin || !publicOrigin.startsWith('https://') || !values.url) {
    throw new Error('Public mode requires --public-origin https://host and an explicit --url');
  }
  if (existsSync(resolve(site, 'rechrom/scriptruntime.js'))) {
    throw new Error('Rebuild without --host-script before serving a public origin');
  }
}

function allowed(value, originOnly = false) {
  const url = new URL(value);
  if (!['https:', 'http:'].includes(url.protocol) || url.username || url.password ||
      (originOnly && value !== url.origin) || (publicOrigin && url.protocol !== 'https:') ||
      url.origin === publicOrigin) throw new Error('Invalid upstream origin');
  return url;
}
async function listen(server, port) {
  await new Promise((ok, fail) => {
    server.once('error', fail);
    server.listen(port, '127.0.0.1', ok);
  });
  return 'http://127.0.0.1:' + server.address().port;
}
async function file(req, res, name, type) {
  // Revalidate stable SDK URLs on each visit. Use the same open file for
  // metadata and bytes across a rebuild that replaces the file by rename.
  let handle;
  try {
    handle = await open(resolve(site, name));
    const { ino, size, mtimeNs, ctimeNs } = await handle.stat({ bigint: true });
    const tag = `"${ino}-${size}-${mtimeNs}-${ctimeNs}"`;
    res.setHeader('Content-Type', type);
    res.setHeader('Cache-Control', 'private, no-cache');
    res.setHeader('ETag', 'W/' + tag);
    // If-None-Match uses weak comparison on GET and HEAD (RFC 9110 §13.1.2).
    const validators = req.headers['if-none-match'];
    if (validators === '*' || validators?.split(',').some(v => v.trim().replace(/^W\//, '') === tag))
      return res.writeHead(304).end();
    res.setHeader('Content-Length', String(size));
    if (req.method === 'HEAD') return res.end();
    pipeline(handle.createReadStream(), res, () => {});
    handle = undefined; // the stream now owns the handle
  } catch (error) {
    res.writeHead(error.code === 'ENOENT' ? 404 : 500).end();
  } finally {
    await handle?.close();
  }
}

// With no arguments, a second loopback origin makes the demo reproducible
// without needing an external account, service or internet connection.
let fixture;
let url = values.url;
if (!url) {
  fixture = http.createServer((req, res) => {
    if (req.url === '/welcome.html') return file(req, res, 'welcome.html', 'text/html');
    res.writeHead(404).end();
  });
  url = (await listen(fixture, 0)) + '/welcome.html';
}
const origins = new Set([allowed(url).origin]);
for (const extra of values['allow-origin']) origins.add(allowed(extra, true).origin);
if (values.diagnostics) {
  const started = performance.now();
  const report = entry => {
    const elapsed = performance.now() - started;
    const seconds = Math.round(elapsed / 1000);
    const finishedMs = entry.outcome === 'rejected' ? undefined : Math.round(elapsed);
    console.log(JSON.stringify({ seconds, finishedMs, ...entry }));
  };
  // Only admitted exchanges contain a hostname, selected from the origins above.
  subscribe('rechrom.relay.exchange', report);
  subscribe('rechrom.relay.rejection', report);
}
const sockets = new Set(values['allow-socket']);
for (const value of sockets) {
  const entry = allowed(value, true);
  if (publicOrigin || !origins.has(value) ||
      (entry.protocol !== 'https:' && entry.hostname !== '127.0.0.1'))
    throw new Error('Sockets require a local server and an approved HTTPS or loopback origin');
}
const installSockets = sockets.size && (await import('./websocket-relay.mjs')).installSockets;
const relay = createRelay({ url, origins, sockets: Boolean(sockets.size) });
// The static server keeps the default Fetch transport at the same URL.
const home = readFileSync(resolve(site, 'index.html'), 'utf8')
  .replace('data-transport="fetch"', 'data-transport="proxy"');
const files = new Map([
  'main.js', 'proxy.mjs', 'style.css', 'welcome.html', 'rechrom/rechrom.wasm',
  'rechrom/devtools/backend.wasm', 'rechrom/devtools/client.html',
  'rechrom/rechrom.js', 'rechrom/wasi.js', 'rechrom/worker.js', 'rechrom/intl.js',
  'rechrom/fonts.js', 'rechrom/images.js', 'rechrom/audio.js', 'rechrom/video.js', 'rechrom/memory.js', 'rechrom/text_codec.js', 'rechrom/text_input.js', 'rechrom/scriptruntime.js',
].map(name => ['/' + name, name]));
const server = http.createServer({ maxHeaderSize: 65536, headersTimeout: 10000,
  requestTimeout: 60000, keepAliveTimeout: 10000 }, (req, res) => {
  res.setHeader('Cross-Origin-Opener-Policy', 'same-origin');
  res.setHeader('Cross-Origin-Embedder-Policy', 'require-corp');
  res.setHeader('Cross-Origin-Resource-Policy', 'same-origin');
  res.setHeader('X-Content-Type-Options', 'nosniff');
  if (req.headers.host !== host) return res.writeHead(403).end();
  if (req.url.startsWith('/proxy/')) {
    if (req.headers.origin !== origin || (req.headers['sec-fetch-site'] &&
        req.headers['sec-fetch-site'] !== 'same-origin')) return res.writeHead(403).end();
    return relay.handle(req, res);
  }
  if (!['GET', 'HEAD'].includes(req.method)) return res.writeHead(404).end();
  if (req.url === '/') {
    res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
    return res.end(home);
  }
  const name = files.get(req.url);
  if (!name) return res.writeHead(404).end();
  const type = name.endsWith('.html') ? 'text/html' : name.endsWith('.css') ? 'text/css'
    : name.endsWith('.wasm') ? 'application/wasm' : 'text/javascript';
  file(req, res, name, type);
});
server.maxConnections = 1024;
const address = await listen(server, Number(values.port));
const origin = publicOrigin ?? address;
const host = new URL(origin).host;
if (installSockets) installSockets(server, relay, origin, sockets);
console.log(`Rechrom Web demo listening at ${address}\nOpen ${origin}/`);
function stop() {
  server.close();
  fixture?.close();
  relay.destroy();
  setTimeout(() => server.closeAllConnections(), 5000).unref();
}
process.once('SIGTERM', stop);
process.once('SIGINT', stop);
