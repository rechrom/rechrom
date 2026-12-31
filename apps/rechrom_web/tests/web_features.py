"""Guard linker reachability, which JS feature detection cannot test."""

import argparse
from pathlib import Path


def check(
    module: bytes, name: str, *, worker: bool, guest_wasm: bool,
    crypto: bool, media: str, images: bool, runtime: str = 'quickjs', builtin_images: bool = False,
    html_media: bool | None = None, svg: bool = True, svg_dom: bool = False,
    canvas: bool | None = None,
) -> None:
    if not module.startswith(b"\0asm\x01\0\0\0"):
        raise AssertionError(f"Expected a Wasm module for {name}")
    root = Path(__file__).resolve().parents[3]
    workers = root / "crates/script/webapi/webapi_fetch/src/workers"
    scripts = sorted(workers.glob("*.js"))
    if not scripts:
        raise RuntimeError(f"No Worker bootstrap sources found in {workers}")

    def expect(label: str, data: bytes, enabled: bool) -> None:
        if not data or (data in module) != enabled:
            problem = "missing from" if enabled else "still linked into"
            raise AssertionError(f"{label} {problem} {name} build")

    # libregexp serves native form validation even without a page VM.
    # Probe the VM and its browser adapter separately from the matcher.
    expect("form regexp", b"quickjs/src/libregexp", True)
    expect("QuickJS interpreter", b"quickjs/src/quickjs/", runtime == "quickjs")
    expect("QuickJS host bridge", b"quickjs_javascript_runtime/adapter", runtime == "quickjs")
    expect("host script imports", b"scriptruntime", runtime == "host")
    expect("host callback export", b"rechrom_script_dispatch", runtime == "host")
    if runtime != "none":
        expect("core messaging", b"MessageChannel", True)
    expect("Window binding", b"class Worker extends EventTarget", worker)
    expect("thread entry", b"DedicatedWorker thread", worker)
    for source in scripts:
        expect(source.name, source.read_bytes(), worker)
    bootstrap = root / "crates/script/javascript/src/quickjs_javascript_runtime/wasm.js"
    expect("WebAssembly bootstrap", bootstrap.read_bytes(), guest_wasm)
    expect("WebAssembly native binding", b"WebAssembly.Memory(): could not allocate memory", guest_wasm)
    # The shared binding handles getRandomValues even in the core preset.
    # Check strings specific to the default implementation, including its
    # dependencies, so a retained trait-object vtable fails this test.
    expect("Web Crypto AES", b"AES key data must be 128 or 256 bits", crypto)
    expect("Web Crypto RSA", b"webcrypto/src/rsa_keys.rs", crypto)
    expect("Web Crypto curve backend", b"curve25519-dalek-", crypto)
    # A missing decoder pipeline alone does not prove that the Window's
    # media bootstrap and HTMLMediaElement implementation were removed.
    if html_media is None:
        html_media = media != "none"
    playback = root / "crates/script/webapi/webapi_html/src/media_element.js"
    expect("HTML media bootstrap", playback.read_bytes(), html_media)
    expect("HTML media element algorithms", b"webapi_html/src/html_media_element.rs", html_media)
    expect("HTML media pipeline", b"media-pipeline", media != "none")
    expect("host audio decoder", b"\x05audio\x0bdecode_file", media in ("full", "audio"))
    expect("host video decoder", b"\x05video\x09copy_nv12", media in ("full", "video"))
    expect("software Opus decoder", b"opus-decoder-", False)
    expect("software AV1 video decoder", b"media/media/src/dav1d_video_decoder.rs", False)
    # SVG has a document decoder, separate from bitmap providers. Minimal
    # builds keep the renderer unless the entire capability is excluded.
    expect("SVG DOM bootstrap", b"class SVGSVGElement extends SVGGraphicsElement", svg_dom)
    expect("SVG animated properties", b"webapi_dom/src/svg_types.rs", svg_dom)
    expect("SVG layout", b"layout_algo_svg/src/", svg)
    expect("SVG paint", b"paint_painter_svg/src/", svg)
    expect("SVG image decoder", b"document_image/src/svg_image.rs", svg)
    expect("SVG image Accept header", b"image/svg+xml,", svg)
    # Check the two presets independently of the image decoder. Interface
    # names alone also occur in WebIDL argument types and exception strings.
    if canvas is not None:
        expect("canvas element", b"idlInterface(HTMLCanvasElement,", True)
        for interface in ("ImageData", "ImageBitmap", "ImageBitmapRenderingContext", "OffscreenCanvas"):
            expect(interface, f"idlInterface({interface},".encode(), canvas)
        expect("bitmap factory", b"idlOperation(globalThis, 'createImageBitmap',", canvas)
        expect("HTML canvas export", b"idlMethod(P,'HTMLCanvasElement','toDataURL',", canvas)
        expect("host canvas encoder", b"\x06images\x0bencode_rgba", canvas)
        if canvas and not builtin_images:
            for marker in (b"png-0.18", b"jpeg/encoder", b"image-webp-"):
                expect("built-in canvas encoder", marker, False)
    # Probe decoder-specific paths only.
    builtin = images and builtin_images
    expect("bitmap decoder", b"image_decoders/src/skia_image_decoder.rs", builtin)
    # Both providers use the same icon directory selection and AVIF signature parser.
    expect("ICO directory", b"ICO image overlaps directory", images)
    expect("built-in ICO pixels", b"ICO decoded frame dimensions differ from directory", builtin)
    expect("PNG decoder", b"/src/decoder/unfiltering_buffer.rs", builtin)
    expect("GIF decoder", b"/src/codecs/gif.rs", builtin)
    expect("WebP decoder", b"/src/codecs/webp/decoder.rs", builtin)
    # WebImageProvider also reads JPEG headers for orientation and supported
    # sizes. Only the built-in decoder reconstructs minimum coded units.
    expect("JPEG headers", b"zune-jpeg/src/headers.rs", images)
    expect("JPEG pixel decoder", b"zune-jpeg/src/mcu.rs", builtin)
    expect("host image decoder", b"\x06images\x09copy_rgba", images and not builtin)
    expect("built-in AVIF decoder", b"container and decoded alpha presence disagree", builtin)
    expect("shared AV1 decoder", b"rav1d/src", builtin)
    expect("EXR codec", b"/exr-", False)
    expect("TIFF codec", b"/tiff-", False)
    print(
        f"{name}: runtime={runtime}, DedicatedWorker={worker}, guest WebAssembly={guest_wasm}, "
        f"Web Crypto backend={crypto}, HTML media={html_media}, media={media}, images={images}"
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("full", type=Path)
    parser.add_argument("minimal", type=Path)
    parser.add_argument("--standard", type=Path, help="default Web SDK with guest services omitted")
    parser.add_argument("--no-guest-wasm", type=Path, help="full Web features without a Wasm provider")
    parser.add_argument("--minimal-with-guest-wasm", type=Path, help="core Web APIs with a Wasm provider")
    parser.add_argument("--no-web-crypto", type=Path, help="full Web features without a crypto provider")
    parser.add_argument("--minimal-with-web-crypto", type=Path, help="core Web APIs with a crypto provider")
    parser.add_argument("--no-media", type=Path, help="full Web features without a media provider")
    parser.add_argument("--minimal-audio-only", type=Path, help="core Web APIs with audio playback")
    parser.add_argument("--minimal-video-only", type=Path, help="core Web APIs with video playback")
    parser.add_argument("--no-images", type=Path, help="full Web features without bitmap decoders")
    parser.add_argument("--minimal-with-images", type=Path, help="core Web APIs with bitmap decoders")
    parser.add_argument("--minimal-builtin-avif", type=Path, help="core Web APIs with built-in AVIF")
    parser.add_argument("--minimal-with-svg-dom", type=Path, help="core Web APIs plus SVG DOM")
    parser.add_argument("--minimal-no-svg", type=Path, help="core build without SVG rendering or DOM")
    parser.add_argument("--minimal-no-script", type=Path, help="core preset without a JS runtime")
    parser.add_argument("--minimal-host-script", type=Path, help="core preset using the browser VM")
    args = parser.parse_args()
    full = args.full.read_bytes()
    if args.standard:
        standard = args.standard.read_bytes()
        check(standard, "standard", canvas=True, worker=False, svg_dom=True, guest_wasm=False, crypto=False, media="full", images=True)
        for marker in (b"indexed_db/src/", b"webapi_webaudio/src/", b"WebGLRenderingContext", b"webapi_webgpu/src/"):
            assert marker in full and marker not in standard, marker
    # The full build is the positive control for host providers.
    check(full, "full", canvas=True, worker=True, svg_dom=True, guest_wasm=True, crypto=True, media="full", images=True)
    check(args.minimal.read_bytes(), "minimal", canvas=False, worker=False, guest_wasm=False, crypto=False, media="none", images=False)
    if args.no_guest_wasm:
        check(args.no_guest_wasm.read_bytes(), "no-guest-wasm", worker=True, svg_dom=True, guest_wasm=False, crypto=True, media="full", images=True)
    if args.minimal_with_guest_wasm:
        check(args.minimal_with_guest_wasm.read_bytes(), "minimal-with-guest-wasm", worker=False, guest_wasm=True, crypto=False, media="none", images=False)
    if args.no_web_crypto:
        check(args.no_web_crypto.read_bytes(), "no-web-crypto", worker=True, svg_dom=True, guest_wasm=True, crypto=False, media="full", images=True)
    if args.minimal_with_web_crypto:
        check(args.minimal_with_web_crypto.read_bytes(), "minimal-with-web-crypto", worker=False, guest_wasm=False, crypto=True, media="none", images=False)
    if args.no_media:
        check(args.no_media.read_bytes(), "no-media", worker=True, svg_dom=True, guest_wasm=True, crypto=True, media="none", images=True)
    for mode, path in [("audio", args.minimal_audio_only), ("video", args.minimal_video_only)]:
        if path:
            check(path.read_bytes(), f"minimal-{mode}-only", worker=False, guest_wasm=False, crypto=False, media=mode, images=False)
    if args.no_images:
        check(args.no_images.read_bytes(), "no-images", worker=True, svg_dom=True, guest_wasm=True, crypto=True, media="full", images=False)
    if args.minimal_with_images:
        check(
            args.minimal_with_images.read_bytes(), "minimal-with-images",
            worker=False, guest_wasm=False, crypto=False, media="none", images=True,
        )
    if args.minimal_builtin_avif:
        check(
            args.minimal_builtin_avif.read_bytes(), "minimal-builtin-avif", builtin_images=True,
            worker=False, guest_wasm=False, crypto=False, media="none", images=True,
        )
    for name, path, enabled in [
        ("minimal-with-svg-dom", args.minimal_with_svg_dom, True),
        ("minimal-no-svg", args.minimal_no_svg, False),
    ]:
        if path:
            check(
                path.read_bytes(), name, worker=False, guest_wasm=False, crypto=False,
                media="none", images=False, svg=enabled, svg_dom=enabled,
            )
    if args.minimal_no_script:
        check(
            args.minimal_no_script.read_bytes(), "minimal-no-script",
            worker=False, guest_wasm=False, crypto=False, media="none", images=False, runtime="none",
        )
    if args.minimal_host_script:
        check(
            args.minimal_host_script.read_bytes(), "minimal-host-script",
            worker=False, guest_wasm=False, crypto=False, media="none", images=False, runtime="host",
        )
