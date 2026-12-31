// Local compatibility check. Start at the document list so the site owns
// the account redirects, consent and choice of sign-in method.
import { runCheck } from './check-launcher.mjs';

const allowed = [
  'account.kdocs.cn', 'account.wps.cn', 'ac.wpscdn.cn', 'kdocs-om.wpscdn.cn',
  'qn.cache.wpscdn.cn', 'qn.cache.wpscdn.com', 'volcengine-kdocs-cache.wpscdn.cn',
  // Short links redirect to the document viewer. The viewer loads regional
  // WebOffice builds from separate origins, even for a read-only document.
  'kdocs.cn', '365.kdocs.cn', 'securitydoc.kdocs.cn',
  'volcengine-cache-weboffice.wpscdn.cn', 'weboffice-hw-cache.wpscdn.cn',
  'multiapp2-cache-weboffice.wpscdn.cn',
  'qrcode.qwps.cn', 'qr.wps.cn', 'shuc-js.ksord.com', 'static.geetest.com',
  'gcaptcha4.geetest.com', 'gcaptcha4.geevisit.com', 'static.geevisit.com',
];
await runCheck('https://www.kdocs.cn/latest?from=docs', allowed);
