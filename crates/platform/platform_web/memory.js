// One WebAssembly memory backs one Browser. Only the Web host knows that
// Browser allocations go through Rust Global and Rust System through WASI.
// Only leaves have bytes. Summing them once must recover every subtotal.
function owner({ name, id, title, liveBytes, directBytes, children }) {
  const node = { name, id };
  if (title) node.title = title;
  if (!children.length) return { ...node, bytes: directBytes };
  const parts = children.map(owner);
  if (directBytes) parts.push({ name: 'Self', bytes: directBytes });
  return { ...node, totalBytes: liveBytes, children: parts };
}

function split(name, totalBytes, part, remainder) {
  const bytes = totalBytes - (part.totalBytes ?? part.bytes);
  return { name, totalBytes, children: [part, { name: remainder, bytes }] };
}

// Counters are read while the other workers run. Never hide a negative
// remainder by clamping it or changing a measured parent total.
function balanced(node) {
  if (!node.children) return Number.isSafeInteger(node.bytes) && node.bytes >= 0;
  return node.children.every(balanced) &&
    node.totalBytes === node.children.reduce((sum, c) => sum + (c.totalBytes ?? c.bytes), 0);
}

export function memorySnapshot(sample, limitBytes, spawnedWorkers) {
  const { heap, instance = null, platform = null, linearBytes } = sample;
  const wasiHeap = sample.wasiHeap ? { ...sample.wasiHeap, spawnedWorkers } : null;
  const result = {
    status: 'unavailable', ledger: null, limitBytes,
    // Skia can release foreign buffers. Its signed flow is not a disjoint owner.
    diagnostics: { spawnedWorkers, skiaNetUsableBytes: wasiHeap?.skiaNetUsableBytes ?? null },
  };
  if (heap && instance && wasiHeap) {
    // A current Browser supplies the extra bytes from its injected capture.
    // Only older modules require a local subtraction. A null value signals
    // that the counter and the owner tree could not be reconciled.
    const other = 'otherBytes' in heap
      ? { name: 'UnattributedRust', bytes: heap.otherBytes, source: 'host' }
      : { name: 'UnattributedRust', bytes: heap.liveBytes - instance.liveBytes };
    const rust = { name: 'Rust', totalBytes: heap.liveBytes, children: [owner(instance), other] };
    const wasi = split('WASI', wasiHeap.usableBytes, rust, 'OtherWASI');
    const ledger = split('LinearMemory', linearBytes, wasi, 'OutsideWASI');
    if (balanced(ledger)) {
      result.status = 'balanced';
      result.ledger = ledger;
    } else {
      result.status = 'inconsistent';
    }
  }
  // Older SDK callers can still read these directly. Keep overlapping
  // observations out of enumeration and JSON exports.
  return Object.defineProperties(result, {
    heap: { value: heap }, instance: { value: instance }, platform: { value: platform },
    wasiHeap: { value: wasiHeap }, linearBytes: { value: linearBytes },
  });
}
