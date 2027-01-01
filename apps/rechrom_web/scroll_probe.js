
// Appended to worker.js only in a --scroll-probe build. The UI worker is
// the only one running a JS event loop while the browser is active.
self.startScrollTrace = (extraCategories = []) => {
  input(encoder.encode(JSON.stringify(extraCategories)));
  return api.scroll_trace_start();
};
self.stopScrollTrace = () => {
  const result = api.scroll_trace_stop();
  if (!result) throw new Error('Could not collect scroll trace');
  const ptr = Number(result & 0xffffffffn);
  const length = Number(result >> 32n);
  return decoder.decode(new Uint8Array(memory.buffer, ptr, length).slice());
};
