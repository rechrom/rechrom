
// Only the attachment worker enters the independent WASI reactor. Its
// private memory is never wired to the browser's shared heap or table.
function runInspection(module) {
  let provider, reply;
  const heap = { get buffer() { return provider.memory.buffer; } };
  const { wasi_snapshot_preview1 } = wasiImports(heap, counters, send);
  const engine = {
    request(ptr, size) {
      const dest = api.input(size);
      new Uint8Array(memory.buffer, dest, size).set(new Uint8Array(heap.buffer, ptr, size));
      reply = api.inspection_request();
      return Number(reply >> 32n);
    },
    read(ptr) {
      const size = Number(reply >> 32n);
      new Uint8Array(heap.buffer, ptr, size).set(
        new Uint8Array(memory.buffer, Number(reply & 0xffffffffn), size));
      reply = undefined;
    },
  };
  try {
    provider = new WebAssembly.Instance(module, { engine, wasi_snapshot_preview1 }).exports;
    provider._initialize();
    provider.run_session();
  } catch (error) {
    // Return through Rust so the attachment, outstanding borrows and
    // any active trace are released even when the plugin traps.
    send({ type: 'inspectionError', message: String(error) });
  }
}
