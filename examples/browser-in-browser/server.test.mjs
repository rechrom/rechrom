import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, mkdir, rename, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

test('the local server revalidates WASM and notices a same-size replacement', async t => {
  const target = await mkdtemp(join(tmpdir(), 'rechrom-static-'));
  t.after(() => rm(target, { recursive: true, force: true }));
  const root = join(target, 'examples/browser-in-browser');
  const wasm = join(root, 'rechrom/rechrom.wasm');
  await mkdir(join(root, 'rechrom'), { recursive: true });
  await writeFile(join(root, 'index.html'), '<canvas></canvas>');
  await writeFile(wasm, 'build-1');

  const script = fileURLToPath(new URL('server.mjs', import.meta.url));
  const child = spawn(process.execPath, [script, '--port', '0'], {
    env: { ...process.env, CARGO_TARGET_DIR: target },
    stdio: ['ignore', 'pipe', 'inherit'],
  });
  const exit = once(child, 'exit');
  t.after(async () => { child.kill(); await exit; });
  const lines = createInterface({ input: child.stdout });
  const { value } = await lines[Symbol.asyncIterator]().next();
  const url = new URL('/rechrom/rechrom.wasm', value.match(/http:\/\/\S+/)[0]);
  const first = await fetch(url);
  assert.equal(first.status, 200);
  assert.equal(first.headers.get('content-type'), 'application/wasm');
  assert.equal(first.headers.get('content-length'), '7');
  assert.equal(await first.text(), 'build-1');
  const tag = first.headers.get('etag');
  assert.ok(tag);
  const headers = { 'If-None-Match': '"other", ' + tag };
  const cached = await fetch(url, { headers });
  assert.equal(cached.status, 304);
  assert.equal(cached.headers.get('etag'), tag);
  assert.equal(await cached.text(), '');
  assert.equal((await fetch(url, { method: 'HEAD', headers })).status, 304);

  await writeFile(wasm + '.new', 'build-2');
  await rename(wasm + '.new', wasm);
  const updated = await fetch(url, { headers });
  assert.equal(updated.status, 200);
  assert.notEqual(updated.headers.get('etag'), tag);
  assert.equal(await updated.text(), 'build-2');
});
