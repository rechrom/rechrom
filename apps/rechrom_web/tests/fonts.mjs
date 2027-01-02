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

test('Web strikes measure and paint the same UTF-16 grapheme across workers', t => {
  const measured = [], painted = [];
  const saved = globalThis.OffscreenCanvas;
  globalThis.OffscreenCanvas = class {
    getContext() { this.canvas = this; return this; }
    clearRect() {}
    setTransform() {}
    resetTransform() {}
    getImageData() { return { data: new Uint8ClampedArray([24, 64, 128, 255]) }; }
    measureText(text) {
      measured.push(text);
      return { actualBoundingBoxAscent: 12, width: 17 };
    }
    fillText(text) { painted.push(text); }
  };
  t.after(() => {
    if (saved === undefined) delete globalThis.OffscreenCanvas;
    else globalThis.OffscreenCanvas = saved;
  });
  const memory = new WebAssembly.Memory({ initial: 1, maximum: 1, shared: true });
  const layout = fontImports(memory, true), raster = fontImports(memory, true);
  new Uint8Array(memory.buffer).set(new TextEncoder().encode('Arial'));
  for (const [text, color] of [['हि', false], ['👩‍💻', true], ['❤️', true]]) {
    const font = [0, 5, 0, 0, 16, 400, 0, text.codePointAt(0)];
    const units = new Uint16Array(memory.buffer, 128, text.length);
    for (let i = 0; i < units.length; i++) units[i] = text.charCodeAt(i);
    layout.measure(...font, 256, 128, units.length);
    assert.equal(measured.at(-1), text);
    raster.mask(...font, 1, 0, 0, 1, 0, 0, 1, 1, 4, 512, color, 128, units.length);
    assert.equal(painted.at(-1), text);
    assert.deepEqual([...new Uint8Array(memory.buffer, 512, color ? 4 : 1)],
      color ? [24, 64, 128, 255] : [255]);
  }
});

test('a family lookup does not require an emoji face to cover Latin text', t => {
  const saved = globalThis.OffscreenCanvas;
  globalThis.OffscreenCanvas = class {
    getContext() { return this; }
    getImageData() { return { data: new Uint8ClampedArray(4) }; }
    measureText(text) {
      const covered = this.font?.startsWith('48px "Symbols",') && [' ', '👍'].includes(text);
      const width = covered ? 60 : this.font?.endsWith('monospace') ? 29 : 12;
      return { width, actualBoundingBoxAscent: 12 };
    }
  };
  t.after(() => {
    if (saved === undefined) delete globalThis.OffscreenCanvas;
    else globalThis.OffscreenCanvas = saved;
  });
  const memory = new WebAssembly.Memory({ initial: 1, maximum: 1, shared: true });
  new Uint8Array(memory.buffer).set(new TextEncoder().encode('SymbolsMissing'));
  const api = fontImports(memory, true);
  assert.equal(api.matches(0, 7, 0), true);
  assert.equal(api.matches(0, 7, '👍'.codePointAt(0)), true);
  assert.equal(api.matches(0, 7, 65), false);
  assert.equal(api.matches(7, 7, 0), false);
});

// The provider lends packed OpenType SequentialMapGroups for one import.
function cmapGroups(memory, ptr, ...words) {
  const view = new DataView(memory.buffer, ptr);
  words.forEach((word, i) => view.setUint32(i * 4, word));
  return [ptr, words.length / 3];
}

test('downloaded strikes require a fractional control to infer pixel snapping', async t => {
  const { readFile } = await import('node:fs/promises');
  const font = await readFile(new URL('../../../assets/fonts/Roboto-Regular.ttf', import.meta.url));
  const memory = new WebAssembly.Memory({ initial: Math.ceil((font.length + 12) / 65536) });
  new Uint8Array(memory.buffer).set(font);
  let normal = 1, precise = 0.5;
  const context = {
    font: '16px system-ui',
    save() { this.saved = [this.font, this.textRendering]; },
    restore() { [this.font, this.textRendering] = this.saved; },
    getImageData: () => ({ data: new Uint8ClampedArray(4) }),
    measureText(text) {
      if (text === 'H') return { actualBoundingBoxAscent: 12 };
      assert.equal(this.font, '2px RechromData1');
      assert.equal(text, String.fromCodePoint(0xf0002));
      return { width: this.textRendering === 'auto' ? normal : precise };
    },
  };
  for (const [name, value] of Object.entries({
    self: { fonts: new Set() },
    FontFace: class { status = 'loaded'; },
    OffscreenCanvas: class { getContext() { return context; } },
  })) {
    const saved = globalThis[name];
    globalThis[name] = value;
    t.after(() => {
      if (saved === undefined) delete globalThis[name];
      else globalThis[name] = saved;
    });
  }
  const api = fontImports(memory, true);
  const groups = cmapGroups(memory, font.length, 0xf0000, 0xf0002, 1);
  assert.equal(api.register(1, 0, font.length, 0, 0, ...groups), 1);
  assert.equal(api.snaps_advances(1, 3, 0.25), false);
  context.textRendering = 'optimizeSpeed';
  assert.equal(api.snaps_advances(1, 3, 0.25), true);
  assert.equal(context.font, '16px system-ui');
  assert.equal(context.textRendering, 'optimizeSpeed');
  normal = 0.5;
  assert.equal(api.snaps_advances(1, 3, 0.25), false);
  normal = precise = 1;
  assert.equal(api.snaps_advances(1, 3, 0.25), false);
});

test('a Canvas strike retains GSUB only with substitutions disabled', async t => {
  const { readFile } = await import('node:fs/promises');
  const font = await readFile(new URL('../../../assets/fonts/Roboto-Regular.ttf', import.meta.url));
  const memory = new WebAssembly.Memory({ initial: Math.ceil((font.length + 20) / 65536) });
  const bytes = new Uint8Array(memory.buffer);
  bytes.set(font);
  const groups = cmapGroups(memory, font.length, 0xf0000, 0xf0002, 1);
  const features = font.length + 12;
  bytes.set(new TextEncoder().encode('ccmpliga'), features);
  class Face {
    constructor(name, data, descriptors) {
      this.status = 'loaded';
      this.features = descriptors.featureSettings;
      const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
      this.gsub = Array.from({ length: view.getUint16(4) },
        (_, i) => view.getUint32(12 + 16 * i)).includes(0x47535542);
    }
    get featureSettings() { return this.features ?? 'normal'; }
  }
  const context = {
    getImageData: () => ({ data: new Uint8ClampedArray(4) }),
    measureText: () => ({ actualBoundingBoxAscent: 12 }),
  };
  const fonts = new Set();
  for (const [name, value] of Object.entries({
    self: { fonts }, FontFace: Face,
    OffscreenCanvas: class { getContext() { return context; } },
  })) {
    const saved = globalThis[name];
    globalThis[name] = value;
    t.after(() => {
      if (saved === undefined) delete globalThis[name];
      else globalThis[name] = saved;
    });
  }
  const api = fontImports(memory, true);
  const args = [0, font.length, 0, 0, ...groups, features];
  assert.equal(api.register(1, ...args, 2), 1);
  assert.equal(api.register(2, ...args, 0), 1); // A required LangSys feature.
  delete Face.prototype.featureSettings;
  assert.equal(api.register(3, ...args, 2), 1);
  assert.deepEqual(Array.from(fonts, face => [face.gsub, face.features]), [
    [true, '"ccmp" 0, "liga" 0'], [false, undefined], [false, undefined],
  ]);
});

test('variable typefaces register the selected axes in each worker', t => {
  // Exercise the SFNT directory and the SkFontArguments ABI. The mock
  // FontFace records the descriptors instead of parsing glyph outlines.
  const memory = new WebAssembly.Memory({ initial: 1 });
  const view = new DataView(memory.buffer);
  const bytes = new Uint8Array(memory.buffer);
  const tags = ['head', 'maxp', 'cmap', 'fvar'];
  view.setUint32(0, 0x10000);
  view.setUint16(4, tags.length);
  tags.forEach((tag, i) => {
    const record = 12 + 16 * i;
    bytes.set(new TextEncoder().encode(tag), record);
    view.setUint32(record + 8, 80 + i * 16);
    view.setUint32(record + 12, 16);
  });
  view.setUint16(96 + 4, 128); // maxp.numGlyphs
  view.setUint32(192, 0x77676874, true); // wght
  view.setFloat32(196, 625.5, true);
  view.setUint32(200, 0x736c6e74, true); // slnt
  view.setFloat32(204, -11, true);
  const loaded = [];
  const maps = [];
  class MockFace {
    constructor(name, data, descriptors) {
      this.status = 'loaded';
      this.settings = descriptors?.variationSettings;
      loaded.push([name, this.settings]);
      const sfnt = new DataView(data.buffer, data.byteOffset, data.byteLength);
      const offset = sfnt.getUint32(12 + 2 * 16 + 8);
      const count = sfnt.getUint32(offset + 24);
      maps.push(Array.from({ length: count * 3 }, (_, i) => sfnt.getUint32(offset + 28 + i * 4)));
    }
    get variationSettings() { return this.settings ?? 'normal'; }
  }
  const context = {
    getImageData: () => ({ data: new Uint8ClampedArray(4) }),
    measureText: () => ({ actualBoundingBoxAscent: 12 }),
  };
  for (const [name, value] of Object.entries({
    self: { fonts: new Set() },
    FontFace: MockFace,
    OffscreenCanvas: class { getContext() { return context; } },
  })) {
    const saved = globalThis[name];
    globalThis[name] = value;
    t.after(() => {
      if (saved === undefined) delete globalThis[name];
      else globalThis[name] = saved;
    });
  }
  const layout = fontImports(memory, true);
  const raster = fontImports(memory, true);
  const mappings = [65, 90, 5, 0xf0000, 0xf007e, 1, 0x100000, 0x100000, 3];
  const groups = cmapGroups(memory, 224, ...mappings);
  const args = [2, 0, 144, 192, 2, ...groups];
  assert.equal(layout.register(1, 0, 144, 0, 0, ...groups), 5);
  assert.equal(layout.register(...args), 5);
  assert.equal(layout.register(...args), 5);
  assert.equal(raster.register(...args), 5);
  assert.deepEqual(loaded, [
    ['RechromData1', undefined],
    ['RechromData2', '"wght" 625.5, "slnt" -11'],
    ['RechromData2', '"wght" 625.5, "slnt" -11'],
  ]);
  // The same immutable request can recreate a worker-local face after eviction.
  for (let id = 3; id <= 34; id++) layout.register(id, 0, 144, 0, 0, ...groups);
  assert.equal(layout.register(...args), 5);
  assert.deepEqual(loaded.at(-1), loaded[1]);
  for (const map of maps) assert.deepEqual(map, mappings);
  delete MockFace.prototype.variationSettings;
  assert.equal(fontImports(memory, true).register(...args), false);
});
