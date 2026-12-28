# Browser in browser

This example loads the [Web package](../../apps/rechrom_web) in a full-window
canvas. The outer page owns the canvas and startup status. The address bar,
tabs and `welcome.html` document are rendered by Rechrom.

The default build uses the outer worker's `Intl` services and Binaryen's
`wasm-opt -Oz`. Pass `--no-intl` for basic Unicode and JavaScript support
without ECMA-402, or `--full-intl` for bundled ICU4X services. Both options
remove the host Intl imports and omit `intl.js`. Follow the
[Web build instructions](../../apps/rechrom_web/README.md#build) to install
Binaryen, or pass `--compact` to the build script to skip that step.
Run these commands from the repository root.

```sh
rustup target add wasm32-wasip1-threads
bash examples/browser-in-browser/build.sh
python3 examples/browser-in-browser/serve.py
```

Open [localhost](http://127.0.0.1:8080/). Use the supplied server for the
cross-origin isolation headers required by WebAssembly threads. A different
port can be selected with `--port`.

Click **Run JavaScript** inside the inner page. Each click updates the button
and document title in QuickJS. Try scrolling and resizing the canvas. Only
credential-free same-origin GET requests are supported in this example.
