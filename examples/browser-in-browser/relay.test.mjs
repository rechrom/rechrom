import assert from 'node:assert/strict';
import http from 'node:http';
import { once } from 'node:events';
import { setTimeout as delay } from 'node:timers/promises';
import test from 'node:test';
import { ProxyHTTPTransport } from './proxy.mjs';
import { createRelay } from './relay.mjs';

async function listen(t, listener) {
  const server = http.createServer(listener).listen(0, '127.0.0.1');
  await once(server, 'listening');
  t.after(() => { server.close(); server.closeAllConnections(); });
  return 'http://127.0.0.1:' + server.address().port;
}

async function setup(t, handler, options = {}) {
  const url = await listen(t, handler);
  const relay = createRelay({ url, origins: new Set([url]), ...options });
  t.after(() => relay.destroy());
  const host = await listen(t, relay.handle);
  function send(route, token, options = {}) {
    return fetch(host + '/proxy/' + route, {
      method: 'POST', ...options,
      headers: { ...(token ? { 'X-Rechrom-Session': token } : {}), ...options.headers },
    });
  }
  async function open() {
    const response = await send('session');
    assert.equal(response.status, 201);
    return (await response.json()).token;
  }
  function exchange(token, request = {}, body = null, signal) {
    return send('exchange', token, { signal, body, headers: {
      Cookie: 'host=private', Authorization: 'Bearer outer',
      'X-Rechrom-Exchange': btoa(JSON.stringify({ url, method: 'GET', headers: [], ...request })),
    } });
  }
  return { host, open, send, exchange, url };
}

test('the Web adapter renews its lease and reports expiry without opening a replacement', async t => {
  let time = 0;
  const { host, url } = await setup(t, (req, res) => {
    res.writeHead(201, { 'Set-Cookie': ['a=1', 'b=2'] });
    req.pipe(res);
  }, { now: () => time });
  // Supply only the relative URL resolution normally provided by the browser.
  const network = globalThis.fetch;
  t.mock.method(globalThis, 'fetch', (path, options) => network(new URL(path, host), options));
  const errors = [];
  const transport = await ProxyHTTPTransport.open(error => errors.push(error.message));
  t.after(() => transport.close());
  assert.equal(transport.url, url);
  time = 30_000;
  await transport.heartbeat();
  time = 90_000;
  const request = { method: 'POST', url, headers: [], body: new Uint8Array([0, 255]) };
  const response = await transport.start(request);
  assert.equal(response.status, 201);
  assert.deepEqual(response.headers.filter(([name]) => name === 'set-cookie'),
    [['set-cookie', 'a=1'], ['set-cookie', 'b=2']]);
  assert.deepEqual([...new Uint8Array(await new Response(response.body).arrayBuffer())], [0, 255]);
  time = 120_000;
  await assert.rejects(transport.start(request), /410/);
  await assert.rejects(transport.start(request), /closed/);
  assert.equal(errors.length, 1);
  assert.match(errors[0], /expired/);
});

test('preserves binary POST, duplicate cookies and a single redirect hop, reuses sockets across sessions', async t => {
  const seen = [];
  const { open, exchange } = await setup(t, async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    seen.push({ socket: req.socket, headers: req.headers, method: req.method });
    res.writeHead(302, { Location: '/next', 'Set-Cookie': ['id=1', 'color=blue'] });
    res.end(Buffer.concat(chunks));
  });
  const response = await exchange(await open(), {
    method: 'POST', headers: [['Origin', 'https://page.test'], ['Cookie', 'id=42']],
  }, new Uint8Array([255, 0, 5]));
  assert.equal(response.status, 200);
  assert.equal(response.headers.has('set-cookie'), false);
  const head = JSON.parse(atob(response.headers.get('x-rechrom-exchange')));
  assert.equal(head.status, 302);
  assert.deepEqual(head.headers.filter(([name]) => name === 'set-cookie'),
    [['set-cookie', 'id=1'], ['set-cookie', 'color=blue']]);
  assert.deepEqual([...new Uint8Array(await response.arrayBuffer())], [255, 0, 5]);
  assert.equal(seen.length, 1);
  assert.equal(seen[0].method, 'POST');
  assert.equal(seen[0].headers.origin, 'https://page.test');
  assert.equal(seen[0].headers.cookie, 'id=42');
  assert.equal(seen[0].headers.authorization, undefined);
  await (await exchange(await open())).arrayBuffer();
  assert.equal(seen[1].socket, seen[0].socket);
  assert.equal(seen[1].headers.cookie, undefined);
});

test('a burst from multiple browsers shares a bounded pool without mixing identities', async t => {
  let active = 0, peak = 0;
  const { open, exchange } = await setup(t, (req, res) => {
    peak = Math.max(peak, ++active);
    res.once('finish', () => active--);
    setTimeout(() => res.end(req.headers.cookie), 10);
  });
  const users = await Promise.all(Array.from({ length: 16 }, open));
  await Promise.all(Array.from({ length: 128 }, async (_, i) => {
    const id = i % users.length;
    const cookie = 'user=' + id;
    const response = await exchange(users[id], { headers: [['Cookie', cookie]] });
    assert.equal(response.status, 200);
    assert.equal(await response.text(), cookie);
  }));
  assert.ok(peak <= 64);
});

test('only approved origins and live session tokens can reach the upstream', async t => {
  const { open, send, exchange } = await setup(t, () => assert.fail('unexpected request'), { maxSessions: 1 });
  const token = await open();
  assert.equal((await send('session')).status, 503);
  assert.equal((await exchange(token, { url: 'https://another.test/' })).status, 403);
  assert.equal((await exchange(token, { method: 'CONNECT' })).status, 405);
  assert.equal((await send('session', token, { method: 'DELETE' })).status, 204);
  assert.equal((await exchange(token)).status, 410);
  assert.notEqual(await open(), token);
});

test('each heartbeat extends only its own lease, expiry cancels a pending request', { timeout: 4000 }, async t => {
  let time = 0;
  const started = Promise.withResolvers();
  const { send, open, exchange } = await setup(t, () => started.resolve(), { now: () => time });
  const stale = await open(), live = await open();
  const pending = exchange(stale);
  await started.promise;
  time = 30_000;
  assert.equal((await send('heartbeat', live)).status, 204);
  time = 90_000;
  assert.equal((await send('heartbeat', stale)).status, 410);
  assert.equal((await pending).status, 410);
  assert.equal((await send('heartbeat', live)).status, 204);
  time = 180_000;
  assert.equal((await send('heartbeat', live)).status, 410);
});

test('bounded admission, absolute deadline, and cancellation while streaming', { timeout: 4000 }, async t => {
  const started = Promise.withResolvers(), closed = Promise.withResolvers();
  const { url, send, exchange, open } = await setup(t, (req, res) => {
    if (req.url === '/stream') {
      res.write('first');
      res.once('close', closed.resolve);
    } else started.resolve();
  }, { perSession: 1, maxInFlight: 1, requestMs: 350 });
  const first = await open(), other = await open();
  const pending = exchange(first);
  await started.promise;
  assert.equal((await exchange(first)).status, 429);
  assert.equal((await exchange(other)).status, 503);
  await delay(50);
  assert.equal((await send('heartbeat', first)).status, 204);
  assert.equal((await pending).status, 504);
  const controller = new AbortController();
  const stream = await exchange(other, { url: url + '/stream' }, null, controller.signal);
  assert.equal(new TextDecoder().decode((await stream.body.getReader().read()).value), 'first');
  controller.abort();
  await closed.promise;
});
