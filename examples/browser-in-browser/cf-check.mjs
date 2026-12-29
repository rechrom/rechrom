// Local, manual check using Cloudflare's public Troubleshooter.
import { runCheck } from './check-launcher.mjs';

const allowed = ['challenges.cloudflare.com', 'fonts.googleapis.com', 'fonts.gstatic.com', 'www.cloudflare.com'];
console.log('请用本机浏览器打开下方 localhost 地址。以 WASM 中的 Turnstile Troubleshooter 页面最终结果为准。');
console.log('rejected 表示中继在转发前拒绝请求。forwarded 仅表示中继已发送响应。按 Ctrl+C 退出。');
await runCheck('https://debug.challenges.cloudflare.com/', allowed);
