// Local diagnostic launchers pin the start page and bind to loopback. Keep
// operator-supplied origins additive and let server.mjs validate each one.
import { parseArgs } from 'node:util';

export function checkArguments(url, hosts, args = process.argv.slice(2)) {
  const { values } = parseArgs({ args, options: {
    port: { type: 'string', default: '0' },
    'allow-socket': { type: 'string', multiple: true, default: [] },
    'allow-origin': { type: 'string', multiple: true, default: [] },
  } });
  const origins = new Set([...hosts.map(host => 'https://' + host), ...values['allow-origin']]);
  return ['--diagnostics', '--port', values.port, '--url', url,
    ...values['allow-socket'].map(origin => '--allow-socket=' + origin),
    ...Array.from(origins, origin => '--allow-origin=' + origin)];
}

export async function runCheck(url, hosts) {
  const original = process.argv;
  process.argv = [...original.slice(0, 2), ...checkArguments(url, hosts)];
  try {
    await import('./server.mjs');
  } finally {
    process.argv = original;
  }
}
