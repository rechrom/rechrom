"""Guard linker reachability, which JS feature detection cannot test."""

import argparse
from pathlib import Path


def check(module: bytes, name: str, *, worker: bool, guest_wasm: bool) -> None:
    if not module.startswith(b"\0asm\x01\0\0\0") or b"MessageChannel" not in module:
        raise AssertionError(f"Expected a Rechrom Wasm module with core messaging for {name}")
    root = Path(__file__).resolve().parents[3]
    workers = root / "crates/script/webapi/webapi_fetch/src/workers"
    scripts = sorted(workers.glob("*.js"))
    if not scripts:
        raise RuntimeError(f"No Worker bootstrap sources found in {workers}")

    def expect(label: str, data: bytes, enabled: bool) -> None:
        if not data or (data in module) != enabled:
            problem = "missing from" if enabled else "still linked into"
            raise AssertionError(f"{label} {problem} {name} build")

    expect("Window binding", b"class Worker extends EventTarget", worker)
    expect("thread entry", b"DedicatedWorker thread", worker)
    for script in scripts:
        expect(script.name, script.read_bytes(), worker)
    bootstrap = root / "crates/script/javascript/src/quickjs_javascript_runtime/wasm.js"
    expect("WebAssembly bootstrap", bootstrap.read_bytes(), guest_wasm)
    expect("WebAssembly native binding", b"WebAssembly.Memory(): could not allocate memory", guest_wasm)
    print(f"{name}: DedicatedWorker={worker}, guest WebAssembly={guest_wasm}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("full", type=Path)
    parser.add_argument("minimal", type=Path)
    parser.add_argument("--no-guest-wasm", type=Path, help="full Web features without a Wasm provider")
    parser.add_argument("--minimal-with-guest-wasm", type=Path, help="core Web APIs with a Wasm provider")
    args = parser.parse_args()
    # The full build is a positive control for every probe. An encoding
    # change must never look like a successful removal.
    check(args.full.read_bytes(), "full", worker=True, guest_wasm=True)
    check(args.minimal.read_bytes(), "minimal", worker=False, guest_wasm=False)
    if args.no_guest_wasm:
        check(args.no_guest_wasm.read_bytes(), "no-guest-wasm", worker=True, guest_wasm=False)
    if args.minimal_with_guest_wasm:
        check(args.minimal_with_guest_wasm.read_bytes(), "minimal-with-guest-wasm", worker=False, guest_wasm=True)
