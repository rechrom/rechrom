import { createBrowser } from './rechrom/rechrom.js';

let failed = false;
const status = document.querySelector('output');
function showError(error) {
  failed = true;
  status.hidden = false;
  status.textContent = error.message;
  console.error(error);
}

let transport;
try {
  if (document.body.dataset.transport === 'proxy') {
    const { ProxyHTTPTransport } = await import('./proxy.mjs');
    transport = await ProxyHTTPTransport.open(showError);
  }
  const browser = await createBrowser({
    canvas: document.querySelector('canvas'),
    transport,
    webSocketTransport: transport?.webSocketTransport,
    url: transport?.url ?? new URL('./welcome.html', location.href).href,
    onFirstFrame() { if (!failed) status.hidden = true; },
    onTitle(title) { document.title = title || 'Rechrom'; },
    onError: showError,
  });
  addEventListener('pagehide', e => { if (!e.persisted) browser.dispose(); });
} catch (error) {
  transport?.close();
  showError(error);
}
