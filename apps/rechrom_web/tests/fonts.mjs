import assert from 'node:assert/strict';
import test from 'node:test';
import { fontImports } from '../../../crates/platform/platform_web/fonts.js';

test('normal line height is measured even when the font key is too long to cache', t => {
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
  const api = fontImports(memory, true, ({ type, result }) => {
    assert.equal(type, 'fontLineHeight');
    Atomics.store(result, 0, 18);
  });
  for (const family of ['Helvetica, sans-serif', '"' + 'missing'.repeat(90) + '", Helvetica, sans-serif']) {
    const bytes = new TextEncoder().encode(family);
    new Uint8Array(memory.buffer).set(bytes);
    const leading = api.measure(0, bytes.length, 0, 0, 16, 400, 0, 0, 1024);
    assert.equal(leading, 1);
  }
});
