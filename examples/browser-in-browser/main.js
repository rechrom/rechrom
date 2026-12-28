import { createBrowser } from './rechrom/rechrom.js';

const status = document.querySelector('output');
function showError(error) {
  status.hidden = false;
  status.textContent = error.message;
  console.error(error);
}

try {
  const browser = await createBrowser({
    canvas: document.querySelector('canvas'),
    url: new URL('./welcome.html', location.href).href,
    onTitle(title) { document.title = title || 'Rechrom'; },
    onError: showError,
  });
  status.hidden = true;
  addEventListener('pagehide', e => { if (!e.persisted) browser.dispose(); });
} catch (error) {
  showError(error);
}
