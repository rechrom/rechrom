import assert from 'node:assert/strict';
import http from 'node:http';
import { channel } from 'node:diagnostics_channel';
import { once } from 'node:events';
import { setTimeout as delay } from 'node:timers/promises';
import test from 'node:test';
import { ProxyHTTPTransport } from './proxy.mjs';
import { createRelay } from './relay.mjs';
import { checkArguments } from './check-launcher.mjs';

test('check launchers keep the selected page and accept repeated extra origins', () => {
  const url = 'https://app.example.org/';
  const defaults = ['static.example.org'];
  assert.deepEqual(checkArguments(url, defaults, []),
    ['--diagnostics', '--port', '0', '--url', url, '--allow-origin=https://static.example.org']);
  const args = ['--allow-origin', 'https://a.example.org', '--port', '8081',
    '--allow-origin=https://b.example.org:9443', '--allow-origin=https://static.example.org'];
  assert.deepEqual(checkArguments(url, defaults, args), [
    '--diagnostics', '--port', '8081', '--url', url, '--allow-origin=https://static.example.org',
    '--allow-origin=https://a.example.org', '--allow-origin=https://b.example.org:9443',
  ]);
  for (const flag of ['--public-origin', '--url', '--unknown']) {
    assert.throws(() => checkArguments(url, defaults, [flag, 'https://example.org']),
      { code: 'ERR_PARSE_ARGS_UNKNOWN_OPTION' });
  }
});

function observeExchanges(t, name = 'rechrom.relay.exchange') {
  const events = [];
  const sink = entry => events.push(entry);
  const exchanges = channel(name);
  exchanges.subscribe(sink);
  t.after(() => exchanges.unsubscribe(sink));
  return events;
}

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
    res.writeHead(201, 'Created: café', { 'Set-Cookie': ['a=1', 'b=2'] });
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
  assert.equal(response.statusText, 'Created: café');
  assert.deepEqual(response.headers.filter(([name]) => name === 'set-cookie'),
    [['set-cookie', 'a=1'], ['set-cookie', 'b=2']]);
  assert.deepEqual([...new Uint8Array(await new Response(response.body).arrayBuffer())], [0, 255]);
  time = 120_000;
  await assert.rejects(transport.start(request), /410/);
  await assert.rejects(transport.start(request), /closed/);
  assert.equal(errors.length, 1);
  assert.match(errors[0], /expired/);
});

test('an upstream 429 stays in the document, a relay 429 rejects the exchange', { timeout: 5000 }, async t => {
  const events = observeExchanges(t);
  const rejected = observeExchanges(t, 'rechrom.relay.rejection');
  const started = Promise.withResolvers(), release = Promise.withResolvers();
  let requests = 0;
  const { host, url } = await setup(t, async (req, res) => {
    requests++;
    started.resolve();
    await release.promise;
    res.writeHead(429, { 'Retry-After': '60' }).end('rate limited');
  }, { perSession: 1 });
  const network = globalThis.fetch;
  const outer = [];
  t.mock.method(globalThis, 'fetch', async (path, options) => {
    const response = await network(new URL(path, host), options);
    if (path === '/proxy/exchange') outer.push(response.status);
    return response;
  });
  const transport = await ProxyHTTPTransport.open();
  t.after(() => transport.close());
  const request = { url, method: 'GET', headers: [] };
  const pending = transport.start(request);
  await started.promise;
  try {
    await assert.rejects(transport.start(request), /Proxy exchange failed \(HTTP 429\)/);
  } finally {
    release.resolve();
  }
  const guest = await pending;
  assert.deepEqual(outer, [429, 200]);
  assert.equal(guest.status, 429);
  assert.equal(new Headers(guest.headers).get('retry-after'), '60');
  assert.equal(await new Response(guest.body).text(), 'rate limited');
  assert.equal(requests, 1);
  assert.deepEqual(events.map(e => [e.outcome, e.status]), [['forwarded', 429]]);
  assert.deepEqual(rejected, [{ outcome: 'rejected', relayStatus: 429, reason: 'per-session-limit' }]);
});

test('navigation diagnostics compare referrers without logging URLs', async t => {
  const events = observeExchanges(t);
  const { url, open, exchange } = await setup(t, (_, res) => {
    res.writeHead(400, { 'Content-Encoding': 'gzip', 'Content-Length': '55' }).end();
  });
  const token = await open();
  const page = url + '/private-page?q=private-query';
  const cases = [
    ['navigate', page, true, 'same-path-and-query'],
    ['navigate', page + '-changed', true, 'same-path'],
    ['navigate', url + '/private-other', true, 'different'],
    ['navigate', 'invalid private-ref', true, undefined],
    ['cors', page, false, undefined],
    ['private-mode', page, null, undefined],
    [undefined, undefined, null, undefined],
  ];
  for (const [mode, ref, navigation, match] of cases) {
    const headers = mode ? [['Sec-Fetch-Mode', mode], ['Referer', ref]] : [];
    const response = await exchange(token, { method: 'HEAD', url: page, headers });
    assert.equal(response.status, 200);
    assert.equal(await response.text(), '');
    const entry = events.at(-1);
    assert.equal(entry.navigation, navigation);
    assert.equal(entry.referrerMatch, match);
    assert.equal(entry.contentEncodingPresent, true);
    assert.equal(entry.status, 400);
  }
  assert.equal(events.length, cases.length);
  assert.ok(!JSON.stringify(events).includes('private-'));
  assert.ok(!JSON.stringify(events).includes(token));
});

test('a relay challenge stops the lease once, while guest challenges reach the document', async t => {
  const { host, url } = await setup(t, (_, res) => {
    res.writeHead(403, { 'CF-Mitigated': 'challenge', 'Content-Type': 'text/html' });
    res.end('<title>Verify</title>');
  });
  const network = globalThis.fetch;
  let blocked = '/proxy/session';
  t.mock.method(globalThis, 'fetch', (path, options) => path === blocked
    ? Promise.resolve(new Response('Verify', {
        status: 403, headers: { 'CF-Mitigated': 'challenge', 'CF-Ray': 'abc-test' },
      }))
    : network(new URL(path, host), options));
  await assert.rejects(ProxyHTTPTransport.open(), /Cloudflare.*session.*abc-test/);

  const errors = [];
  const request = { url, method: 'GET', headers: [] };
  blocked = '';
  const transport = await ProxyHTTPTransport.open(error => errors.push(error.message));
  t.after(() => transport.close());
  await assert.rejects(transport.start({ ...request, url: 'https://another.test/private?q=1' }),
    { message: 'Proxy origin not allowed (HTTP 403): https://another.test. Check --allow-origin.' });
  const guest = await transport.start(request);
  assert.equal(guest.status, 403);
  assert.equal(await new Response(guest.body).text(), '<title>Verify</title>');
  assert.deepEqual(errors, []);

  blocked = '/proxy/heartbeat';
  await transport.heartbeat();
  assert.match(errors[0], /Cloudflare.*heartbeat.*abc-test/);
  await assert.rejects(transport.start(request), /closed/);
  assert.equal(errors.length, 1);

  blocked = '/proxy/exchange';
  const next = await ProxyHTTPTransport.open(error => errors.push(error.message));
  t.after(() => next.close());
  await assert.rejects(next.start(request), /Cloudflare.*exchange.*abc-test/);
  assert.equal(errors.length, 2);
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
  const events = observeExchanges(t);
  const rejected = observeExchanges(t, 'rechrom.relay.rejection');
  const { open, send, exchange } = await setup(t, () => assert.fail('unexpected request'), { maxSessions: 1 });
  const token = await open();
  assert.equal((await send('session')).status, 503);
  const denied = await exchange(token, { url: 'https://another.test/private?value=hidden' });
  assert.equal(denied.status, 403);
  assert.equal(denied.headers.get('x-rechrom-error'), 'origin-denied');
  assert.equal((await exchange(token, { method: 'CONNECT' })).status, 405);
  assert.equal((await exchange(token, { url: 'invalid target' })).status, 400);
  assert.equal((await send('session', token, { method: 'DELETE' })).status, 204);
  assert.equal((await exchange(token)).status, 410);
  assert.notEqual(await open(), token);
  assert.deepEqual(events, []);
  // Exact records also verify that no unapproved host or request data leaked.
  assert.deepEqual(rejected, [
    { outcome: 'rejected', relayStatus: 503, reason: 'session-capacity' },
    { outcome: 'rejected', relayStatus: 403, reason: 'origin-denied' },
    { outcome: 'rejected', relayStatus: 405, reason: 'method-denied' },
    { outcome: 'rejected', relayStatus: 400, reason: 'invalid-request' },
    { outcome: 'rejected', relayStatus: 410, reason: 'session-unavailable' },
  ]);
});

test('each heartbeat extends only its own lease, expiry cancels a pending request', { timeout: 4000 }, async t => {
  const events = observeExchanges(t);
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
  assert.deepEqual(events.map(e => e.outcome), ['session-closed']);
});

test('bounded admission, absolute deadline, and cancellation while streaming', { timeout: 4000 }, async t => {
  const events = observeExchanges(t);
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
  assert.deepEqual(events.map(e => e.outcome), ['timeout', 'client-closed']);
  assert.ok(events.every(e => !e.error));
});

test('relay reports truncation after HTTP 200 separately from status and connection errors', { timeout: 4000 }, async t => {
  const events = observeExchanges(t);
  const body = Promise.withResolvers();
  const { url, open, exchange } = await setup(t, (req, res) => {
    if (req.method === 'HEAD') return res.writeHead(400, { 'Content-Length': '55' }).end();
    if (req.url === '/reset') return res.destroy();
    res.writeHead(200, { 'Content-Length': '10', 'Set-Cookie': 'private-test-value' });
    res.write('hello');
    body.resolve(res);
  });
  const token = await open();
  const response = await exchange(token, { url: url + '/private-test-value' });
  assert.equal(response.status, 200);
  assert.deepEqual(events, []);
  const reader = response.body.getReader();
  await reader.read();
  (await body.promise).destroy();
  await assert.rejects(reader.read());
  const reset = await exchange(token, { url: url + '/reset' });
  assert.equal(reset.status, 502);
  assert.equal(reset.headers.get('x-rechrom-error'), 'upstream-error');
  const head = await exchange(token, { method: 'HEAD' });
  assert.equal(head.status, 200);
  assert.equal(await head.text(), '');
  assert.deepEqual(events.map(e => [e.outcome, e.status]), [
    ['upstream-incomplete', 200], ['upstream-error', undefined], ['forwarded', 400],
  ]);
  assert.ok(!JSON.stringify(events).includes('private-test-value'));
  assert.ok(!JSON.stringify(events).includes(token));
});
