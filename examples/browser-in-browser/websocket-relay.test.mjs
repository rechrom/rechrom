import assert from 'node:assert/strict';
import { once } from 'node:events';
import http from 'node:http';
import test from 'node:test';
import { WebSocket, WebSocketServer } from 'ws';
import { createRelay } from './relay.mjs';
import { installSockets } from './websocket-relay.mjs';

async function fixture(t, options = {}) {
  const upstream = new WebSocketServer({ port: 0, host: '127.0.0.1' });
  await once(upstream, 'listening');
  const url = 'http://127.0.0.1:' + upstream.address().port;
  const relay = createRelay({ url, sockets: true, origins: new Set([url]), ...options });
  const server = http.createServer(relay.handle).listen(0, '127.0.0.1');
  await once(server, 'listening');
  const host = 'http://127.0.0.1:' + server.address().port;
  installSockets(server, relay, host, new Set([url]));
  t.after(() => {
    relay.destroy();
    for (const client of upstream.clients) client.terminate();
    server.close();
    upstream.close();
  });
  const response = await fetch(host + '/proxy/session', { method: 'POST' });
  const { token } = await response.json();
  function connect(extra = {}) {
    const client = new WebSocket(host.replace('http:', 'ws:') + '/proxy/socket', {
      origin: host, headers: { cookie: 'outer=private' },
    });
    client.on('open', () => client.send(JSON.stringify({
      url: url.replace('http:', 'ws:') + '/echo', protocols: ['test'], origin: url, token, ...extra,
    })));
    return client;
  }
  return { connect, upstream, url, host, token };
}

test('socket admission requires a live lease and independently approved page and target', async t => {
  const { connect, upstream } = await fixture(t);
  let calls = 0;
  upstream.on('connection', () => calls++);
  for (const extra of [{ token: 'invalid' }, { origin: 'https://other.invalid' },
    { url: 'ws://other.invalid/', origin: 'http://other.invalid' }, { url: 'file:///test' }]) {
    const client = connect(extra);
    const [code] = await once(client, 'close');
    assert.equal(code, 1006);
  }
  assert.equal(calls, 0);
});

test('socket shares admission and cancellation but never forwards ambient cookies', async t => {
  const { connect, upstream, host, url, token } = await fixture(t, { perSession: 1 });
  const accepted = once(upstream, 'connection');
  const first = connect();
  const opened = once(first, 'message');
  const [, request] = await accepted;
  assert.equal(request.headers.origin, url);
  assert.equal(request.headers.cookie, undefined);
  assert.deepEqual(JSON.parse((await opened)[0]), { open: 'test' });
  assert.equal((await once(connect(), 'close'))[0], 1006);
  const closed = once(first, 'close');
  const result = await fetch(host + '/proxy/session', {
    method: 'DELETE', headers: { 'X-Rechrom-Session': token },
  });
  assert.equal(result.status, 204);
  assert.equal((await closed)[0], 1006);
});
