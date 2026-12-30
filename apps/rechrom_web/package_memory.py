"""Bundle the optional Memory document and pin it to the matching host."""
import base64
import hashlib
from pathlib import Path
import sys


def package(out: Path):
    src = Path('devtools/memory')
    html = (src / 'index.html').read_text().format(
        css=(src / 'memory.css').read_text(), js=(src / 'memory.js').read_text()).encode()
    (out / 'memory').mkdir(exist_ok=True)
    (out / 'memory/client.html').write_bytes(html)
    integrity = base64.b64encode(hashlib.sha256(html).digest()).decode()
    host = out / 'rechrom.js'
    marker = '\n// Optional Memory client\n'
    source = host.read_text().partition(marker)[0]
    loader = Path('apps/rechrom_web/memory_host.js').read_text()
    host.write_text(source + marker + f"const memoryIntegrity = 'sha256-{integrity}';\n" + loader)


if __name__ == '__main__':
    package(Path(sys.argv[1]))
