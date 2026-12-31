// node tools/fetch_regression.mjs target/iteration/rechrom
// For a reference run pass a Chromium executable followed by --chromium.
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { once } from "node:events";
import { EdgeDriver, RechromDriver, sleep } from "./browser_drivers.mjs";

const [exe, mode] = process.argv.slice(2);
const Driver = mode === "--chromium" ? EdgeDriver : RechromDriver;
const browser = new Driver(exe, 800, 600, "target/fetch-test", "fetch");
const seen = [];
function serve(req, res) {
  req.resume();
  const { url, method, headers } = req;
  seen.push({ url, method, headers });
  res.setHeader("Cache-Control", "no-store");
  if (url === "/") {
    res.setHeader("Content-Type", "text/html");
    return res.end("<!doctype html><title>Fetch</title><body>Fetch test</body>");
  }
  if (url === "/csp") {
    res.setHeader("Content-Type", "text/html");
    res.setHeader("Content-Security-Policy", "connect-src 'none'; script-src-elem 'unsafe-inline'");
    return res.end("<!doctype html><title>Restricted</title>");
  }
  if (url === "/no-worker") {
    res.setHeader("Content-Type", "text/html");
    res.setHeader("Content-Security-Policy", "child-src 'none'; script-src 'self'");
    return res.end("<!doctype html><title>No worker</title>");
  }
  if (url.startsWith("/policy-")) {
    res.setHeader("Content-Type", "text/javascript");
    if (url === "/policy-module.js") {
      res.setHeader("Content-Security-Policy", "script-src 'none'");
      return res.end("import './static.js'; import('./forbidden-import.js').then(" +
        "() => postMessage('loaded'), () => postMessage('dynamic blocked'))");
    }
    if (url === "/policy-import.js") {
      res.setHeader("Content-Security-Policy", "script-src 'none'");
      return res.end("try { importScripts('/forbidden-import.js'); postMessage('loaded') } catch { postMessage('blocked') }");
    }
    const report = url === "/policy-report.js";
    res.setHeader("Content-Security-Policy" + (report ? "-Report-Only" : ""), "connect-src 'none'");
    return res.end("fetch('/from-" + (report ? "report" : "restricted") +
      "').then(() => postMessage('loaded'), () => postMessage('blocked'))");
  }
  if (url === "/static.js" || url === "/forbidden-import.js") {
    res.setHeader("Content-Type", "text/javascript");
    return res.end("void 0");
  }
  if (url === "/cache-worker.js") {
    res.setHeader("Content-Type", "text/javascript");
    return res.end(`fetch("${cross}/partition", {method:"PUT"}).then(r=>postMessage(r.status))`);
  }
  if (url === "/worker.js") {
    res.setHeader("Content-Type", "text/javascript");
    return res.end("fetch('/worker', {method:'POST'}).then(r=>r.text()).then(t=>postMessage(t))");
  }
  if (url === "/redirect") {
    res.writeHead(303, { Location: "/after" });
    return res.end();
  }
  if (url === "/no-content") {
    res.writeHead(204);
    return res.end();
  }
  if (url === "/bounce") {
    res.writeHead(307, { Location: origin + "/return", "Access-Control-Allow-Origin": origin });
    return res.end();
  }
  if (url === "/return") {
    res.setHeader("Access-Control-Allow-Origin", "null");
  } else if (url !== "/denied") {
    res.setHeader("Access-Control-Allow-Origin", url === "/wildcard" ? "*" : origin);
    res.setHeader("Access-Control-Expose-Headers", "X-Visible");
  }
  if (url === "/include") res.setHeader("Access-Control-Allow-Credentials", "true");
  if (url === "/events") {
    res.setHeader("Content-Type", "text/event-stream");
    return res.end("data: " + headers.origin + "\n\n");
  }
  if (url === "/partition") {
    res.setHeader("Access-Control-Max-Age", "600");
    res.setHeader("Access-Control-Allow-Origin", headers.origin === third ? third : origin);
  }
  if (url === "/cred") res.setHeader("Access-Control-Allow-Credentials", "true");
  if (method === "OPTIONS") {
    if (url === "/zero") res.setHeader("Access-Control-Max-Age", "0");
    if (url === "/expiry") res.setHeader("Access-Control-Max-Age", "1");
    res.setHeader("Access-Control-Allow-Headers", "X-Test, Content-Type");
    res.setHeader("Access-Control-Allow-Methods", "PUT");
    if (url === "/retry") {
      res.setHeader("Access-Control-Max-Age", "600");
      // Deny the first preflight, then permit the same header on retry.
      const probes = seen.filter(r => r.url === url && r.method === "OPTIONS");
      if (probes.length === 1) res.removeHeader("Access-Control-Allow-Headers");
    }
    return res.end();
  }
  if (url === "/revoked") res.removeHeader("Access-Control-Allow-Origin");
  res.setHeader("X-Visible", "yes");
  res.setHeader("X-Private", "hidden");
  if (url === "/same") res.setHeader("Set-Cookie", "sample=1; Path=/");
  res.end(headers.origin || "absent");
}

const servers = Array.from({ length: 3 }, () => createServer(serve));
const [origin, cross, third] = await Promise.all(servers.map(async server => {
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return "http://127.0.0.1:" + server.address().port;
}));

async function waitFor(expression) {
  for (let n = 0; n < 150; ++n) {
    const value = await browser.evaluate(expression);
    if (value) return value;
    await sleep(80);
  }
  throw Error("Timed out waiting for " + expression);
}

async function cacheChecks(other) {
  const send = (path, init) => fetch(other + path, { method: "PUT", ...init }).then(
    r => r.status, e => e.name);
  const statuses = [];
  for (const path of ["/reuse", "/zero", "/cred", "/revoked", "/permissions", "/bypass", "/expiry"]) {
    statuses.push(await send(path));
    const init = { "/reuse": { headers: { "X-Test": "value" } }, "/cred": { credentials: "include" },
      "/permissions": { headers: { "X-New": "value" } }, "/bypass": { cache: "no-store" } };
    statuses.push(await send(path, init[path]));
  }
  return statuses;
}

async function workerChecks(paths) {
  const results = [];
  for (const [source, type, blob] of paths) {
    const url = blob ? URL.createObjectURL(new Blob([source], { type: "text/javascript" })) : source;
    results.push(await new Promise(resolve => {
      const worker = new Worker(url, { type });
      worker.onmessage = e => { worker.terminate(); resolve(e.data); };
      worker.onerror = e => { e.preventDefault(); worker.terminate(); resolve("failed"); };
    }));
    if (blob) URL.revokeObjectURL(url);
  }
  return results;
}

async function inPage(fn, args) {
  await browser.run(`globalThis.outcome = null; (${fn})(${JSON.stringify(args)}).then(
    r => globalThis.outcome = r, e => globalThis.outcome = String(e))`);
  return waitFor("globalThis.outcome");
}

// Blink exposes a closed byte stream for an empty network response, but
// opaque responses and a Response constructed with null have no stream.
async function emptyBodies([base, other]) {
  const results = [];
  for (const response of [
    await fetch(other + "/head", { method: "HEAD" }),
    await fetch(base + "/no-content"),
    await fetch(other + "/hidden", { mode: "no-cors" }),
    new Response(null, { status: 204 }),
  ]) {
    const clone = response.clone();
    const done = clone.body === null ? null : (await clone.body.getReader().read()).done;
    if (done !== null) {
      const byob = response.clone().body.getReader({ mode: "byob" });
      const result = await byob.read(new Uint8Array(2));
      if (!result.done || result.value.byteLength) throw Error("Expected an empty byte stream");
    }
    const text = await response.text();
    results.push([response.status, done, clone.bodyUsed, text, response.bodyUsed, response.body?.locked ?? null]);
  }
  // Split one buffered body across two views and observe the closed stream.
  const reader = new Response("abc").body.getReader({ mode: "byob" });
  const pieces = [];
  for (;;) {
    const { done, value } = await reader.read(new Uint8Array(2));
    if (done) break;
    pieces.push([...value]);
  }
  results.push(pieces);
  return results;
}

async function exercise(other) {
  const results = {};
  const post = { method: "POST", body: "test" };
  const text = async (url, init) => (await fetch(url, init)).text();
  const rejected = (url, init) => fetch(url, init).then(() => false, e => e instanceof TypeError);
  results.same = await text("/same", { ...post, referrerPolicy: "no-referrer",
    headers: { Origin: "https://invalid.example", Cookie: "bad=1", Host: "invalid.example" } });
  results.get = await text("/get");
  results.omit = await text("/omit", { ...post, credentials: "omit", referrer: "" });
  results.include = await text(other + "/include", { credentials: "include" });
  results.bounce = await text(other + "/bounce", post);
  const guarded = new Request("/same", { headers: { Origin: "invalid" } }).clone();
  guarded.headers.set("Host", "invalid");
  guarded.headers.append("Sec-Fetch-Mode", "invalid");
  results.guarded = ["origin", "host", "sec-fetch-mode"].every(k => !guarded.headers.has(k));
  results.trace = await rejected("/trace", { method: "TRACE" });
  results.cross = await text(other + "/cross", post);
  results.crossGet = await text(other + "/get");
  results.after = await text("/redirect", post);
  results.manual = (await fetch("/redirect", { redirect: "manual" })).type;
  results.error = await rejected("/redirect", { redirect: "error" });
  results.blocked = await rejected(other + "/blocked", { mode: "same-origin" });
  results.denied = await rejected(other + "/denied");
  results.credentials = await rejected(other + "/wildcard", { credentials: "include" });
  const opaque = await fetch(other + "/opaque", { ...post, mode: "no-cors", headers: { "X-Test": "bad" } });
  results.opaque = [opaque.type, opaque.status, opaque.url, await opaque.text()];
  const put = { method: "PUT", headers: { "X-Test": "ok", "Content-Type": "application/json" } };
  results.preflightDenied = await rejected(other + "/denied", put);
  const r = await fetch(other + "/put", put);
  results.cors = [r.type, r.headers.get("x-visible"), r.headers.get("x-private"), r.headers.get("set-cookie")];
  try { r.headers.set("x-test", "fake"); } catch (e) { results.immutable = e instanceof TypeError; }
  results.events = await new Promise(resolve => {
    const events = new EventSource(other + "/events");
    events.onmessage = e => { events.close(); resolve(e.data); };
    events.onerror = () => { events.close(); resolve("error"); };
  });
  const send = (url, credentials = false) => new Promise(resolve => {
    const xhr = new XMLHttpRequest();
    const events = [];
    xhr.open("POST", url);
    xhr.withCredentials = credentials;
    xhr.setRequestHeader("Origin", "https://invalid.example");
    xhr.onload = () => events.push("load");
    xhr.onerror = () => events.push("error");
    xhr.onloadend = () => resolve([xhr.status, xhr.responseText, ...events]);
    xhr.send("test");
  });
  results.xhr = await send("/xhr");
  results.xhrInclude = await send(other + "/include", true);
  results.xhrDeny = await send(other + "/denied");
  const sync = new XMLHttpRequest();
  sync.open("POST", "/sync", false);
  sync.send("test");
  results.sync = sync.responseText;
  const large = "a".repeat(65537);
  results.quota = await rejected("/oversize", { method: "POST", body: large, keepalive: true })
    && !navigator.sendBeacon("/oversize", large);
  results.beacon = navigator.sendBeacon("/beacon", "test");
  results.worker = await new Promise(resolve => {
    const worker = new Worker("/worker.js");
    worker.onmessage = e => { worker.terminate(); resolve(e.data); };
    worker.onerror = () => resolve("failed");
  });
  return results;
}

try {
  await browser.launch();
  await browser.navigate(origin + "/");
  await waitFor("document.title === 'Fetch'");
  const empty = [[200, true, true, "", true, true], [204, true, true, "", true, true],
    [0, null, false, "", false, null], [204, null, false, "", false, null], [[97, 98], [99]]];
  const sources = [origin, cross];
  assert.deepEqual(await inPage(emptyBodies, sources), empty);
  const bodyWorker = `(${emptyBodies})(${JSON.stringify(sources)}).then(r => postMessage(r))`;
  assert.deepEqual(await inPage(workerChecks, [[bodyWorker, "classic", true]]), [empty]);
  const result = await inPage(exercise, cross);
  assert.deepEqual(result, {
    same: origin, get: "absent", cross: origin, crossGet: origin, after: "absent",
    omit: origin, include: origin, bounce: "null", guarded: true, trace: true, immutable: true,
    events: origin, manual: "opaqueredirect", error: true, blocked: true, denied: true, credentials: true,
    opaque: ["opaque", 0, "", ""], preflightDenied: true, cors: ["cors", "yes", null, null],
    xhrInclude: [200, origin, "load"], xhrDeny: [0, "", "error"],
    quota: true, xhr: [200, origin, "load"], sync: origin, beacon: true, worker: origin,
  });
  const headersFor = url => seen.find(r => r.url === url).headers;
  assert.equal(headersFor("/same").referer, undefined);
  assert.equal(headersFor("/same").cookie, undefined);
  assert.equal(headersFor("/cross").cookie, undefined);
  assert.equal(headersFor("/cross").referer, origin + "/");
  assert.equal(headersFor("/same")["sec-fetch-mode"], "cors");
  assert.equal(headersFor("/cross")["sec-fetch-site"], "same-site");
  assert.equal(headersFor("/omit").cookie, undefined);
  assert.equal(headersFor("/omit").referer, undefined);
  assert.deepEqual(seen.filter(r => r.url === "/include").map(r => r.headers.cookie), ["sample=1", "sample=1"]);
  assert.equal(headersFor("/put").cookie, undefined);
  assert.equal(seen.some(r => r.url === "/trace"), false);
  assert.equal(headersFor("/opaque")["x-test"], undefined);
  assert.equal(headersFor("/beacon").origin, origin);
  assert.equal(seen.some(r => ["/blocked", "/oversize"].includes(r.url)), false);
  assert.equal(seen.some(r => r.url === "/denied" && r.method === "PUT"), false);
  assert.deepEqual(seen.filter(r => r.url === "/put").map(r => r.method), ["OPTIONS", "PUT"]);
  assert.equal(headersFor("/put")["access-control-request-headers"], "content-type,x-test");
  const methods = path => seen.filter(r => r.url === path).map(r => r.method);
  const cached = ["OPTIONS", "PUT", "PUT"];
  const repeated = ["OPTIONS", "PUT", "OPTIONS", "PUT"];
  assert.deepEqual(await inPage(cacheChecks, cross),
    [200, 200, 200, 200, 200, 200, "TypeError", "TypeError", 200, "TypeError", 200, 200, 200, 200]);
  for (const path of ["/reuse", "/revoked", "/expiry"]) assert.deepEqual(methods(path), cached, path);
  for (const path of ["/zero", "/cred", "/bypass"]) assert.deepEqual(methods(path), repeated, path);
  assert.deepEqual(methods("/permissions"), ["OPTIONS", "PUT", "OPTIONS"]);
  // A refused preflight must leave no cached grant. The next successful
  // reply covers the third request, including its X-Test header.
  assert.deepEqual(await inPage(async other => {
    const statuses = [];
    for (let n = 0; n < 3; ++n) {
      const init = { method: "PUT", headers: { "X-Test": "retry" } };
      statuses.push(await fetch(other + "/retry", init).then(r => r.status, e => e.name));
    }
    return statuses;
  }, cross), ["TypeError", 200, 200]);
  assert.deepEqual(methods("/retry"), ["OPTIONS", "OPTIONS", "PUT", "PUT"]);
  await sleep(1100);
  assert.deepEqual(await inPage(async other => [(await fetch(other + "/expiry", { method: "PUT" })).status], cross), [200]);
  assert.deepEqual(methods("/expiry"), [...cached, "OPTIONS", "PUT"]);

  assert.deepEqual(await inPage(workerChecks, [
    ["/policy-fetch.js", "classic"], ["/policy-fetch.js", "module"],
    ["/policy-import.js", "classic"], ["/policy-module.js", "module"],
    ["/policy-report.js", "classic"],
  ]), ["blocked", "blocked", "blocked", "dynamic blocked", "loaded"]);
  assert.deepEqual(methods("/static.js"), ["GET"]);
  assert.equal(headersFor("/static.js")["sec-fetch-dest"], "worker");
  assert.deepEqual(methods("/forbidden-import.js"), []);
  assert.deepEqual(methods("/from-restricted"), []);
  assert.deepEqual(methods("/from-report"), ["GET"]);
  assert.equal(headersFor("/worker.js")["sec-fetch-dest"], "worker");

  // A Window and its Worker share permissions. An unrelated initiator
  // must preflight the same URL again, even when the target accepts both.
  const put = async url => (await fetch(url, { method: "PUT" })).status;
  assert.equal(await inPage(put, cross + "/partition"), 200);
  assert.deepEqual(await inPage(workerChecks, [["/cache-worker.js", "classic"]]), [200]);
  assert.deepEqual(methods("/partition"), cached);
  await browser.navigate(third + "/");
  await waitFor(`location.origin === "${third}" && document.title === 'Fetch'`);
  assert.equal(await inPage(put, cross + "/partition"), 200);
  assert.deepEqual(methods("/partition"), [...cached, "OPTIONS", "PUT"]);

  await browser.navigate(origin + "/csp");
  await waitFor("document.title === 'Restricted'");
  await browser.run(`fetch("/csp-blocked").then(
    () => globalThis.csp = "loaded", e => globalThis.csp = e.name)`);
  assert.equal(await waitFor("globalThis.csp"), "TypeError");
  assert.equal(seen.some(r => r.url === "/csp-blocked"), false);
  const source = `fetch("${origin}/local").then(() => postMessage("loaded"), () => postMessage("blocked"))`;
  const local = "data:text/javascript," + encodeURIComponent(source);
  assert.deepEqual(await inPage(workerChecks, [
    ["/worker.js", "classic"], [local, "classic"], [source, "classic", true],
  ]), [origin, "blocked", "blocked"]);
  assert.deepEqual(methods("/local"), []);
  // A javascript: replacement inherits the response policy but installs
  // a new Document. The old root must leave the inspector's node table.
  await browser.send("DOM.enable");
  const oldRoot = (await browser.send("DOM.getDocument", { depth: 0 })).root;
  const markup = '<title>Replaced</title><script src="/blocked-parser.js"></script>';
  await browser.run(`location.href = "javascript:'${encodeURIComponent(markup)}'"`);
  await waitFor("document.title === 'Replaced' && document.readyState === 'complete'");
  assert.deepEqual(methods("/blocked-parser.js"), []);
  await browser.run(`{
    const script = document.createElement("script");
    script.src = "/blocked-dynamic.js";
    script.onerror = () => globalThis.scriptResult = "error";
    script.onload = () => globalThis.scriptResult = "loaded";
    document.head.appendChild(script);
  }`);
  assert.equal(await waitFor("globalThis.scriptResult"), "error");
  assert.deepEqual(methods("/blocked-dynamic.js"), []);
  await assert.rejects(
    browser.send("DOM.describeNode", { nodeId: oldRoot.nodeId, depth: 0 }),
    /Unknown nodeId|Could not find node with given id/i);
  await browser.run(`fetch("/replacement-blocked").then(
    () => globalThis.after = "loaded", e => globalThis.after = e.name)`);
  assert.equal(await waitFor("globalThis.after"), "TypeError");
  assert.deepEqual(methods("/replacement-blocked"), []);
  await browser.navigate(origin + "/no-worker");
  await waitFor("document.title === 'No worker'");
  assert.deepEqual(await inPage(workerChecks, [["/excluded.js", "classic"]]), ["failed"]);
  assert.deepEqual(methods("/excluded.js"), []);
  console.log("Fetch, preflight cache, XHR, EventSource, beacon, worker and CSP checks passed");
} catch (error) {
  console.error("Requests received", seen.map(r => r.method + " " + r.url));
  throw error;
} finally {
  await browser.close();
  for (const server of servers) server.close();
}
