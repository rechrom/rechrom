// Local compatibility check. Start at the document list so the site owns
// the account redirects, consent and choice of sign-in method.
import { runCheck } from './check-launcher.mjs';

const allowed = [
  'account.kdocs.cn', 'account.wps.cn', 'ac.wpscdn.cn', 'kdocs-om.wpscdn.cn',
  'qn.cache.wpscdn.cn', 'qn.cache.wpscdn.com', 'volcengine-kdocs-cache.wpscdn.cn',
  'qrcode.qwps.cn', 'qr.wps.cn', 'shuc-js.ksord.com', 'static.geetest.com',
  'gcaptcha4.geetest.com', 'gcaptcha4.geevisit.com', 'static.geevisit.com',
];
await runCheck('https://www.kdocs.cn/latest?from=docs', allowed);
