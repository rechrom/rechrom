// The private SFNT copy retains ordinary Unicode mappings for host hinting.
// A format 12 group also maps U+F0000..U+FFFFD directly to glyphs 1..65534.
// HarfRust reads the unmodified face. Canvas consumes final glyph IDs.
// Retain GSUB for auto-hinting only when the face disables its lookups.
function canvasFont(bytes, groups, keepGSUB) {
  const src = new DataView(bytes.buffer, bytes.byteOffset, bytes.length);
  if (![0x00010000, 0x4f54544f].includes(src.getUint32(0))) return null;
  const tables = new Map();
  for (let i = 0, n = src.getUint16(4); i < n; i++) {
    const entry = 12 + 16 * i;
    const tag = String.fromCharCode(...bytes.subarray(entry, entry + 4));
    // A worker without FontFace axis selection must keep using the
    // provider's outline at the requested coordinates.
    if (tag === 'fvar' && !('variationSettings' in FontFace.prototype)) return null;
    if (tag === 'GSUB' && !keepGSUB) continue;
    if (['GPOS', 'GDEF', 'kern', 'morx', 'mort', 'kerx', 'trak', 'DSIG'].includes(tag)) continue;
    const offset = src.getUint32(entry + 8), length = src.getUint32(entry + 12);
    if (offset + length > bytes.length) return null;
    tables.set(tag, { entry, offset, length });
  }
  if (!tables.has('cmap') || !tables.has('maxp') || !tables.has('head')) return null;
  const count = src.getUint16(tables.get('maxp').offset + 4);
  if (count < 2 || !groups.length) return null;
  const cmap = new Uint8Array(28 + groups.length);
  const map = new DataView(cmap.buffer);
  map.setUint16(2, 1); // one Windows Unicode full repertoire encoding record
  map.setUint16(4, 3);
  map.setUint16(6, 10);
  map.setUint32(8, 12);
  map.setUint16(12, 12);
  map.setUint32(16, cmap.length - 12);
  map.setUint32(24, groups.length / 12);
  cmap.set(groups, 28);

  // Repack the table directory, preserving four-byte alignment and SFNT
  // checksums. The loader already validated the immutable source tables.
  const n = tables.size, log = Math.floor(Math.log2(n)), range = 16 << log;
  const directory = 12 + 16 * n;
  let size = directory;
  for (const [tag, table] of tables) {
    if (tag === 'cmap') table.length = cmap.length;
    size += Math.ceil(table.length / 4) * 4;
  }
  if (size > bytes.length + cmap.length) return null;
  const out = new Uint8Array(size), view = new DataView(out.buffer);
  view.setUint32(0, src.getUint32(0));
  view.setUint16(4, n);
  view.setUint16(6, range);
  view.setUint16(8, log);
  view.setUint16(10, 16 * n - range);
  let dst = directory, record = 12, sum = 0, head;
  for (const [tag, { entry, offset, length }] of tables) {
    let checksum = src.getUint32(entry + 4);
    if (tag === 'cmap') {
      out.set(cmap, dst);
      checksum = 0;
      for (let i = 0; i < length; i += 4) checksum += map.getUint32(i);
    } else {
      out.set(bytes.subarray(offset, offset + length), dst);
    }
    if (tag === 'head') head = dst;
    view.setUint32(record, src.getUint32(entry));
    view.setUint32(record + 4, checksum);
    view.setUint32(record + 8, dst);
    view.setUint32(record + 12, length);
    sum += checksum;
    record += 16;
    dst += Math.ceil(length / 4) * 4;
  }
  for (let i = 0; i < directory; i += 4) sum += view.getUint32(i);
  view.setUint32(head + 8, 0xb1b0afba - sum);
  const color = tables.has('COLR') || tables.has('CBDT') || tables.has('sbix');
  return { bytes: out, kind: (color ? 2 : 1) | (tables.has('fvar') ? 4 : 0) };
}

// SimpleFontData::GlyphForCharacter (simple_font_data.cc:250-261) asks the
// selected face, before FontFallbackIterator tries the next one. Canvas
// silently substitutes system fonts even when every generic stack ends up
// on the same face. Use two distinguishable last-resort faces in the
// measurement contexts only. Neither participates in layout or raster.
function coverageStacks() {
  const registered = [];
  if (typeof FontFace === 'function' && 'sizeAdjust' in FontFace.prototype && self.fonts) {
    try {
      // Original two-glyph TrueType face, 1024 units/em. Its format 13 cmap
      // maps U+0000..10FFFF to the same one-em rectangle (glyph 1).
      const bytes = Uint8Array.from(atob('AAEAAAAKAIAAAwAgT1MvMkU5Tu0AAAEoAAAAYGNtYXAAIQA0AAABkAAAAChnbHlmJPsxIAAAAcAAAAAYaGVhZC7Te2IAAACsAAAANmhoZWEENgY3AAAA5AAAACRobXR4BgAAAAAAAYgAAAAIbG9jYQAMAAAAAAG4AAAABm1heHAABAAGAAABCAAAACBuYW1lOT057wAAAdgAAABycG9zdNjMeuIAAAJMAAAALgABAAAAAQAAOqcvjV8PPPUAAwQAAAAAAOdenDsAAAAA516cOwAAAAABAAH0AAAAAwACAAAAAAAAAAEAAAM0/zQAAAQAAAADAAEAAAEAAAAAAAAAAAAAAAAAAAACAAEAAAACAAQAAQAAAAAAAgAAAAAAAAAAAAAAAAAAAAAAAwMAAZAABQAEAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABCgAAAAAAAAAAAAAAPz8/PwAAAEEAQQM0/zQAAAM0AMwAAAAAAAAAAAAAAAAAAAAgAAACAAAABAAAAAAAAAEAAwAKAAAADAANAAAAAAAcAAAAAAAAAAEAAAAAABD//wAAAAEAAAAAAAwAAAABAAAAAAEAAfQAAwAAMREhEQEAAfT+DAAAAAYATgABAAAAAAABAAUAAAABAAAAAAACAAcABQABAAAAAAAGAAUAAAADAAEECQABAAoADAADAAEECQACAA4AFgADAAEECQAGAAoADFByb2JlUmVndWxhcgBQAHIAbwBiAGUAUgBlAGcAdQBsAGEAcgAAAAIAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAgAAAQIHbWVhc3VyZQAA'), c => c.charCodeAt(0));
      const stacks = [];
      for (const [base, sizeAdjust] of [['RechromProbeA', '100%'], ['RechromProbeB', '200%']]) {
        const face = new FontFace(base, bytes, { sizeAdjust });
        if (face.status !== 'loaded') {
          face.loaded.catch(() => {});
          break;
        }
        self.fonts.add(face);
        registered.push(face);
        const ctx = new OffscreenCanvas(1, 1).getContext('2d');
        ctx.font = '48px ' + base;
        stacks.push({ base, ctx });
      }
      // Some hosts accept the descriptor without applying it to Canvas.
      if (stacks.length === 2 &&
          stacks[0].ctx.measureText('A').width !== stacks[1].ctx.measureText('A').width) return stacks;
    } catch { /* Worker cannot register an in-memory font. */ }
    for (const face of registered) self.fonts.delete(face);
  }
  return ['monospace', 'serif', 'sans-serif'].map(base => ({ base }));
}

// A worker-local scratch surface. The guest never sees this context, the
// names of other installed fonts or pixels other than its own rendered text.
export function fontImports(memory, enabled, send) {
  const decoder = new TextDecoder();
  const read = (p, n) => decoder.decode(new Uint8Array(memory.buffer, p, n).slice());
  let ctx;
  function context() {
    if (ctx === undefined) {
      try {
        ctx = enabled && typeof OffscreenCanvas === 'function'
          ? new OffscreenCanvas(64, 64).getContext('2d', { willReadFrequently: true })
          : null;
        // Some WebViews provide a 2D context without text bounds or
        // pixel readback. Keep the file-backed fonts in that case.
        if (ctx && (!Number.isFinite(ctx.measureText('H').actualBoundingBoxAscent)
          || ctx.getImageData(0, 0, 1, 1).data.length !== 4)) ctx = null;
      } catch { ctx = null; }
    }
    return ctx;
  }

  // A FontFace belongs to one WorkerGlobalScope. Cache by immutable face
  // identity, never by a CSS name or a reusable linear-memory address.
  const faces = new Map();
  let retained = 0;
  function register(id, p, n, axes, count, groups, groupCount, features, featureCount) {
    const cached = faces.get(id);
    if (cached) {
      faces.delete(id);
      faces.set(id, cached);
      return cached.kind;
    }
    if (!context() || typeof FontFace !== 'function' || !self.fonts) return false;
    try {
      const bytes = new Uint8Array(memory.buffer, p, n);
      const cmap = new Uint8Array(memory.buffer, groups, groupCount * 12);
      // SkFontArguments::VariationPosition::Coordinate is a big-endian
      // OpenType tag and an f32 value, stored as two little-endian words
      // in WASM. Bind the selection on the face, not the shared context.
      const descriptors = {};
      if (count) {
        const view = new DataView(memory.buffer, axes, count * 8);
        const settings = [];
        for (let i = 0; i < count; i++) {
          const tag = view.getUint32(i * 8, true);
          const name = String.fromCharCode(tag >>> 24, tag >>> 16 & 255, tag >>> 8 & 255, tag & 255);
          const value = view.getFloat32(i * 8 + 4, true);
          if (!/^[ -~]{4}$/.test(name) || !Number.isFinite(value)) return false;
          settings.push(JSON.stringify(name) + ' ' + value);
        }
        descriptors.variationSettings = settings.join(', ');
      }
      const family = 'RechromData' + (id >>> 0);
      const create = options => {
        const data = canvasFont(bytes, cmap, !!options.featureSettings);
        if (!data || (count && !(data.kind & 4))) return;
        const face = new FontFace(family, data.bytes, options);
        // The WASM thread cannot pump promises during a synchronous strike.
        if (face.status !== 'loaded') {
          face.loaded.catch(() => {});
          return;
        }
        if (count && (!face.variationSettings || face.variationSettings === 'normal')) return;
        if (options.featureSettings && (!face.featureSettings || face.featureSettings === 'normal')) return;
        return { face, kind: data.kind };
      };
      let registered;
      if (featureCount && 'featureSettings' in FontFace.prototype) {
        // Blink supplies the face's resolved features to hb_shape_full
        // (harfbuzz_shaper.cc:325-353). Disable substitution on this face
        // without changing the page's font or the shared Canvas context.
        const tags = new Uint8Array(memory.buffer, features, featureCount * 4);
        const settings = [];
        for (let i = 0; i < tags.length; i += 4) {
          const name = String.fromCharCode(...tags.subarray(i, i + 4));
          settings.push(JSON.stringify(name) + ' 0');
        }
        registered = create({ ...descriptors, featureSettings: settings.join(', ') });
      }
      // Without descriptor support or with a required LangSys feature,
      // keep the private copy free of all substitution lookups.
      registered ??= create(descriptors);
      if (!registered) return false;
      const { face, kind } = registered;
      self.fonts.add(face);
      while (faces.size && (faces.size >= 32 || retained + n > 16 * 1024 * 1024)) {
        const [key, entry] = faces.entries().next().value;
        self.fonts.delete(entry.face);
        retained -= entry.size;
        faces.delete(key);
      }
      faces.set(id, { face, size: n, kind });
      retained += n;
      return kind;
    } catch { return false; }
  }

  // Canvas has no SkFont::isSubpixel. Probe the actual registered strike
  // once, using the space glyph at a design width of half a pixel. Require
  // a fractional control measurement before inferring pixel snapping.
  function snaps_advances(id, glyph, advance) {
    const c = context();
    if (!c || !faces.has(id) || !('textRendering' in c) ||
        !Number.isFinite(advance) || !(advance > 0)) return false;
    c.save();
    try {
      c.font = (0.5 / advance) + 'px RechromData' + (id >>> 0);
      const text = String.fromCodePoint(0xeffff + glyph);
      c.textRendering = 'auto';
      const normal = c.measureText(text).width;
      c.textRendering = 'geometricPrecision';
      const linear = c.measureText(text).width;
      return Number.isInteger(normal) && Number.isFinite(linear) && !Number.isInteger(linear);
    } finally {
      c.restore();
    }
  }

  // Strike::metrics and generateImage usually ask for a run of glyphs
  // with one font. Compare the short UTF-8 inputs before decoding CSS
  // again. Keep private copies only, since Wasm reuses addresses and its
  // shared memory may grow between calls.
  let selected;
  function sameBytes(bytes, start, length, saved) {
    if (length !== saved.length) return false;
    for (let i = 0; i < length; i++) {
      if (bytes[start + i] !== saved[i]) return false;
    }
    return true;
  }

  function select(p, n, locale, len, size, weight, italic) {
    const c = context();
    if (!c || !(size > 0) || !Number.isFinite(size)) return null;
    const bytes = new Uint8Array(memory.buffer);
    if (selected && selected.size === size && selected.weight === weight &&
        selected.italic === italic && sameBytes(bytes, p, n, selected.family) &&
        sameBytes(bytes, locale, len, selected.language)) return c;

    const family = bytes.slice(p, p + n);
    const language = bytes.slice(locale, locale + len);
    const lang = decoder.decode(language) || 'und';
    if ('lang' in c && c.lang !== lang) c.lang = lang;
    c.font = (italic ? 'italic ' : '') + weight + ' ' + size + 'px ' + decoder.decode(family);
    c.textBaseline = 'alphabetic';
    c.textAlign = 'left';
    c.direction = 'ltr';
    selected = n + len <= 512 ? { family, language, size, weight, italic } : undefined;
    return c;
  }

  // A family probe always uses the same 48px strike. Different sizes
  // and weights can share both hits and misses in this worker. Keep the
  // canvas language in the key since it can affect fallback selection.
  const probes = new Map();

  // Only probe requested names. FontFaceSet.check also succeeds for
  // non-existent families. Distinct fallback stacks let us detect a
  // substitution without enumerating fonts or requesting local-fonts.
  function matches(p, n, scalar) {
    const c = context();
    if (!c) return false;
    const name = read(p, n);
    if (/^Rechrom(?:Data[0-9]+|Probe[AB])$/i.test(name)) return false;
    const key = scalar + '\0' + (c.lang ?? '') + '\0' + name;
    const cached = probes.get(key);
    if (cached !== undefined) return cached;
    const matched = probe(c.lang, name, scalar);
    if (key.length <= 256) {
      if (probes.size >= 2048) probes.delete(probes.keys().next().value);
      probes.set(key, matched);
    }
    return matched;
  }

  // A run often probes hundreds of scalars from one family. Keep a tiny
  // measurement context per fallback so switching stacks doesn't reparse
  // the font for each scalar or disturb the currently selected raster font.
  let stacks;
  function probe(lang, name, scalar) {
    const family = JSON.stringify(name);
    // font_face_set.idl:49-53 uses a space for an unspecified sample.
    // A mixed Latin sample also tests fallback for unrelated characters
    // and can reject installed faces such as a color emoji font.
    const text = scalar ? String.fromCodePoint(scalar) : ' ';
    let reference;
    stacks ??= coverageStacks();
    for (const stack of stacks) {
      const c = stack.ctx ??= new OffscreenCanvas(1, 1).getContext('2d');
      if (!c) return false;
      if (stack.family !== family || c.lang !== lang) {
        if ('lang' in c) c.lang = lang;
        c.font = '48px ' + family + ', ' + stack.base;
        c.textAlign = 'left';
        c.direction = 'ltr';
        stack.family = family;
      }
      const m = c.measureText(text);
      if (!reference) reference = m;
      else if (m.width !== reference.width ||
        m.actualBoundingBoxLeft !== reference.actualBoundingBoxLeft ||
        m.actualBoundingBoxRight !== reference.actualBoundingBoxRight ||
        m.actualBoundingBoxAscent !== reference.actualBoundingBoxAscent ||
        m.actualBoundingBoxDescent !== reference.actualBoundingBoxDescent) return false;
    }
    return true;
  }

  // Only system strikes need host CSS metrics. The worker sends a small
  // independent buffer, never a view into the Wasm heap.
  const metricsCache = new Map();
  function systemFontMetrics(c) {
    if (!send) return;
    const font = c.font, lang = c.lang || 'und';
    const key = lang + '\0' + font;
    const cacheable = key.length <= 512;
    const cached = cacheable && metricsCache.get(key);
    if (cached) return cached;
    const result = new Int32Array(new SharedArrayBuffer(12));
    result[0] = -1;
    send({ type: 'fontLineHeight', font, lang, result });
    Atomics.wait(result, 0, -1);
    const height = Atomics.load(result, 0);
    const sizes = new Float32Array(result.buffer, 4, 2);
    const metrics = { height, xHeight: sizes[0], capHeight: sizes[1] };
    if (cacheable) {
      if (metricsCache.size >= 256) metricsCache.delete(metricsCache.keys().next().value);
      metricsCache.set(key, metrics);
    }
    return metrics;
  }

  // Layout and raster workers read the same immutable grapheme. Copy out
  // of shared Wasm memory before decoding, as for CSS family and locale.
  const utf16 = new TextDecoder('utf-16le', { ignoreBOM: true });
  function glyphText(scalar, text, count) {
    return count ? utf16.decode(new Uint8Array(memory.buffer, text, count * 2).slice())
      : String.fromCodePoint(scalar);
  }

  function measure(p, n, locale, len, size, weight, italic, scalar, out, text, count) {
    const c = select(p, n, locale, len, size, weight, italic);
    if (!c) return 0;
    const data = new Float32Array(memory.buffer, out, 5);
    if (!scalar) {
      const m = c.measureText('Hg');
      const metrics = systemFontMetrics(c);
      data.set([m.fontBoundingBoxAscent ?? m.actualBoundingBoxAscent,
        m.fontBoundingBoxDescent ?? m.actualBoundingBoxDescent,
        metrics?.xHeight || c.measureText('x').actualBoundingBoxAscent,
        metrics?.capHeight || c.measureText('H').actualBoundingBoxAscent,
        c.measureText('0').width]);
      return metrics?.height > 0 ? metrics.height - Math.round(data[0]) - Math.round(data[1]) : 0;
    } else {
      // If line layout needs this strike, shape measurements between
      // queries can share the next batch without widening the current line.
      const used = selected?.used;
      if (used && used.pending.size < 2048 && !used.cache.has(scalar)) used.pending.add(scalar);
      const m = c.measureText(glyphText(scalar, text, count));
      data.set([m.width, -m.actualBoundingBoxLeft, -m.actualBoundingBoxAscent,
        m.actualBoundingBoxRight, m.actualBoundingBoxDescent]);
    }
    return 0;
  }

  // One request for the unseen glyphs in a shape slice. The cache is local
  // to this worker and keyed by the same resolved strike as the glyph masks.
  // Do not retain text or send the host the order of the glyphs.
  const usedHeights = new Map();
  function usedStrike(c) {
    if (selected?.used) return selected.used;
    const font = c.font, lang = c.lang || 'und';
    const key = lang + '\0' + font;
    let strike = usedHeights.get(key);
    if (!strike) {
      strike = { font, lang, cache: new Map(), pending: new Set() };
      if (key.length <= 512) {
        if (usedHeights.size >= 256) usedHeights.delete(usedHeights.keys().next().value);
        usedHeights.set(key, strike);
      }
    }
    if (selected) selected.used = strike;
    return strike;
  }

  // The worker has no GPOS table for system faces and Canvas cannot
  // select halt. Request only the distinct missing alternates, in scalar
  // order, then restore the requested order in the caller's buffer.
  function alternate_spacing(p, n, locale, len, size, weight, italic, ptr, count, out) {
    if (!send || !count) return;
    const c = select(p, n, locale, len, size, weight, italic);
    if (!c) return;
    const strike = usedStrike(c);
    const cache = strike.alternates ??= new Map();
    const codes = new Uint32Array(memory.buffer, ptr, count);
    let missing;
    for (const code of codes) {
      if (!cache.has(code)) (missing ??= new Set()).add(code);
    }
    if (missing) {
      const scalars = Uint32Array.from(missing).sort();
      const result = new Int32Array(new SharedArrayBuffer(4 + 4 * scalars.length));
      const values = new Float32Array(result.buffer, 4);
      values.fill(NaN);
      send({ type: 'alternateSpacing', font: strike.font, lang: strike.lang, scalars, result });
      Atomics.wait(result, 0, 0);
      for (let i = 0; i < scalars.length; ++i) {
        if (Number.isFinite(values[i])) cache.set(scalars[i], values[i]);
      }
    }
    const changes = new Float32Array(memory.buffer, out, count);
    for (let i = 0; i < count; ++i) changes[i] = cache.get(codes[i]) ?? 0;
  }

  function used_font_height(p, n, locale, len, size, weight, italic, ptr, count, out) {
    if (!send || !count) return false;
    const c = select(p, n, locale, len, size, weight, italic);
    if (!c) return false;
    const { font, lang, cache, pending } = usedStrike(c);
    let ascent = 0, descent = 0, missing;
    for (const code of new Uint32Array(memory.buffer, ptr, count)) {
      const entry = cache.get(code);
      if (entry) {
        ascent = Math.max(ascent, entry[0]);
        descent = Math.max(descent, entry[1]);
      } else {
        (missing ??= new Set()).add(code);
      }
    }
    if (missing) {
      for (const code of missing) pending.add(code);
      const scalars = Uint32Array.from(pending).sort();
      pending.clear();
      const result = new Int32Array(new SharedArrayBuffer(4 + 8 * scalars.length));
      const values = new Float32Array(result.buffer, 4);
      send({ type: 'usedFontHeights', font, lang, scalars, result });
      Atomics.wait(result, 0, 0);
      for (let i = 0; i < scalars.length; ++i) {
        const a = values[2 * i], d = values[2 * i + 1];
        if (!(a + d > 0)) continue;
        if (missing.has(scalars[i])) {
          ascent = Math.max(ascent, a);
          descent = Math.max(descent, d);
        }
        if (cache.size >= 2048) cache.delete(cache.keys().next().value);
        cache.set(scalars[i], [a, d]);
      }
    }
    const metrics = new Float32Array(memory.buffer, out, 2);
    metrics[0] = ascent;
    metrics[1] = descent;
    return ascent + descent > 0;
  }

  function mask(p, n, locale, len, size, weight, italic, scalar,
    a, b, c, d, x, y, width, height, stride, out, color, text, count) {
    const canvas = context()?.canvas;
    if (!canvas || width < 1 || height < 1 || width > 4096 || height > 4096) return;
    // Resize before setting the font since resizing resets context state.
    if (width > canvas.width || height > canvas.height) {
      if (width > canvas.width) canvas.width = width;
      if (height > canvas.height) canvas.height = height;
      selected = undefined;
    }
    const target = select(p, n, locale, len, size, weight, italic);
    if (!target) return;
    target.clearRect(0, 0, width, height);
    target.setTransform(a, b, c, d, x, y);
    target.fillText(glyphText(scalar, text, count), 0, 0);
    target.resetTransform();
    const pixels = target.getImageData(0, 0, width, height).data;
    const dst = new Uint8Array(memory.buffer, out, height * stride);
    if (color) {
      // Web Skia N32 is premultiplied RGBA. Canvas readback is straight RGBA.
      for (let row = 0, src = 0; row < height; row++) {
        for (let col = 0, pos = row * stride; col < width; col++, src += 4, pos += 4) {
          const a = pixels[src + 3];
          for (let k = 0; k < 3; k++) dst[pos + k] = (pixels[src + k] * a + 127) / 255;
          dst[pos + 3] = a;
        }
      }
      return;
    }
    for (let row = 0, src = 3; row < height; row++) {
      for (let col = 0; col < width; col++, src += 4) dst[row * stride + col] = pixels[src];
    }
  }
  return { available: () => !!context(), register, snaps_advances, matches, measure, alternate_spacing, used_font_height, mask };
}
