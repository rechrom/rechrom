// One browser session owns a lease and its outstanding requests. Only the
// connection pools are shared. No cookie jar, redirect handling or body cache.
import http from 'node:http';
import https from 'node:https';
import { randomBytes } from 'node:crypto';
import { channel } from 'node:diagnostics_channel';
import { pipeline } from 'node:stream';

const methods = new Set(['GET', 'HEAD', 'POST', 'PUT', 'PATCH', 'DELETE', 'OPTIONS']);
const hop = new Set(['connection', 'keep-alive', 'proxy-authenticate', 'proxy-authorization',
  'proxy-connection', 'te', 'trailer', 'transfer-encoding', 'upgrade']);
const maxUpload = 8 * 1024 * 1024;
const maxHead = 32 * 1024;
const exchanges = channel('rechrom.relay.exchange');
const rejections = channel('rechrom.relay.rejection');

// Compare only the current exchange. Keep neither a history of destinations
// nor the referrer itself. Missing metadata cannot identify a navigation.
function requestSummary(target, fields) {
  const modes = fields['sec-fetch-mode'];
  const mode = modes?.length === 1 ? modes[0] : undefined;
  const navigation = mode === 'navigate' ? true
    : ['cors', 'no-cors', 'same-origin'].includes(mode) ? false : null;
  const refs = fields.referer;
  if (!navigation || refs?.length !== 1) return { navigation };
  const ref = URL.parse(refs[0]);
  if (!ref || !['http:', 'https:'].includes(ref.protocol)) return { navigation };
  const samePath = ref.origin === target.origin && ref.pathname === target.pathname;
  const referrerMatch = !samePath ? 'different'
    : ref.search === target.search ? 'same-path-and-query' : 'same-path';
  return { navigation, referrerMatch };
}

// Snapshot at header arrival while the TLS socket still belongs to the request.
// No URL paths, header values, socket objects or error messages go to subscribers.
function responseSummary(upstream) {
  const fields = upstream.headers;
  const delta = Math.round((Date.now() - Date.parse(fields.date)) / 1000);
  const age = Number(fields.age);
  return {
    status: upstream.statusCode, tlsVerified: upstream.socket?.authorized === true,
    dateDeltaSeconds: Number.isFinite(delta) ? delta : null,
    cacheAgeSeconds: Number.isSafeInteger(age) && age >= 0 ? age : null,
    noStore: /(?:^|,)\s*no-store\s*(?:,|$)/i.test(fields['cache-control'] || ''),
    contentEncodingPresent: fields['content-encoding'] !== undefined,
    cfRayPresent: Boolean(fields['cf-ray']),
    upstreamTimingPresent: fields['x-envoy-upstream-service-time'] !== undefined,
    challengePage: fields['cf-mitigated'] === 'challenge',
  };
}

function end(res, code) {
  if (res.headersSent) return res.destroy();
  res.writeHead(code, { 'Cache-Control': 'no-store' }).end();
}

// Admission failures have no upstream response. Never log a rejected
// destination, raw route, method, request metadata or session identifier.
function reject(res, relayStatus, reason) {
  if (rejections.hasSubscribers) {
    rejections.publish({ outcome: 'rejected', relayStatus, reason });
  }
  return end(res, relayStatus);
}

function prepare(req, origins) {
  const encoded = req.headers['x-rechrom-exchange'];
  if (!encoded || encoded.length > maxHead) throw new Error('Invalid exchange header');
  const { method, url, headers } = JSON.parse(Buffer.from(encoded, 'base64').toString('latin1'));
  const target = new URL(url);
  if (!['http:', 'https:'].includes(target.protocol) || target.username || target.password)
    return { error: 403 };
  if (!origins.has(target.origin)) return { error: 403, reason: 'origin-denied' };
  if (!methods.has(method)) return { error: 405, reason: 'method-denied' };
  // Rebuild framing and destination from the validated URL and actual upload.
  // Nothing from the outer HTTP request (including its cookies) is forwarded.
  const size = Number(req.headers['content-length']);
  if (!Number.isSafeInteger(size) || size < 0 || req.headers['transfer-encoding'])
    return { error: 411, reason: 'length-required' };
  if (size > maxUpload) return { error: 413, reason: 'upload-too-large' };
  const fields = Object.create(null);
  for (const [name, value] of headers) {
    http.validateHeaderName(name);
    if (typeof value !== 'string') throw new Error('Invalid field');
    http.validateHeaderValue(name, value);
    const key = name.toLowerCase();
    if (hop.has(key) || ['host', 'content-length', 'expect', 'forwarded'].includes(key)
        || key.startsWith('x-forwarded-') || key.startsWith('x-rechrom-')) continue;
    (fields[key] ??= []).push(value);
  }
  if (size || ['POST', 'PUT', 'PATCH'].includes(method)) fields['content-length'] = size;
  return { target, method, fields };
}

function forwardHead(upstream, res, method) {
  const { statusCode: status, statusMessage: statusText, rawHeaders } = upstream;
  const headers = [];
  for (let i = 0; i < rawHeaders.length; i += 2) {
    const key = rawHeaders[i].toLowerCase();
    if (!hop.has(key)) headers.push([key, rawHeaders[i + 1]]);
  }
  const meta = Buffer.from(JSON.stringify({ status, statusText, headers }), 'latin1').toString('base64');
  if (meta.length > maxHead) return false;
  // The Web transport consumes decoded bytes. Let the outer Fetch perform
  // content decoding while retaining the original fields in the envelope.
  const encoding = upstream.headers['content-encoding'];
  if (encoding && method !== 'HEAD' && ![204, 205, 304].includes(status)) {
    res.setHeader('Content-Encoding', encoding);
  }
  res.writeHead(200, { 'Content-Type': 'application/octet-stream', 'Cache-Control': 'no-store',
    'X-Rechrom-Exchange': meta });
  res.flushHeaders();
  return true;
}

export function createRelay({ url, origins, ttlMs = 90_000, requestMs = 45_000,
  sockets = false, maxSessions = 512, maxInFlight = 192, perSession = 32, now = () => performance.now() }) {
  const pool = { keepAlive: true, maxSockets: 64, maxTotalSockets: 128,
    maxFreeSockets: 8, scheduling: 'lifo', timeout: 15_000 };
  // Custom pools otherwise ignore Node's opt-in --use-env-proxy setting.
  const agents = {
    'http:': new http.Agent({ ...pool, proxyEnv: http.globalAgent.options.proxyEnv }),
    'https:': new https.Agent({ ...pool, proxyEnv: https.globalAgent.options.proxyEnv }),
  };
  const sessions = new Map();
  let active = 0;

  function close(token) {
    const session = sessions.get(token);
    if (!session) return;
    sessions.delete(token);
    for (const cancel of session.pending) cancel(410, 'session-closed');
  }
  function sweep() {
    const time = now();
    for (const [token, session] of sessions) if (session.until <= time) close(token);
  }
  const reap = setInterval(sweep, Math.min(5000, ttlMs)).unref();

  function exchange(session, req, res) {
    if (session.pending.size >= perSession) return reject(res, 429, 'per-session-limit');
    if (active >= maxInFlight) return reject(res, 503, 'global-limit');
    let plan;
    try { plan = prepare(req, origins); } catch { return reject(res, 400, 'invalid-request'); }
    if (plan.error) {
      if (plan.reason === 'origin-denied') res.setHeader('X-Rechrom-Error', plan.reason);
      return reject(res, plan.error, plan.reason ?? 'invalid-target');
    }

    const { target, method, fields } = plan;
    const client = target.protocol === 'https:' ? https : http;
    let outgoing;
    try {
      outgoing = client.request(target, { method, headers: fields,
        agent: agents[target.protocol], maxHeaderSize: maxHead });
    } catch { return reject(res, 400, 'invalid-request'); }

    // Count queued and active requests together. The absolute deadline
    // includes time awaiting a pooled socket. A heartbeat cannot extend it.
    active++;
    session.pending.add(cancel);
    const started = exchanges.hasSubscribers ? performance.now() : undefined;
    const requestInfo = started === undefined ? undefined : requestSummary(target, fields);
    let summary;
    const deadline = setTimeout(cancel, requestMs, 504, 'timeout');
    // Record the first terminal event only. Destroying a pending request
    // on timeout or cancellation can itself emit ECONNRESET afterwards.
    function finish(outcome = 'forwarded', error) {
      if (!session.pending.delete(cancel)) return false;
      clearTimeout(deadline);
      active--;
      if (started !== undefined) {
        const entry = { host: target.hostname, method, ...requestInfo, ...summary, outcome,
          durationMs: Math.round(performance.now() - started) };
        if (typeof error?.code === 'string' && /^E[A-Z0-9_]{1,48}$/.test(error.code))
          entry.error = error.code;
        if (outcome === 'proxy-tunnel' && Number.isInteger(error.statusCode) &&
            error.statusCode >= 100 && error.statusCode <= 599)
          entry.proxyStatus = error.statusCode;
        exchanges.publish(entry);
      }
      return true;
    }
    function cancel(code, outcome, error) {
      if (!finish(outcome, error)) return;
      req.unpipe(outgoing);
      outgoing.destroy();
      if (!res.destroyed) {
        if (!res.headersSent) res.setHeader('X-Rechrom-Error', outcome);
        end(res, code);
      }
    }
    res.once('finish', () => finish());
    res.once('close', () => cancel(502, 'client-closed'));
    outgoing.on('error', error => {
      cancel(502, error.code === 'ERR_PROXY_TUNNEL' ? 'proxy-tunnel' : 'upstream-error', error);
    });
    outgoing.once('response', upstream => {
      if (!session.pending.has(cancel)) return upstream.destroy();
      if (started !== undefined) summary = responseSummary(upstream);
      if (!forwardHead(upstream, res, method)) {
        upstream.destroy();
        return cancel(502, 'response-headers-too-large');
      }
      // Before pipeline tears down the downstream socket, remember which
      // side closed first. Headers alone do not prove the body arrived.
      upstream.once('aborted', () => cancel(502, 'upstream-incomplete'));
      pipeline(upstream, res, error => error ? cancel(502, 'stream-error', error) : finish());
    });
    req.pipe(outgoing);
  }

  function handle(req, res) {
    if (req.method === 'POST' && req.url === '/proxy/session') {
      if (sessions.size >= maxSessions) return reject(res, 503, 'session-capacity');
      const token = randomBytes(32).toString('base64url');
      sessions.set(token, { until: now() + ttlMs, pending: new Set() });
      res.writeHead(201, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
      return res.end(JSON.stringify({ url, token, ttlMs, ...(sockets && { sockets: true }) }));
    }
    const token = req.headers['x-rechrom-session'];
    const session = sessions.get(token);
    if (!session || session.until <= now()) {
      close(token);
      return reject(res, 410, 'session-unavailable');
    }
    if (req.method === 'DELETE' && req.url === '/proxy/session') {
      close(token);
      return end(res, 204);
    }
    if (req.method === 'POST' && req.url === '/proxy/heartbeat') {
      session.until = now() + ttlMs;
      return end(res, 204);
    }
    if (req.method === 'POST' && req.url === '/proxy/exchange') return exchange(session, req, res);
    reject(res, 404, 'unknown-route');
  }

  // Socket leases count against the same limits and expire with the page.
  function admitSocket(token, cancel, secure) {
    const session = sessions.get(token);
    if (!sockets || !session || session.until <= now() ||
        session.pending.size >= perSession || active >= maxInFlight) return;
    session.pending.add(cancel);
    active++;
    return { agent: agents[secure ? 'https:' : 'http:'], release() {
      if (session.pending.delete(cancel)) active--;
    } };
  }

  return { handle, admitSocket, destroy() {
    clearInterval(reap);
    for (const token of sessions.keys()) close(token);
    for (const agent of Object.values(agents)) agent.destroy();
  } };
}
