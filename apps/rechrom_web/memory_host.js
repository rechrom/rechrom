// Only the Web adapter knows the SDK ledger's platform-specific hierarchy.
// sbrk grows above the imported memory. A released startup reservation
// belongs to the reusable pool, even when memory.buffer stays large.
function heapBudget(usedBytes, limitBytes) {
  if (!Number.isSafeInteger(usedBytes) || usedBytes < 0 || usedBytes > limitBytes || !limitBytes) return null;
  const ratio = usedBytes / limitBytes;
  return { usedBytes, limitBytes, availableBytes: limitBytes - usedBytes, estimated: true,
    pressure: ratio >= .9 ? 'critical' : ratio >= .75 ? 'high' : 'normal' };
}

function panelSnapshot({status, ledger, limitBytes}, initialBytes) {
  if (status !== 'balanced') return {status};
  const blocks = ledger.children.find(n => n.name === 'WASI');
  const engine = blocks.children.find(n => n.name === 'Rust');
  const unattributed = engine.children.find(n => n.name === 'UnattributedRust');
  const other = blocks.children.find(n => n.name === 'OtherWASI');
  const budget = heapBudget(blocks.totalBytes, limitBytes - initialBytes);
  const remainder = ledger.totalBytes - initialBytes - blocks.totalBytes;
  if (!budget || remainder < 0 || limitBytes < ledger.totalBytes) return {status: 'inconsistent'};
  budget.growthBytes = limitBytes - ledger.totalBytes;
  const heap = { name: 'Heap', kind: 'heap', totalBytes: blocks.totalBytes, children: [
    {name: 'Engine', kind: 'engine', totalBytes: engine.totalBytes, children: [
      engine.children.find(n => n.name === 'Browser'),
      {name: 'Unattributed', kind: 'unattributed', bytes: unattributed.bytes},
    ]},
    {name: 'Other blocks and padding', bytes: other.bytes},
  ]};
  return {status, budget, ledger: {
    name: 'Current capacity', totalBytes: ledger.totalBytes, children: [
      heap, {name: 'Base reservation', bytes: initialBytes}, {name: 'Pool remainder', bytes: remainder},
    ],
  }};
}

// The sidebar belongs to one browser. A pending fetch or sample is valid
// only for the session that requested it, including across rapid reopens.
function bindMemoryHost(browser, post, signal, forward, {initialBytes, limitBytes, onMemoryUsage}) {
  let serial = 0, active, html;
  let reading = false;
  browser.requestMemoryUsage = () => {
    if (reading || signal.aborted) return;
    reading = true;
    post('memory_usage');
  };
  const close = () => {
    if (!active) return;
    const session = active;
    active = undefined;
    clearTimeout(session.timeout);
    session.abort.abort();
    session.ready.reject(session.abort.signal.reason);
    if (session.mounted && !signal.aborted) post('memory_close', [session.id]);
  };
  signal.addEventListener('abort', close, { once: true });
  Object.defineProperty(browser, 'memoryPanelOpen', { get: () => !!active });
  browser.closeMemory = close;
  browser.openMemory = () => {
    signal.throwIfAborted();
    if (active) return active.ready.promise;
    serial = (serial + 1) >>> 0 || 1;
    const session = active = {
      id: serial, abort: new AbortController(), ready: Promise.withResolvers(),
    };
    async function mount() {
      if (!html) {
        const response = await fetch(new URL('./memory/client.html', import.meta.url),
          { integrity: memoryIntegrity, signal: session.abort.signal });
        if (!response.ok) throw new Error('Memory client HTTP ' + response.status);
        const text = await response.text();
        if (active !== session) return;
        html = text;
      }
      session.mounted = true;
      post('memory_open', [session.id], [html]);
      session.timeout = setTimeout(() => {
        if (active !== session) return;
        session.ready.reject(new Error('Memory panel did not respond'));
        close();
      }, 30000);
    }
    mount().catch(error => {
      if (active === session) {
        session.ready.reject(error);
        close();
      }
    });
    return session.ready.promise;
  };
  return async (message, instance) => {
    const { type, payload } = message;
    if (type === 'memory.usage') {
      reading = false;
      onMemoryUsage?.(heapBudget(Number(payload), limitBytes - initialBytes));
      return;
    }
    if (!['memory.sample', 'memory.close', 'memory.error'].includes(type))
      return forward?.(message, instance);
    const session = active;
    if (!session || String(session.id) !== payload) return;
    if (type === 'memory.error') {
      session.ready.reject(new Error('Memory panel unavailable'));
      return close();
    }
    if (type === 'memory.close') {
      close();
      if (onMemoryUsage) browser.requestMemoryUsage();
      return;
    }
    if (session.pending) return;
    session.pending = true;
    try {
      const stats = await browser.memoryStats();
      if (active !== session) return;
      const sample = panelSnapshot(stats, initialBytes);
      post('memory_reply', [session.id], [JSON.stringify(sample)]);
      clearTimeout(session.timeout);
      session.ready.resolve();
      if (sample.budget) onMemoryUsage?.(sample.budget);
    } catch (error) {
      if (active === session) {
        session.ready.reject(error);
        close();
        throw error;
      }
    } finally {
      session.pending = false;
    }
  };
}
