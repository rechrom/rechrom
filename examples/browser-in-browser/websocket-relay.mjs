// Optional local example. Both ends terminate WebSocket framing here. No
// CONNECT, arbitrary upgrades, redirects, host cookies or arbitrary headers.
import { WebSocket, WebSocketServer } from 'ws';

const limit = 8 * 1024 * 1024;
const safeCode = code => code === 1000 || (code >= 3000 && code < 5000);
export function installSockets(server, relay, origin, allowed) {
  const wss = new WebSocketServer({ noServer: true, maxPayload: limit, perMessageDeflate: false });
  server.on('upgrade', (req, socket, head) => {
    if (req.url !== '/proxy/socket' || req.headers.origin !== origin ||
        req.headers.host !== new URL(origin).host || wss.clients.size >= 32) return socket.destroy();
    wss.handleUpgrade(req, socket, head, client => {
      let remote, release, started = false;
      const timer = setTimeout(() => client.terminate(), 5000).unref();
      const fail = () => client.terminate();
      client.on('error', fail);
      client.once('close', (code, reason) => {
        clearTimeout(timer);
        release?.();
        if (remote?.readyState === WebSocket.CONNECTING) remote.terminate();
        else if (remote?.readyState === WebSocket.OPEN) {
          if (safeCode(code)) remote.close(code, reason);
          else remote.close();
        }
      });
      const send = (data, binary = false) => {
        if (client.readyState !== WebSocket.OPEN) return;
        if (client.bufferedAmount > limit) return fail();
        client.send(data, { binary });
      };
      client.on('message', (data, binary) => {
        if (!started) {
          started = true;
          if (binary || data.length > 32768) return fail();
          try {
            const { token, url, origin: page, protocols } = JSON.parse(data.toString());
            const target = new URL(url);
            const secure = target.protocol === 'wss:';
            if ((!secure && target.protocol !== 'ws:') || target.username || target.password ||
                target.hash || !Array.isArray(protocols) || protocols.some(p => typeof p !== 'string'))
              return fail();
            // Require the initiating page and the socket to share an explicit
            // origin. Upgrade permissions never follow the HTTP allow list.
            const endpoint = (secure ? 'https://' : 'http://') + target.host;
            if (page !== endpoint || !allowed.has(endpoint)) return fail();
            const lease = relay.admitSocket(token, fail, secure);
            if (!lease) return fail();
            release = lease.release;
            clearTimeout(timer);
            remote = new WebSocket(target, protocols, {
              origin: page, agent: lease.agent, followRedirects: false,
              maxPayload: limit, handshakeTimeout: 20000, perMessageDeflate: false,
            });
          } catch { return fail(); }
          remote.on('error', fail);
          remote.once('open', () => send(JSON.stringify({ open: remote.protocol })));
          remote.on('message', (buf, isBinary) => {
            if (isBinary) send(buf, true);
            else send(JSON.stringify({ text: buf.toString() }));
          });
          remote.once('close', (code, reason) => {
            send(JSON.stringify({ close: code, reason: reason.toString() }));
            client.close();
          });
          return;
        }
        if (remote?.readyState !== WebSocket.OPEN || remote.bufferedAmount > limit) return fail();
        remote.send(data, { binary }, err => {
          if (err) return fail();
          send(JSON.stringify({ consumed: data.length }));
        });
      });
    });
  });
  server.once('close', () => wss.close());
}
