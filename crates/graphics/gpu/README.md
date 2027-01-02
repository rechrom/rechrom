# GPU engines

The GPU engines are side engines (AGENTS.md 1.4) that give canvas contexts
their GPU-backed state. `webapi` binds them to script; the canvas host
presents what they publish.

```text
webapi (bindings, IDL projection)
  -> webgl       Blink modules/webgl: WebGLRenderingContextBase state,
                 object tables, validation, error state, canvas context factory
       -> gpu_webgl   gpu/command_buffer/client GLES2Interface boundary
                      (WebGlGpuContext) and its platform backends (CGL on macOS)
  -> webgpu      reserved: Blink modules/webgpu over the Dawn wire client
```

## Ownership

- GPU engines own context state, validation and backend selection. Each
  context's object tables, bound state and error queue live in its engine;
  the backend (`gpu_webgl`) executes commands on a real graphics context and
  owns no WebGL validation.
- No JavaScript or IDL. Script values, dictionaries and exceptions are
  `webapi`'s; the engines take plain typed arguments and return plain values.
- Frames and shared images leave as values (today `canvas_resource::CanvasPixelSnapshot`
  readback through `canvas_element::CanvasRenderingContext`), never as live backend
  handles reached from Paint, Compositor or Renderer.
- Dependencies point down: `webgl` names `gpu_webgl` and the context contracts
  (`canvas_element`). `gpu_webgl` names only `canvas_resource`. Neither package names
  `webapi`, DOM, Layout, Paint or the compositor. The crate ladder
  (`tools/crate_ladder/tests/ladder.rs`, engine `gpu` and
  `canvas_and_gpu_name_no_script`) enforces it.
- Platform backends follow Chromium's platform split and are selected with
  `cfg(target_os)` inside the backend package.
