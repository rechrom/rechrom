// Manual check only. The additional frame origin is listed in Google's
// reCAPTCHA CSP guidance: https://developers.google.com/recaptcha/docs/faq
import { runCheck } from './check-launcher.mjs';

const allowed = ['www.gstatic.com', 'fonts.gstatic.com', 'ssl.gstatic.com', 'recaptcha.google.com',
  'play.google.com', 'ogads-pa.clients6.google.com'];
console.log('在本机浏览器打开下方 Open 地址。WASM 会显示 Google 首页，终端只记录脱敏摘要。');
console.log('relayStatus 是中继拒绝码，status 是上游响应码。可用 --allow-origin 追加来源。按 Ctrl+C 退出。');
await runCheck('https://www.google.com/', allowed);
