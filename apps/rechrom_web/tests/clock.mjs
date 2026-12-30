import assert from 'node:assert/strict';
import test from 'node:test';

test('worker clocks keep the same time origin for reads and absolute waits', async t => {
  // WebKit can report a different timeOrigin on a subsequent read.
  let origin = 1_800_000_000_000;
  let elapsed = 12.25;
  t.mock.getter(globalThis, 'performance', () => ({ timeOrigin: origin, now: () => elapsed }));
  const { nowMs, wasiImports } = await import('../../../crates/platform/platform_web/wasi.js');
  const memory = new WebAssembly.Memory({ initial: 1, maximum: 2, shared: true });
  const { wasi_snapshot_preview1: wasi } = wasiImports(memory);
  const start = nowMs();
  assert.equal(start, origin + elapsed);
  origin -= 1;
  elapsed += 0.25;
  assert.equal(nowMs(), start + 0.25);

  // The independent inspector uses the JS clock. Give poll_oneoff an
  // absolute deadline from the browser's scalar clock after memory growth.
  memory.grow(1);
  const ptr = 65536;
  const view = new DataView(memory.buffer);
  const ns = BigInt(Math.floor(nowMs() * 1e6));
  assert.equal(wasi.clock_time_get(1, 1n, ptr), 0);
  assert.equal(view.getBigUint64(ptr, true), ns);
  view.setUint32(16, 1, true); // CLOCK_MONOTONIC
  view.setBigUint64(24, ns, true);
  view.setUint16(40, 1, true); // SUBSCRIPTION_CLOCK_ABSTIME
  t.mock.method(Atomics, 'wait', () => assert.fail('deadline is already due'));
  assert.equal(wasi.poll_oneoff(0, 64, 1, 96), 0);
  assert.equal(view.getUint32(96, true), 1);
});
