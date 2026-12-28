// A worker-local scratch surface. The guest never sees this context, the
// names of other installed fonts or pixels other than its own rendered text.
export function fontImports(memory, enabled) {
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

  function select(p, n, locale, len, size, weight, italic) {
    const c = context();
    if (!c || !(size > 0) || !Number.isFinite(size)) return null;
    c.resetTransform();
    if ('lang' in c) c.lang = read(locale, len) || 'und';
    c.font = (italic ? 'italic ' : '') + weight + ' ' + size + 'px ' + read(p, n);
    c.textBaseline = 'alphabetic';
    c.textAlign = 'left';
    c.direction = 'ltr';
    return c;
  }

  // Only probe requested names. FontFaceSet.check also succeeds for
  // non-existent families. Two distinct fallback stacks let us detect a
  // substitution without enumerating fonts or requesting local-fonts.
  function matches(p, n, scalar) {
    const c = context();
    if (!c) return false;
    const family = JSON.stringify(read(p, n));
    const text = scalar ? String.fromCodePoint(scalar) : 'Wi1m@ 0823';
    let reference;
    for (const base of ['monospace', 'serif', 'sans-serif']) {
      c.font = '48px ' + family + ', ' + base;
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

  function measure(p, n, locale, len, size, weight, italic, scalar, out) {
    const c = select(p, n, locale, len, size, weight, italic);
    if (!c) return;
    const data = new Float32Array(memory.buffer, out, 5);
    if (!scalar) {
      const m = c.measureText('Hg');
      data.set([m.fontBoundingBoxAscent ?? m.actualBoundingBoxAscent,
        m.fontBoundingBoxDescent ?? m.actualBoundingBoxDescent,
        c.measureText('x').actualBoundingBoxAscent, c.measureText('H').actualBoundingBoxAscent,
        c.measureText('0').width]);
    } else {
      const m = c.measureText(String.fromCodePoint(scalar));
      data.set([m.width, -m.actualBoundingBoxLeft, -m.actualBoundingBoxAscent,
        m.actualBoundingBoxRight, m.actualBoundingBoxDescent]);
    }
  }

  function mask(p, n, locale, len, size, weight, italic, scalar,
    a, b, c, d, x, y, width, height, stride, out) {
    const canvas = context()?.canvas;
    if (!canvas || width < 1 || height < 1 || width > 4096 || height > 4096) return;
    // Resize before setting the font since resizing resets context state.
    if (width > canvas.width) canvas.width = width;
    if (height > canvas.height) canvas.height = height;
    const target = select(p, n, locale, len, size, weight, italic);
    if (!target) return;
    target.clearRect(0, 0, width, height);
    target.setTransform(a, b, c, d, x, y);
    target.fillText(String.fromCodePoint(scalar), 0, 0);
    const pixels = target.getImageData(0, 0, width, height).data;
    const alpha = new Uint8Array(memory.buffer, out, height * stride);
    for (let row = 0, src = 3; row < height; row++) {
      for (let col = 0; col < width; col++, src += 4) alpha[row * stride + col] = pixels[src];
    }
  }
  return { available: () => !!context(), matches, measure, mask };
}
