import assert from 'node:assert/strict';
import test from 'node:test';
import { fontImports } from '../../../crates/platform/platform_web/fonts.js';

test('one host query supplies line height and fractional CSS metrics per cached font', t => {
  const context = {
    getImageData: () => ({ data: new Uint8ClampedArray(4) }),
    measureText: () => ({
      fontBoundingBoxAscent: 14, fontBoundingBoxDescent: 3,
      actualBoundingBoxAscent: 11, width: 8,
    }),
  };
  const saved = globalThis.OffscreenCanvas;
  globalThis.OffscreenCanvas = class { getContext() { return context; } };
  t.after(() => {
    if (saved === undefined) delete globalThis.OffscreenCanvas;
    else globalThis.OffscreenCanvas = saved;
  });
  const memory = new WebAssembly.Memory({ initial: 1, maximum: 1, shared: true });
  let queries = 0;
  const api = fontImports(memory, true, ({ type, result }) => {
    assert.equal(type, 'fontLineHeight');
    queries++;
    new Float32Array(result.buffer, 4, 2).set([8.453125, 11.0078125]);
    Atomics.store(result, 0, 18);
  });
  for (const family of ['Helvetica, sans-serif', '"' + 'missing'.repeat(90) + '", Helvetica, sans-serif']) {
    const bytes = new TextEncoder().encode(family);
    new Uint8Array(memory.buffer).set(bytes);
    for (let i = 0; i < 2; i++) {
      const leading = api.measure(0, bytes.length, 0, 0, 16, 400, 0, 0, 1024);
      assert.equal(leading, 1);
      assert.deepEqual([...new Float32Array(memory.buffer, 1024, 5)], [14, 3, 8.453125, 11.0078125, 8]);
    }
  }
  assert.equal(queries, 3); // The long font name is still measured, never cached.
  const fallback = fontImports(memory, true);
  assert.equal(fallback.measure(0, 5, 0, 0, 16, 400, 0, 0, 1024), 0);
  assert.deepEqual([...new Float32Array(memory.buffer, 1024, 5)], [14, 3, 11, 11, 8]);
});

test('only glyphs in this shape slice contribute to the used font height', t => {
  const context = {
    getImageData: () => ({ data: new Uint8ClampedArray(4) }),
    measureText: () => ({ actualBoundingBoxAscent: 9, width: 8 }),
  };
  const saved = globalThis.OffscreenCanvas;
  globalThis.OffscreenCanvas = class { getContext() { return context; } };
  t.after(() => {
    if (saved === undefined) delete globalThis.OffscreenCanvas;
    else globalThis.OffscreenCanvas = saved;
  });
  const memory = new WebAssembly.Memory({ initial: 1, maximum: 1, shared: true });
  const batches = [];
  const api = fontImports(memory, true, ({ type, scalars, result }) => {
    assert.equal(type, 'usedFontHeights');
    batches.push([...scalars]);
    const heights = new Float32Array(result.buffer, 4);
    scalars.forEach((code, i) => heights.set(code === 67 ? [16, 4] : [13, 3], 2 * i));
    Atomics.store(result, 0, 1);
  });
  new Uint8Array(memory.buffer).set(new TextEncoder().encode('Arial'));
  const font = [0, 5, 0, 0, 14, 400, 0];
  function height(...codes) {
    new Uint32Array(memory.buffer, 256, codes.length).set(codes);
    assert.ok(api.used_font_height(...font, 256, codes.length, 512));
    return [...new Float32Array(memory.buffer, 512, 2)];
  }
  assert.deepEqual(height(65), [13, 3]);
  api.measure(...font, 67, 1024);
  assert.deepEqual(height(66, 65, 66), [13, 3]);
  assert.deepEqual(height(67), [16, 4]);
  assert.deepEqual(height(65), [13, 3]);
  assert.deepEqual(batches, [[65], [66, 67]]);
});
