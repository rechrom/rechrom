// A Challenge Page on the outer Fetch cannot be displayed by the guest.
// Check only the relay headers. The encapsulated response belongs to Rechrom.
// https://developers.cloudflare.com/cloudflare-challenges/challenge-types/challenge-pages/detect-response/
function relayChallenge(response, route) {
  if (response.headers.get('cf-mitigated') !== 'challenge') return;
  const ray = response.headers.get('cf-ray');
  return new Error(`Cloudflare challenged /proxy/${route} (HTTP ${response.status}${ray ? ', Ray ID ' + ray : ''}). ` +
    'Complete verification on the host site in your browser, then reload. ' +
    'If this repeats, contact the relay operator.');
}

// Only the example knows about the relay. Each browser owns one short-lived
// session, independent of its tabs, website cookies and the server's sockets.
export class ProxyHTTPTransport {
  static async open(onError = console.error) {
    const response = await fetch('/proxy/session', {
      method: 'POST', mode: 'same-origin', redirect: 'error', signal: AbortSignal.timeout(10000),
    });
    const challenge = relayChallenge(response, 'session');
    if (challenge) throw challenge;
    if (!response.ok) throw new Error(`Could not open proxy session (HTTP ${response.status})`);
    return new ProxyHTTPTransport(await response.json(), onError);
  }

  constructor({ token, url, ttlMs, sockets }, onError) {
    this.url = url;
    this.token = token;
    if (sockets) this.webSocketTransport = new ProxyWebSocketTransport(this);
    this.onError = onError;
    this.interval = Math.floor(ttlMs / 3);
    this.timer = setInterval(() => this.heartbeat(), this.interval);
  }

  async heartbeat() {
    try {
      const response = await this.send('heartbeat', { signal: AbortSignal.timeout(this.interval) });
      if (!response.ok) throw new Error(`Heartbeat failed (HTTP ${response.status})`);
    } catch {
      // Retry transient failures at the next interval.
      // send() stops the timer on expiry or a relay challenge.
    }
  }

  async send(route, { headers, ...options }) {
    if (!this.token) throw new Error('Proxy session closed');
    const result = await fetch('/proxy/' + route, {
      ...options, method: 'POST', mode: 'same-origin', redirect: 'error',
      headers: { ...headers, 'X-Rechrom-Session': this.token },
    });
    const challenge = relayChallenge(result, route);
    if ((challenge || result.status === 410) && this.token) {
      this.stop();
      this.onError(challenge ?? new Error('Proxy session expired. Reload the example to reconnect.'));
    }
    if (challenge) throw challenge;
    return result;
  }

  async start({ method, url, headers, body, signal }) {
    // The outer HTTP status describes the relay. Encapsulate the inner
    // status and byte-string header pairs so Fetch cannot follow redirects,
    // combine Set-Cookie fields or install cookies in the host browser.
    const response = await this.send('exchange', {
      headers: { 'X-Rechrom-Exchange': btoa(JSON.stringify({ method, url, headers })) },
      signal, body,
    });
    if (response.status === 403 && response.headers.get('X-Rechrom-Error') === 'origin-denied') {
      throw new Error(`Proxy origin not allowed (HTTP 403): ${new URL(url).origin}. Check --allow-origin.`);
    }
    if (response.status === 502 && response.headers.get('X-Rechrom-Error') === 'proxy-tunnel') {
      throw new Error('Outbound proxy tunnel failed (HTTP 502). Check the relay network settings.');
    }
    if (!response.ok) throw new Error(`Proxy exchange failed (HTTP ${response.status})`);
    const head = JSON.parse(atob(response.headers.get('X-Rechrom-Exchange')));
    return { status: head.status, statusText: head.statusText, headers: head.headers, body: response.body };
  }

  stop() {
    clearInterval(this.timer);
    this.token = null;
  }

  close() {
    if (!this.token) return;
    const token = this.token;
    this.stop();
    fetch('/proxy/session', { method: 'DELETE', keepalive: true, mode: 'same-origin',
      redirect: 'error', headers: { 'X-Rechrom-Session': token } }).catch(() => {});
  }
}

// One same-origin loopback socket per guest connection. The admission
// message stays off the URL and the relay never receives browser cookies
// as guest headers. Only binary messages use the binary frame type.
class ProxyWebSocketTransport {
  constructor(owner) { this.owner = owner; }

  connect(request, events) {
    if (!this.owner.token) throw new Error('Proxy session closed');
    const endpoint = new URL('/proxy/socket', location.href);
    endpoint.protocol = endpoint.protocol === 'https:' ? 'wss:' : 'ws:';
    const socket = new WebSocket(endpoint);
    socket.binaryType = 'arraybuffer';
    let opened = false;
    socket.onopen = () => socket.send(JSON.stringify({ ...request, token: this.owner.token }));
    socket.onmessage = ({ data }) => {
      if (typeof data !== 'string') return events.message(new Uint8Array(data));
      const item = JSON.parse(data);
      if ('open' in item) {
        opened = true;
        events.open(item.open);
      } else if ('text' in item) events.message(item.text);
      else if ('consumed' in item) events.consumed(item.consumed);
      else if ('close' in item) events.close(item.close !== 1006, item.close, item.reason);
    };
    socket.onclose = event => {
      if (opened) events.close(event.wasClean, event.code, event.reason);
      else events.error();
    };
    return {
      send(data) {
        if (socket.bufferedAmount > 8 * 1024 * 1024) throw new Error('Socket queue full');
        socket.send(data);
      },
      close(code, reason) {
        if (code === 1005) socket.close();
        else socket.close(code, reason);
      },
      dispose() {
        socket.onopen = socket.onmessage = socket.onclose = null;
        socket.close();
      },
    };
  }
}
