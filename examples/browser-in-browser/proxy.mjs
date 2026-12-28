// Only the example knows about the relay. Each browser owns one short-lived
// session, independent of its tabs, website cookies and the server's sockets.
export class ProxyHTTPTransport {
  static async open(onError = console.error) {
    const response = await fetch('/proxy/session', {
      method: 'POST', mode: 'same-origin', redirect: 'error', signal: AbortSignal.timeout(10000),
    });
    if (!response.ok) throw new Error(`Could not open proxy session (HTTP ${response.status})`);
    return new ProxyHTTPTransport(await response.json(), onError);
  }

  constructor({ token, url, ttlMs }, onError) {
    this.url = url;
    this.token = token;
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
      // A definitive 410 is reported by send() and never creates a new session.
    }
  }

  async send(route, { headers, ...options }) {
    if (!this.token) throw new Error('Proxy session closed');
    const result = await fetch('/proxy/' + route, {
      ...options, method: 'POST', mode: 'same-origin', redirect: 'error',
      headers: { ...headers, 'X-Rechrom-Session': this.token },
    });
    if (result.status === 410 && this.token) {
      this.stop();
      this.onError(new Error('Proxy session expired. Reload the example to reconnect.'));
    }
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
    if (!response.ok) throw new Error(`Proxy exchange failed (HTTP ${response.status})`);
    const head = JSON.parse(atob(response.headers.get('X-Rechrom-Exchange')));
    return { status: head.status, headers: head.headers, body: response.body };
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
