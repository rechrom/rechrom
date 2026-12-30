"""Assemble the optional SDK assets without touching the browser WASM."""
import base64
import hashlib
import json
from pathlib import Path
import sys

out = Path(sys.argv[1])
src = Path('devtools/client/src')
html = (src / 'index.html').read_text().format(
    css=(src / 'devtools.css').read_text(), js=(src / 'devtools.js').read_text())
(out / 'devtools/client.html').write_bytes(html.encode())
hashes = {}
for name in ('backend.wasm', 'client.html'):
    digest = hashlib.sha256((out / 'devtools' / name).read_bytes()).digest()
    hashes[name] = 'sha256-' + base64.b64encode(digest).decode()
# Repackage matching assets after a backend-only build. Keep this idempotent
# so updating integrity values never needs a new browser link.
host = Path('crates/platform/platform_web/canvas.js').read_text()
loader = Path('apps/rechrom_web/devtools_host.js').read_text()
(out / 'rechrom.js').write_text(
    host + '\nconst devToolsIntegrity = ' + json.dumps(hashes) + ';\n' + loader)
