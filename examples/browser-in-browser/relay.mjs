// One browser session owns a lease and its outstanding requests. Only the
// connection pools are shared. No cookie jar, redirect handling or body cache.
import http from 'node:http';
import https from 'node:https';
import { randomBytes } from 'node:crypto';
import { pipeline } from 'node:stream';

const methods = new Set(['GET', 'HEAD', 'POST', 'PUT', 'PATCH', 'DELETE', 'OPTIONS']);
const hop = new Set(['connection', 'keep-alive', 'proxy-authenticate', 'proxy-authorization',
  'proxy-connection', 'te', 'trailer', 'transfer-encoding', 'upgrade']);
const maxUpload = 8 * 1024 * 1024;
const maxHead = 32 * 1024;

function end(res, code) {
  if (res.headersSent) return res.destroy();
  res.writeHead(code, { 'Cache-Control': 'no-store' }).end();
}

function prepare(req, origins) {
  const encoded = req.headers['x-rechrom-exchange'];
  if (!encoded || encoded.length > maxHead) throw new Error('Invalid exchange header');
  const { method, url, headers } = JSON.parse(Buffer.from(encoded, 'base64').toString('latin1'));
  const target = new URL(url);
  if (!['http:', 'https:'].includes(target.protocol) || target.username || target.password ||
      !origins.has(target.origin)) return { error: 403 };
  if (!methods.has(method)) return { error: 405 };
  // Rebuild framing and destination from the validated URL and actual upload.
  // Nothing from the outer HTTP request (including its cookies) is forwarded.
  const size = Number(req.headers['content-length']);
  if (!Number.isSafeInteger(size) || size < 0 || req.headers['transfer-encoding']) return { error: 411 };
  if (size > maxUpload) return { error: 413 };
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
  const { statusCode: status, rawHeaders } = upstream;
  const headers = [];
  for (let i = 0; i < rawHeaders.length; i += 2) {
    const key = rawHeaders[i].toLowerCase();
    if (!hop.has(key)) headers.push([key, rawHeaders[i + 1]]);
  }
  const meta = Buffer.from(JSON.stringify({ status, headers }), 'latin1').toString('base64');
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
  maxSessions = 512, maxInFlight = 192, perSession = 32, now = () => performance.now() }) {
  const pool = { keepAlive: true, maxSockets: 64, maxTotalSockets: 128,
    maxFreeSockets: 8, scheduling: 'lifo', timeout: 15_000 };
  const agents = { 'http:': new http.Agent(pool), 'https:': new https.Agent(pool) };
  const sessions = new Map();
  let active = 0;

  function close(token) {
    const session = sessions.get(token);
    if (!session) return;
    sessions.delete(token);
    for (const cancel of session.pending) cancel(410);
  }
  function sweep() {
    const time = now();
    for (const [token, session] of sessions) if (session.until <= time) close(token);
  }
  const reap = setInterval(sweep, Math.min(5000, ttlMs)).unref();

  function exchange(session, req, res) {
    if (session.pending.size >= perSession) return end(res, 429);
    if (active >= maxInFlight) return end(res, 503);
    let plan;
    try { plan = prepare(req, origins); } catch { return end(res, 400); }
    if (plan.error) return end(res, plan.error);

    const { target, method, fields } = plan;
    const client = target.protocol === 'https:' ? https : http;
    let outgoing;
    try {
      outgoing = client.request(target, { method, headers: fields,
        agent: agents[target.protocol], maxHeaderSize: maxHead });
    } catch { return end(res, 400); }

    // Count queued and active requests together. The absolute deadline
    // includes time awaiting a pooled socket. A heartbeat cannot extend it.
    active++;
    session.pending.add(cancel);
    const deadline = setTimeout(cancel, requestMs, 504);
    function finish() {
      if (!session.pending.delete(cancel)) return false;
      clearTimeout(deadline);
      active--;
      return true;
    }
    function cancel(code) {
      if (!finish()) return;
      req.unpipe(outgoing);
      outgoing.destroy();
      if (!res.destroyed) end(res, code);
    }
    res.once('finish', finish);
    res.once('close', () => cancel(502));
    outgoing.on('error', () => cancel(502));
    outgoing.once('response', upstream => {
      if (!session.pending.has(cancel) || !forwardHead(upstream, res, method)) {
        upstream.destroy();
        return cancel(502);
      }
      pipeline(upstream, res, error => error ? cancel(502) : finish());
    });
    req.pipe(outgoing);
  }

  function handle(req, res) {
    if (req.method === 'POST' && req.url === '/proxy/session') {
      if (sessions.size >= maxSessions) return end(res, 503);
      const token = randomBytes(32).toString('base64url');
      sessions.set(token, { until: now() + ttlMs, pending: new Set() });
      res.writeHead(201, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
      return res.end(JSON.stringify({ url, token, ttlMs }));
    }
    const token = req.headers['x-rechrom-session'];
    const session = sessions.get(token);
    if (!session || session.until <= now()) {
      close(token);
      return end(res, 410);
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
    end(res, 404);
  }

  return { handle, destroy() {
    clearInterval(reap);
    for (const token of sessions.keys()) close(token);
    for (const agent of Object.values(agents)) agent.destroy();
  } };
}
