
// Appended to rechrom.js only for --devtools-ui. Share one installation
// across requests, even if an earlier toggle was cancelled mid-download.
function bindDevToolsHost(browser, worker, signal, inject) {
  let installation;
  async function asset(name) {
    const response = await fetch(new URL('./devtools/' + name, import.meta.url),
      { integrity: devToolsIntegrity[name], signal });
    if (!response.ok) throw new Error(name + ' HTTP ' + response.status);
    return response.arrayBuffer();
  }
  async function install() {
    const [module, html] = await Promise.all([
      asset('backend.wasm').then(bytes => WebAssembly.compile(bytes)),
      asset('client.html'),
    ]);
    signal.throwIfAborted();
    inject(module);
    await new Promise((resolve, reject) => {
      const { port1, port2 } = new MessageChannel();
      const abort = () => {
        port1.close();
        reject(signal.reason);
      };
      signal.addEventListener('abort', abort, { once: true });
      port1.onmessage = ({ data }) => {
        signal.removeEventListener('abort', abort);
        port1.close();
        if (data === null) resolve();
        else reject(new Error(data));
      };
      worker.postMessage({ type: 'installDevTools', html: new Uint8Array(html), port: port2 }, [html, port2]);
    });
  }
  browser.installDevTools = () => {
    signal.throwIfAborted();
    return installation ??= install().catch(error => {
      inject(undefined);
      installation = undefined;
      if (signal.aborted) throw error;
      throw new Error('DevTools load failed: ' + error);
    });
  };
  return async ({ type, payload }) => {
    if (type !== 'devtools.open') return;
    try {
      await browser.installDevTools();
    } catch (error) {
      if (!signal.aborted) browser.sendBrowserMessage({ type: 'devtools.error', payload });
      throw error;
    }
    browser.sendBrowserMessage({ type: 'devtools.ready', payload });
  };
}
