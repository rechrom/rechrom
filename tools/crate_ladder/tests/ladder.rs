//! Crate ladder (AGENTS.md 1.7).
//!
//! Every workspace crate has one tier. Value roots may be named by anyone
//! and name only roots; an engine package names roots, its own engine's
//! packages (internal packages never name their own facade) and the
//! facades its contract lists in `uses`. Pipeline engines list only their
//! direct upstream stage; requests further away travel through the
//! neighbour's channel (the Proxy queue or the input queue). Assembly
//! crates wire everything together. Only normal and build dependencies
//! count: tests may name whatever they drive.
//!
//! `ALLOWED` lists the known exceptions, each with its Chromium citation.
//! A forbidden edge outside it fails, and so does an allowance whose edge
//! no longer exists.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Root {
    /// Base types and services every crate may name (`foundation`,
    /// tracing, Skia, executors).
    Base,
    /// Blink platform / Chromium components services below the document
    /// engines (fonts, image decode).
    Platform,
    /// cc, viz and document value roots: values and pure algorithms named
    /// by more than one engine.
    Value,
}

const ROOTS: &[(&str, Root)] = &[
    ("base_containers", Root::Base),
    ("foundation", Root::Base),
    ("web_capabilities", Root::Base),
    // Blink platform/weborigin and its network / CSP values (crates/base/weborigin).
    ("weborigin", Root::Value),
    // CSS and ComputedStyle values more than one engine names (crates/base/style_values).
    ("style_values", Root::Value),
    ("display_values", Root::Value),
    // core/dom, core/html and core/editing values (crates/base/dom_values).
    ("dom_values", Root::Value),
    // ui/gfx values (crates/base/gfx): geometry, transform facets,
    // colour spaces, SkColor4f. cc, Viz and the renderer all name them
    // (components/viz and cc depend on //ui/gfx).
    ("gfx", Root::Base),
    ("browser_tracing", Root::Base),
    ("trace_event", Root::Base),
    ("memory_allocator", Root::Base),
    ("discardable_memory", Root::Base),
    ("executor", Root::Base),
    ("skia", Root::Base),
    ("icu_bidi", Root::Base),
    ("text_codec", Root::Base),
    ("icu_text", Root::Base),
    ("icu_break", Root::Base),
    ("icu", Root::Base),
    ("xml", Root::Base),
    // The checksummed append-only record log under the profile's on-disk
    // stores (crates/base/record_log): the IndexedDB backing store and the
    // persistent cookie store keep LevelDB's log format over it.
    ("record_log", Root::Base),
    // HTTP exchange, peer checks and duplex streams are kernel contracts.
    ("network_transport", Root::Base),
    // Chromium third_party/liburlpattern (crates/base/liburlpattern): the
    // pattern parser and regular-expression generator under core/url_pattern
    // (webapi_fetch's URLPattern). It names no workspace crate.
    ("liburlpattern", Root::Base),
    // third_party/blink/renderer/platform/{fonts,image-decoders,graphics}
    // sit below core; their Rust packages are services every document
    // engine and value root may name.
    ("font_contracts", Root::Platform),
    ("font_engine", Root::Platform),
    // third_party/blink/renderer/platform/text: break iterators, bidi,
    // character properties, hyphenation, LayoutLocale. platform/fonts
    // depends on it, so it is a platform root (a Platform root may not
    // name a Value root).
    ("text_properties", Root::Platform),
    ("text_break", Root::Platform),
    ("image_codec", Root::Platform),
    ("image_decoders", Root::Platform),
    ("avif_decoder", Root::Platform),
    ("image_values", Root::Base),
    ("image_resource", Root::Platform),
    ("web_font_base", Root::Platform),
    ("web_font", Root::Platform),
    // Canvas values Paint, cc and Viz name (crates/graphics/canvas/README.md): the
    // frame resource / pixel snapshot and the child-record read lease.
    ("canvas_resource", Root::Platform),
    ("canvas_record", Root::Platform),
    // Document value roots.
    ("layout_geometry", Root::Value),
    ("layout_style", Root::Value),
    ("paint_input_types", Root::Value),
    ("layout_style_paint", Root::Value),
    // Blink platform/graphics/paint (PaintController, DisplayItem, PaintChunk,
    // PaintArtifact, property trees, GeometryMapper): named by Paint and the
    // cc side.
    ("paint_artifact", Root::Value),
    // Style-dependent shape builders over paint_artifact geometry (BasicShape
    // and border-shape paths, ContouredBorderGeometry, path hit-test
    // factories), named by Paint, paint_skia and Interaction.
    ("paint_shape", Root::Value),
    ("paint_skia", Root::Value),
    // Blink platform/graphics/compositing's drawing half of
    // PaintChunksToCcLayer (ConversionContext, paint_chunks_to_cc_layer.cc:
    // 41-1247), ChunkToLayerMapper and the live property node handles it runs
    // on: PaintArtifact::GetPaintRecord (Paint) and ConvertInto (Layerize)
    // both call it, so it sits below both and names only value roots.
    ("paint_chunk_conversion", Root::Value),
    ("css_parser", Root::Value),
    ("navigation_values", Root::Value),
    ("navigation_history", Root::Value),
    ("fileapi", Root::Value),
    ("intersection_observer", Root::Value),
    ("resize_observer", Root::Value),
    // IndexedDB's shared values and browser-side backend boundary
    // (crates/script/webapi/indexed_db): the webapi_indexeddb bindings and
    // the embedding that provides the backend name it.
    ("indexed_db", Root::Value),
    // Web Storage's shared areas (crates/script/webapi/dom_storage,
    // components/services/storage/dom_storage): the webapi_window bindings
    // and the embedding that owns the namespaces name it.
    ("dom_storage", Root::Value),
    // components/webcrypto (crates/script/webapi/webcrypto): the Web Crypto
    // backend under SubtleCrypto; the bindings runtime names it.
    ("webcrypto", Root::Value),
    // cc shared roots (crates/compositor/README.md).
    ("scroll_snap", Root::Value),
    ("scroll_animation", Root::Value),
    ("compositor_tree", Root::Value),
    ("compositor_values", Root::Value),
    ("compositor_animation", Root::Value),
    ("cc_paint", Root::Value),
    // cc playback values and the shared, implementation-free raster API.
    ("cc_raster", Root::Value),
    ("raster_contracts", Root::Value),
    // cc/base (MathUtil, Region): the one cc package Viz and the renderer
    // name, as components/viz/service/BUILD.gn depends on //cc/base.
    ("cc_base", Root::Value),
    // components/viz/common: the CompositorFrame values cc fills and Viz and
    // the renderer read (crates/viz/viz_common).
    ("viz_common", Root::Value),
];

struct Engine {
    name: &'static str,
    /// True for the pipeline stages, in order; their `uses` may hold only
    /// the previous stage's facades (plus side engines).
    pipeline: bool,
    facades: &'static [&'static str],
    internals: &'static [&'static str],
    /// Facades of other engines this engine's contract names.
    uses: &'static [&'static str],
}

const ENGINES: &[Engine] = &[
    // Pipeline (AGENTS.md 1.1), in order.
    Engine {
        name: "DOM",
        pipeline: true,
        // Style and the native tree meet at style_contracts.
        // LayoutObject::GetNode still uses the native tree.
        facades: &["dom", "dom_node", "cssom", "style_contracts"],
        internals: &[],
        // HTMLCanvasElement owns its rendering context (core/html/canvas).
        uses: &["canvas_element"],
    },
    Engine {
        name: "Style",
        pipeline: true,
        facades: &["style"],
        internals: &[
            "style_model",
            "style_parser",
            "style_computed_declaration",
            "style_sheets",
            "user_agent_sheets",
            "sheet_sources",
            "active_sheets",
            "rule_sync",
            "sheet_update",
            "style_invalidation",
            "invalidator",
            "traversal",
            "rule_changes",
            "recalc",
            "style_variables",
            "container_selection",
            "container_evaluation",
            "container_query",
            "selector_core",
            "easy_selector",
            "selector_checking",
            "matching",
            "style_computed",
            "appearance",
            "adjuster",
            "style_builder",
            "substitution",
            "interpolation",
            "cascade",
            "resolver",
        ],
        // StyleResolver::ApplyAnimatedStyle -> CSSAnimations::CalculateAnimationUpdate
        // (core/animation/css/css_animations.cc): Style computes each element's
        // animation update at recalc.
        uses: &["style_contracts", "cssom", "css_animation_update"],
    },
    Engine {
        name: "Layout",
        pipeline: true,
        facades: &["layout"],
        internals: &[
            "layout_base",
            "intersection_geometry",
            "pointer_queries",
            "selection_queries",
            "scroll_queries",
            "scroll_markers",
            "scroll_timelines",
            "layout_paint",
            "paint_publication",
            "retained_paint",
            "scroll_properties",
            "block_layout",
            "block_flow",
            "inline_layout",
            "inline_formatting",
            "line_layout",
            "inline_runs",
            "flex_layout",
            "grid_layout",
            "grid_lanes_layout",
            "grid_tracks",
            "mathml_layout",
            "table_layout",
            "table_row",
            "table_section",
            "multicol_layout",
            "column_content",
            "paged_layout",
            "page_container",
            "page_area",
            "fragment_repeater",
            "float_placement",
            "shape_outside",
            "out_of_flow",
            "simplified_oof",
            "replaced_layout",
            "layout_algo_svg",
            "layout_algo_svg_text",
            "layout_algo_svg_text_attributes",
            "form_controls",
            "fieldset_layout",
            "list_markers",
        ],
        // Style hands Layout the shared ComputedStyle owner through the
        // `layout_style` root; Layout names no Style package.
        uses: &["style"],
    },
    Engine {
        name: "Paint",
        pipeline: true,
        facades: &["paint"],
        internals: &[
            "prepaint",
            "prepaint_data",
            "paint_properties",
            "culling",
            "invalidation",
            "invalidation_data",
            "object_invalidation",
            "box_invalidation",
            "cell_invalidation",
            "paint_walk",
            "paint_painter_base",
            "paint_painter_box",
            "paint_painter_inline",
            "paint_painter_text",
            "paint_painter_table",
            "paint_painter_svg",
            "paint_painter_forms",
            "paint_painter_replaced",
            "paint_painter_mathml",
        ],
        // HTMLCanvasPainter paints the canvas frame (core/paint/html_canvas_painter.cc).
        uses: &["layout", "canvas"],
    },
    Engine {
        name: "Layerize",
        pipeline: true,
        facades: &["layerize"],
        // Lowest first (LAYERIZE_INTERNALS): the main cc layer tree with
        // LayerTreeHost and CommitState, the boundary-6 commit vocabulary over
        // it, the main host, paint services and Blink compositing.
        internals: LAYERIZE_INTERNALS,
        // PaintArtifactCompositor publishes canvas child records
        // (platform/graphics/compositing/paint_artifact_compositor.cc).
        uses: &["paint", "canvas"],
    },
    Engine {
        name: "Compositor",
        pipeline: true,
        facades: &["compositor"],
        internals: &[
            "compositor_trees",
            "compositor_layers",
            "compositor_tile",
            "compositor_raster",
            "compositor_draw",
            "compositor_resource",
            "compositor_scheduler",
            "compositor_input",
        ],
        // Upstream is Layerize, reached only through its `layerize_commit`
        // package (the cited ALLOWED edges; guard: layerize_boundary.rs).
        uses: &["layerize"],
    },
    Engine {
        name: "Viz",
        pipeline: true,
        facades: &["viz"],
        internals: &[
            "surface_data", "display_damage", "surface_store",
            "frame_resolution", "aggregator", "display_scheduler",
        ],
        // Frames arrive as moved viz_common values; Viz names no cc package
        // (components/viz/service depends on components/viz/common).
        uses: &[],
    },
    Engine {
        name: "Renderer",
        pipeline: true,
        // Only the software branch uses raster. The display assembles it
        // with the renderer through render_contracts (AGENTS.md 1.3).
        facades: &["renderer", "software_renderer"],
        internals: &[
            "render_contracts", "occlusion", "direct_renderer", "render_pass_planning",
            "quad_order", "software_contracts", "picture_playback", "pass_filters", "video_sampling",
        ],
        // Raster replays pictures and maps host video leases.
        uses: &["viz", "raster"],
    },
    // The main compositor coordinates Layerize on the document sequence.
    // Snapshot submission also uses the borrowed renderer target. It never
    // links the impl facade or its internal packages.
    Engine {
        name: "MainCompositor",
        pipeline: false,
        facades: &[MAIN_COMPOSITOR],
        internals: &[],
        uses: &["layerize", "paint", "canvas", "raster", "renderer", "software_renderer"],
    },
    // Side engines (AGENTS.md 1.4) with the facades their contract names.
    Engine {
        name: "event_loop",
        pipeline: false,
        facades: &["event_loop"],
        internals: &["task_queue"],
        uses: &[],
    },
    Engine {
        name: "Loader",
        pipeline: false,
        // Fragment and SVG parsing are public even for standalone callers.
        facades: &["loader", "html_parser"],
        internals: &[
            "parser_contracts", "document_parser", "dom_parser", "html",
            "tokenizer", "html_tokens", "html_input", "html_scanner", "xml_parser",
            "cookies", "filename",
            "frame_contracts", "frame", "loader_contracts", "load_loop",
            "document_loader", "document_state",
            "resources", "resource_load", "document_fetch", "fetcher", "url_loader",
            "data_url", "file_url", "cors", "http_client", "http_exchange",
            "xhr_contracts", "xhr", "transport", "websocket",
            "native_websocket", "decode_contracts", "decoder", "bitmap", "document_images",
        ],
        uses: &["dom"],
    },
    Engine {
        name: "interaction",
        pipeline: false,
        facades: &["interaction"],
        internals: &[
            "interaction_input",
            "interaction_gesture_detection",
            "interaction_hit_testing_core",
            "interaction_fragment_hit_testing",
            "interaction_hit_test_traversal",
            "interaction_touch_adjustment",
            "interaction_hit_testing",
            "interaction_event_dispatch",
            "interaction_event_timing",
            "interaction_editing_core",
            "interaction_caret",
            "frame_caret",
            "drag_caret",
            "selection_paint",
            "dom_selection",
            "pointer_selection",
            "pointer_selection_commit",
            "pointer_selection_frame",
            "pointer_selection_range",
            "selection_focus",
            "selection_geometry",
            "selection_handles",
            "selection_modifier",
            "line_navigation",
            "sentence_navigation",
            "word_navigation",
            "selection_mutation",
            "text_control_selection",
            "interaction_selection",
            "clipboard_commands",
            "delete_commands",
            "history_commands",
            "history_replay",
            "typing_commands",
            "format_commands",
            "fragment_commands",
            "block_formatting",
            "list_commands",
            "move_commands",
            "selection_commands",
            "style_commands",
            "editor_commands",
            "drag_editing",
            "control_insertion",
            "selection_deletion",
            "apply_style",
            "markup_export",
            "markup_import",
            "paragraph_move",
            "whitespace_rebalance",
            "paragraph_break",
            "text_insertion",
            "typing_deletion",
            "interaction_typing",
            "fragment_preparation",
            "smart_replace",
            "nbsp_normalization",
            "fragment_insertion",
            "selection_replacement",
            "input_method",
            "composition_markers",
            "editor_keyboard",
            "key_bindings",
            "character_input",
            "text_input",
            "text_entry",
            "text_newline",
            "text_paste",
            "text_input_info",
            "interaction_editing",
            "interaction_focus_controller",
            "interaction_focus",
            "form_data",
            "form_history",
            "input_values",
            "navigation_request",
            "anchor",
            "picker",
            "file_picker",
            "color_picker",
            "range_input",
            "keyboard_default",
            "spin_button",
            "temporal_input",
            "form_reset",
            "activation",
            "keyboard_activation",
            "radio_navigation",
            "checkable_activation",
            "label_activation",
            "summary_activation",
            "interaction_form_submission",
            "interaction_form_validation",
            "close_watcher",
            "details_toggle",
            "dialog",
            "interest",
            "menu_triangle",
            "popover",
            "popover_invoker",
            "popup_context",
            "popup",
            "select_control",
            "select_popup",
            "menu_list_selection",
            "list_box_selection",
            "option_selection",
            "interaction_type_ahead",
            "interaction_validation_message",
            "interaction_default",
            "interaction_scrolling",
            "interaction_output",
            "interaction_query",
            "interaction_autoscroll",
            "interaction_cursor",
            "interaction_drag",
            "interaction_drag_source",
            "interaction_gesture_input",
            "interaction_hover",
            "interaction_keyboard_input",
            "interaction_mouse_input",
            "interaction_pointer_input",
            "interaction_wheel_input",
            "interaction_input_frame",
            "interaction_scroll_controls",
            "interaction_event_handling",
        ],
        // Hit testing walks the live fragments and PaintLayers (Layout), and
        // reads PrePaint's committed FragmentData / ObjectPaintProperties
        // through PaintLayerQueries, ClipPathClipper::HitTest and the
        // PaintLayer classification: core/paint/paint_layer.cc HitTestLayer,
        // core/paint/clip_path_clipper.cc. Paint values come from paint_artifact
        // and paint_shape.
        // Style: the borrowed StyleQuery read view and editing style values
        // (core/editing reads ComputedStyle and EditingStyle directly, as
        // core/editing/editing_style.cc); never Style's Update door.
        uses: &["dom", "cssom", "style", "layout", "paint"],
    },
    Engine {
        name: "javascript",
        pipeline: false,
        facades: &["javascript"],
        // wasm_engine: V8 src/wasm's engine half (module, instance, memory,
        // table, global objects) over wasmi; the JS API is javascript's.
        internals: &["quickjs", "quickjs_tools", "wasm_engine"],
        uses: &[],
    },
    Engine {
        name: "webapi",
        pipeline: false,
        facades: &["webapi"],
        // No `layout` or `paint`: geometry and scroll requests cross the
        // Page's DOMBindingsHost door as foundation values, and platform
        // Path services come from the paint_skia value root.
        //
        // crates/script/webapi/README.md. `webapi_bindings` (Blink bindings/core/v8
        // helpers) names no engine besides `javascript`
        // (`webapi_bindings_names_no_engine`). Area packages (Blink module
        // slices: `webapi_window` is core/frame, `webapi_events` core/dom/events
        // + core/events, `webapi_fetch` core/fetch + core/xmlhttprequest +
        // AbortSignal + the Navigation API + Trusted Types, `webapi_dom`
        // core/dom, `webapi_html` core/html, `webapi_css` core/css, `webapi_canvas` core/html/canvas + modules/canvas over
        // `canvas`, `webapi_webgl` modules/webgl over `webgl`, and
        // `webapi_webgpu` modules/webgpu's NotSupported GPU) name the bindings
        // runtime, roots and the upstream engines below, never the facade or
        // another area (`webapi_areas_never_name_areas`).
        // `webidl_codegen` (Blink bindings/scripts/bind_gen) is the area
        // crates' build-dependency: it generates their WebIDL traits,
        // dispatch and registration entries and names no crate.
        internals: &[
            "webapi_bindings",
            "webidl_codegen",
            "webapi_window",
            "webapi_events",
            "webapi_fetch",
            "webapi_dom",
            "webapi_canvas",
            "webapi_webgl",
            "webapi_webgpu",
            "webapi_html",
            "webapi_css",
            // Blink core/animation's Web Animations API over the
            // `animation` engine (group 9c).
            "webapi_animation",
            // Blink modules/indexeddb over the indexed_db root's backend.
            "webapi_indexeddb",
            // Blink modules/webaudio's bindings over the `webaudio` engine.
            "webapi_webaudio",
        ],
        uses: &[
            "dom",
            "cssom",
            "style",
            "interaction",
            "javascript",
            // XMLHttpRequest transport and fetch values through the Loader facade
            // (`loader::fetch`, `loader::network`).
            "loader",
            // WebGL context state and validation (crates/graphics/gpu/README.md):
            // Blink modules/webgl, below the `webapi_webgl` bindings.
            "webgl",
            // HTMLCanvasElement context ownership, below the
            // `webapi_canvas` bindings (the facade still names it for
            // SnapshotCanvasPaintResources).
            "canvas",
            // The Document's script animations (Blink core/animation's
            // timing model), below the `webapi_animation` bindings.
            "animation",
            // Blink modules/webaudio's contexts, render graph and DSP
            // (crates/media/webaudio), below the `webapi_webaudio` bindings;
            // the facade names it for the Window's audio output devices.
            "webaudio",
            // Chromium media/ playback (WebMediaPlayerImpl, the pipeline and
            // its renderers; crates/media/media), below the `webapi_html`
            // HTMLMediaElement algorithms.
            "media",
        ],
    },
    // Web Audio (crates/media/webaudio): Blink modules/webaudio and
    // platform/audio as a script-free side engine. Its render thread pulls
    // the graph per render quantum; output devices are the embedder's
    // (`platform::AudioDeviceFactory`). It names no other engine and no
    // script crate.
    Engine {
        name: "webaudio",
        pipeline: false,
        facades: &["webaudio"],
        internals: &[],
        uses: &[],
    },
    // Media (crates/media/media): Chromium media/ playback and Blink
    // platform/media's WebMediaPlayerImpl as a script-free side engine: the
    // pipeline on its own media thread, the demuxer over the progressively
    // fetched data source, AudioRendererImpl and the AudioClock. It plays
    // through the platform audio half of Web Audio (the output devices and
    // decoders of blink/renderer/platform/audio, beside which platform/media
    // sits) and names no script crate.
    Engine {
        name: "media",
        pipeline: false,
        facades: &["media"],
        internals: &[],
        uses: &["webaudio"],
    },
    // GPU engines (crates/graphics/gpu/README.md): Blink modules/webgl and
    // modules/webgpu context state and validation over the GLES2 command
    // buffer client (`gpu_webgl`) and, later, the Dawn wire client. They
    // name only platform roots (canvas values); no JS/IDL.
    Engine {
        name: "gpu",
        pipeline: false,
        facades: &["webgl", "webgpu"],
        internals: &["gpu_webgl"],
        // WebGLRenderingContextBase is a CanvasRenderingContext
        // (modules/webgl/webgl_rendering_context_base.h).
        uses: &["canvas_element"],
    },
    Engine {
        name: "document_image",
        pipeline: false,
        facades: &["document_image"],
        internals: &[],
        // SVGImage::ServiceAnimations (svg_image.cc:733-773) services the
        // isolated document's animations before its style and layout update.
        uses: &["dom", "animation", "html_parser", "style", "layout", "paint"],
    },
    Engine {
        name: "raster",
        pipeline: false,
        facades: &["raster"],
        internals: &[
            "image_scaler", "paint_replay", "ui_surface",
            "raster_source", "opaque_raster", "display_list", "paint_canvas",
            "drag_replay", "link_drag", "record_drag", "image_drag",
        ],
        // Canvas2D playback and canvas snapshot images replay the canvas
        // engine's records and frames.
        uses: &["canvas"],
    },
    // Typed Style output shared with animation_data. The producer
    // never needs a timeline, playback state or compositor planner.
    Engine {
        name: "css_animation_update",
        pipeline: false,
        facades: &["css_animation_update"],
        internals: &[],
        uses: &["cssom"],
    },
    Engine {
        name: "animation",
        pipeline: false,
        facades: &["animation"],
        internals: &[
            "animation_data", "document_timeline", "web_animations", "css_animations",
            "playback", "transitions", "compositor_planning",
        ],
        uses: &["cssom", "css_animation_update"],
    },
    // DOM and context implementations use the element owner and its
    // contracts. The element cannot depend on a concrete context.
    Engine {
        name: "canvas_element",
        pipeline: false,
        facades: &["canvas_element"],
        internals: &[],
        uses: &[],
    },
    Engine {
        name: "canvas",
        pipeline: false,
        facades: &["canvas"],
        internals: &["canvas_2d"],
        uses: &["canvas_element"],
    },
];

/// Assembly: the Page, the embedding and the navigation/parser glue.
const ASSEMBLY: &[&str] = &[
    "browser",
    "url_formatter",
    "rechrom_app",
    "browser_app",
    "browser_profile",
    "browser_window",
    "browser_ui",
    "browser_devtools",
    "window_compositor",
    "browser_renderer",
    "web_contents",
    "rechrom_ios",
    "rechrom_android",
    "rechrom_web",
    "devtools_backend",
    "browser_inspection",
    "devtools_client",
    // Shared host contracts, provider selection and native implementations.
    "platform",
    "platform_system",
    "platform_http",
    "platform_desktop",
    "platform_linux",
    "platform_macos",
    "platform_ios",
    "platform_android",
    "platform_web",
    "platform_windows",
    "document",
    "document_engines",
    "document_contracts",
    "document_animation",
    "animation_events",
    "document_fragments",
    "document_mutations",
    "document_scroll",
    "scroll_events",
    // Document-side ResourceClients (LinkStyle, ImageLoader, FontFace,
    // ModuleScriptLoader): they parse CSS, admit fonts and images into the
    // Layout resource catalog and compile modules, over the Loader's
    // request side.
    "document_resources",
    // The `loader::ScriptHost` implementation: HTMLParserScriptRunner,
    // ScriptRunner and the parser's resource host compile and run scripts
    // (`javascript`, `webapi`) and parse style sheets (`style`) for the
    // Loader's parser pipeline.
    "script_runner",
    "open",
    "crate_ladder",
];

/// Known exceptions: (from, to, citation). Do not add entries without a
/// Chromium citation; remove an entry in the commit that removes its edge.
const ALLOWED: &[(&str, &str, &str)] = &[
    // DOM hosts Blink's LayoutTreeBuilder through the boundary-3 attach
    // transaction: core/dom/layout_tree_builder.cc creates LayoutObjects
    // (LayoutObject::CreateObject) while the DOM walks its tree.
    ("dom", "layout", "third_party/blink/renderer/core/dom/layout_tree_builder.cc"),
    // FontFace parses its descriptors with the CSS parser:
    // core/css/font_face.cc FontFace::Create -> AtRuleDescriptorParser.
    ("style_contracts", "style_parser", "third_party/blink/renderer/core/css/css_parser_context.h"),
    ("dom_node", "style_parser", "third_party/blink/renderer/core/css/font_face.cc"),
    // A LayoutObject reaches the DOM Node it stands for
    // (LayoutObject::GetNode, core/layout/layout_object.h) and reads the
    // node-owned facts declared with it (DisplayLockContext lock state,
    // HTMLVideoElement and media UA child identity, editing node facts).
    // `dom_node` is the node tree below Layout; LayoutTreeBuilder stays in
    // `dom` above it.
    ("layout_base", "dom_node", "third_party/blink/renderer/core/layout/layout_object.h GetNode"),
    // OutOfFlowData (position-try fallback state) is Element rare data in
    // core/css/out_of_flow_data.h holding the last successful try set
    // (`Member<const CSSPropertyValueSet>`, out_of_flow_data.h:97,121); Layout
    // writes it during out-of-flow layout
    // (core/layout/out_of_flow_layout_part.cc:214-229 passes the try set).
    // This is layout_base's only cssom edge, and Layout's only remaining
    // CSS-side dependency: the colour parser moved to its callers (DOM /
    // WebAPI name css_parser directly), canvas values come through
    // paint_input_types and Skia path geometry through paint_skia.
    ("layout_base", "cssom", "third_party/blink/renderer/core/css/out_of_flow_data.h"),
    // The impl side reads the commit vocabulary directly: ProxyImpl receives
    // the moved CommitState and LayerTreeHostImpl::FinishCommit reads the main
    // layers inside the protected sequence (cc/trees/proxy_impl.cc
    // NotifyReadyToCommitOnImpl, cc/trees/tree_synchronizer.cc
    // PushLayerProperties). It names no other Layerize package (guard:
    // layerize_three_doors, crates/layerize/layerize/tests/layerize_boundary.rs).
    ("compositor", "layerize_commit", "cc/trees/proxy_impl.cc, cc/trees/tree_synchronizer.cc"),
    // LayerTreeHostImpl, LayerTreeImpl and TreeSynchronizer, which read that
    // vocabulary, live in `compositor_trees` below the facade
    // (cc/trees/layer_tree_host_impl.cc FinishCommit,
    // cc/trees/tree_synchronizer.cc PushLayerProperties).
    ("compositor_trees", "layerize_commit", "cc/trees/layer_tree_host_impl.cc, cc/trees/tree_synchronizer.cc"),
    // The impl LayerImpl classes are the push targets main layers push into
    // during that commit (cc/layers/layer.cc PushPropertiesTo,
    // cc/layers/picture_layer.cc PushPropertiesTo, cc/layers/layer_impl.h),
    // and live in `compositor_layers` below `compositor_trees`.
    ("compositor_layers", "layerize_commit", "cc/layers/layer.cc, cc/layers/picture_layer.cc"),
    // InputHandler reads the cc ScrollTree / ScrollNode and LayerTreeSettings
    // of that vocabulary through CompositorDelegateForInput
    // (cc/input/compositor_input_interfaces.h:134,194, cc/input/input_handler.cc
    // GetScrollTree), and the elasticity helper mutates the scroll and
    // transform trees (cc/input/scroll_elasticity_helper.cc:200-253).
    ("compositor_input", "layerize_commit", "cc/input/compositor_input_interfaces.h, cc/input/scroll_elasticity_helper.cc"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tier {
    Root(Root),
    Facade(usize),
    Internal(usize),
    Assembly,
}

fn tiers() -> BTreeMap<&'static str, Tier> {
    let mut map = BTreeMap::new();
    let mut insert = |name: &'static str, tier| {
        assert!(map.insert(name, tier).is_none(), "{name} has two tiers");
    };
    for &(name, root) in ROOTS {
        insert(name, Tier::Root(root));
    }
    for (index, engine) in ENGINES.iter().enumerate() {
        for &name in engine.facades {
            insert(name, Tier::Facade(index));
        }
        for &name in engine.internals {
            insert(name, Tier::Internal(index));
        }
    }
    for &name in ASSEMBLY {
        insert(name, Tier::Assembly);
    }
    map
}

fn engine_of(name: &str) -> Option<usize> {
    ENGINES
        .iter()
        .position(|engine| engine.facades.contains(&name) || engine.internals.contains(&name))
}

fn edge_allowed(from: Tier, to: Tier, to_name: &str) -> bool {
    match (from, to) {
        (Tier::Assembly, _) => true,
        (Tier::Root(from), Tier::Root(to)) => match from {
            Root::Base => to == Root::Base,
            Root::Platform => to != Root::Value,
            Root::Value => true,
        },
        (Tier::Root(_), _) => false,
        (_, Tier::Root(_)) => true,
        (_, Tier::Assembly) => false,
        (Tier::Facade(a) | Tier::Internal(a), Tier::Facade(b)) if a == b => {
            matches!(from, Tier::Facade(_))
        }
        (Tier::Facade(a) | Tier::Internal(a), Tier::Internal(b)) => a == b,
        (Tier::Facade(a) | Tier::Internal(a), Tier::Facade(_)) => ENGINES[a].uses.contains(&to_name),
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    for (index, c) in line.char_indices() {
        match c {
            '"' => in_string = !in_string,
            '#' if !in_string => return &line[..index],
            _ => {}
        }
    }
    line
}

fn quoted_value(text: &str, key: &str) -> Option<String> {
    let mut rest = text;
    while let Some(index) = rest.find(key) {
        let before = rest[..index].chars().next_back();
        let after = rest[index + key.len()..].trim_start();
        if before.map_or(true, |c| !(c.is_alphanumeric() || c == '_' || c == '-'))
            && after.starts_with('=')
        {
            let value = after[1..].trim_start();
            if let Some(value) = value.strip_prefix('"') {
                return value.split('"').next().map(str::to_owned);
            }
        }
        rest = &rest[index + key.len()..];
    }
    None
}

struct Manifest {
    name: String,
    /// Directories of normal/build path dependencies.
    deps: Vec<PathBuf>,
}

fn is_dependency_section(header: &str) -> bool {
    let header = header.trim_matches(|c| c == '[' || c == ']').trim();
    let last = header.rsplit('.').next().unwrap_or("");
    let normal = |s: &str| s == "dependencies" || s == "build-dependencies";
    if normal(header) || (header.starts_with("target.") && normal(last)) {
        return true;
    }
    // `[dependencies.name]` tables.
    header.starts_with("dependencies.") || header.starts_with("build-dependencies.")
}

fn parse_manifest(dir: &Path) -> Manifest {
    let text = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    let mut name = None;
    let mut section = String::new();
    let mut deps = Vec::new();
    for raw in text.lines() {
        let line = strip_comment(raw).trim();
        if line.starts_with('[') {
            section = line.to_owned();
            continue;
        }
        if section == "[package]" && name.is_none() {
            name = quoted_value(line, "name");
        }
        if is_dependency_section(&section) {
            if let Some(path) = quoted_value(line, "path") {
                deps.push(normalize(&dir.join(path)));
            }
        }
    }
    Manifest { name: name.expect("package name"), deps }
}

fn workspace_members() -> Vec<PathBuf> {
    let text = std::fs::read_to_string(root().join("Cargo.toml")).unwrap();
    let start = text.find("members = [").expect("workspace members");
    let list = &text[start..text[start..].find(']').unwrap() + start];
    list.split('"')
        .skip(1)
        .step_by(2)
        .map(|member| normalize(&root().join(member)))
        .collect()
}

fn graph() -> BTreeMap<String, BTreeSet<String>> {
    let members = workspace_members();
    let manifests: Vec<_> = members.iter().map(|dir| (dir.clone(), parse_manifest(dir))).collect();
    let by_dir: BTreeMap<_, _> = manifests.iter().map(|(dir, m)| (dir.clone(), m.name.clone())).collect();
    manifests
        .iter()
        .map(|(_, manifest)| {
            let deps = manifest
                .deps
                .iter()
                // Vendored third-party crates outside the workspace are
                // not engine packages.
                .filter_map(|dir| by_dir.get(dir).cloned())
                .collect();
            (manifest.name.clone(), deps)
        })
        .collect()
}

/// The app selects Page children once for every window target. Page creation
/// may use those choices, never the convenience defaults for standalone Pages.
#[test]
fn window_page_paths_do_not_reselect_engines() {
    let deps = graph();
    let window = &deps["browser_window"];
    assert!(window.contains("window_compositor"));
    assert!(!window.contains("viz") && !window.contains("renderer"),
        "the window submits through WindowCompositor");
    assert!(window.contains("browser_devtools")
        && !window.contains("devtools_backend") && !window.contains("browser_inspection"),
        "the window connects to both inspection providers through InspectedWindow");
    let mut paths = Vec::new();
    for package in ["browser_window", "browser_ui", "browser_devtools", "window_compositor"] {
        let dir = root().join("crates/browser").join(package);
        assert!(!parse_manifest(&dir).deps.iter().any(|dep| {
            dep.ends_with("software_renderer")
        }), "{package} consumes the selected display readback");
        rust_files(&dir.join("src"), &mut paths);
    }
    for path in paths {
        if declared_under_cfg_test(&path) {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        let code: String = source.lines()
            .map(strip_rust_line_comment)
            .flat_map(str::split_whitespace)
            .collect();
        for choice in [
            ".Document(", ".GetLayoutEngine(", ".TryGetLayoutEngine(", ".LeaseLayoutDocument(",
            "Page::Create(", "Page::CreateWithThreads(", "PageRendering::",
            "PageFactories::default(", "PageAssembly::new(",
            "default_page_compositor(", "default_page_paint(",
            "DocumentEngines::default_in(", "DocumentParserEngine::default(",
            "InteractionModule::default(", "LayerizeEngine::default(",
            "ImplCompositorEngine::default(", "MainCompositor::new(",
            "EventLoopEngine::new_in(", "PageCompositor::new(", ".gestures.",
        ] {
            assert!(
                !code.contains(choice),
                "{} bypasses the application selection via {choice}",
                path.display()
            );
        }
    }
}

/// Controls and the inspector work through Page inputs and scoped views.
#[test]
fn window_controls_use_page_input_and_queries() {
    let dir = root().join("crates/browser");
    for name in [
        "browser_ui/src/patch.rs", "browser_ui/src/controls.rs", "browser_ui/src/omnibox.rs",
        "browser_ui/src/script.rs", "browser_ui/src/contents.rs", "browser_ui/src/host.rs",
        "browser_window/src/controller/document.rs", "browser_window/src/controller/cdp.rs",
        "browser_devtools/src/lib.rs", "browser_devtools/src/input.rs",
        "browser_devtools/src/page.rs", "browser_devtools/src/document.rs",
        "browser_devtools/src/web/document.rs",
    ] {
        let source = std::fs::read_to_string(dir.join(name)).unwrap();
        let code: String = source.lines()
            .map(strip_rust_line_comment)
            .flat_map(str::split_whitespace)
            .collect();
        for bypass in [
            ".GetDocument(",
            ".GetDocumentMut(", "&dom::Document", ".StyleSheetsForNodeMut(", ".CurrentPaintArtifact(",
            ".DirectoryFilesChosen(", ".FileChooserCompleted(", ".ColorChooserReplied(",
            ".SetFileInputDirectoryFiles(", ".PopupMenuDidClose(",
            ".RunNativeScript(", ".ApplyDOMMutation(", ".SetEmbeddedSurface(", ".SetEmbeddedImage(",
            ".SetTextControlSelection(", ".QueueFrameInput(", ".QueueCanonicalFrameInput(",
            ".QueueBrowserGesture(", ".BindExternalCompositorPresentationClock(",
        ] {
            assert!(!code.contains(bypass), "{name} bypasses Page via {bypass}");
        }
    }
}

/// Page orders the phases. Writes, admission checks and compositor
/// messages must go through the selected products on that frame.
#[test]
fn page_routes_work_to_the_selected_engines() {
    let source = root().join("crates/browser/browser/src");
    let mut paths = vec![source.join("page.rs")];
    rust_files(&source.join("page"), &mut paths);
    for path in paths {
        let relative = path.strip_prefix(&source).unwrap();
        if relative.iter().any(|part| {
            let part = part.to_string_lossy();
            part == "test_support.rs" || part.ends_with("_tests.rs") || part.ends_with("_tests")
        }) {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let code: String = text.lines()
            .map(strip_rust_line_comment)
            .flat_map(str::split_whitespace)
            .collect();
        for bypass in [
            ".GetDocumentMut(", ".StyleSheetsForNodeMut(", "FrameLoader::AllowRequestForThisFrame(",
            "layerize::commit::animation::PropertyAnimationMutation", ".ImageDrag().Draw(",
            "VizEngine::RuntimeSurface", "software_renderer::",
            "LayerizeMutation::StartPageScaleAnimation", "LayerizeMutation::SetTopOverscrollColor",
        ] {
            assert!(!code.contains(bypass), "{} bypasses an engine via {bypass}", relative.display());
        }
    }
}

/// Only assembly selects the host. These consumers must also work with
/// services supplied by a standalone embedder or by a different window.
#[test]
fn runtime_consumers_use_injected_platform_services() {
    // The rendering pipeline, input and shared UI use host preferences even when
    // several differently configured Pages run in one process.
    let mut consumers = Vec::new();
    for dir in [
        "crates/interaction", "crates/browser/browser/src", "crates/browser/browser_app/src",
        "crates/browser/browser_window/src", "crates/browser/browser_ui/src", "crates/browser/browser_devtools/src", "crates/browser/browser_renderer/src",
        "crates/browser/window_compositor/src",
        "crates/browser/web_contents/src", "crates/browser/browser_profile/src",
        "crates/browser/document_engines/src",
        "crates/style", "crates/layout", "crates/paint", "crates/layerize",
        "crates/compositor", "crates/viz", "crates/text/font_engine", "crates/base/executor",
        "crates/script/webapi/webapi_fetch", "crates/script/webapi/webapi_webgpu",
    ] {
        rust_files(&root().join(dir), &mut consumers);
    }
    for path in consumers {
        let relative = path.strip_prefix(root()).unwrap();
        if relative.components().any(|part| part.as_os_str() == "tests")
            || relative.file_name().unwrap() == "test_thread.rs"
            || relative.to_string_lossy().ends_with("_tests.rs")
        {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        for line in source.lines().map(strip_rust_line_comment) {
            if line.contains("cfg") {
                for key in ["unix", "windows"] {
                    assert!(!names_identifier(line, key), "{} selects a platform: {line}", relative.display());
                }
            }
            for key in ["target_os", "target_vendor", "target_family"] {
                assert!(!names_identifier(line, key), "{} selects a platform: {line}", relative.display());
            }
        }
    }

    for path in [
        "crates/browser/browser_app/src/app.rs",
        "crates/browser/browser_app/src/headless.rs",
        "crates/browser/browser_profile/src/lib.rs",
        "crates/browser/browser_profile/src/agent.rs",
        "crates/browser/browser_app/src/session.rs",
        "crates/browser/browser_window/src/lib.rs",
        "crates/browser/browser_window/src/native.rs",
        "crates/browser/browser_window/src/headless.rs",
        "crates/browser/browser_window/src/controller/mod.rs",
        "crates/browser/browser_app/src/lib.rs",
        "crates/browser/browser_renderer/src/lib.rs",
        "crates/browser/browser_renderer/src/sequence.rs",
        "crates/browser/browser_renderer/src/scheduler.rs",
        "crates/browser/window_compositor/src/lib.rs",
        "crates/browser/window_compositor/src/display.rs",
        "crates/browser/browser_window/src/controller/protocol.rs",
        "crates/browser/browser_window/src/controller/assembly.rs",
        "crates/browser/browser_window/src/controller/page.rs",
        "crates/browser/browser_window/src/controller/document.rs",
        "crates/browser/browser_window/src/controller/widget.rs",
        "crates/browser/browser_renderer/src/compositor.rs",
        "crates/browser/browser_renderer/src/document.rs",
        "crates/browser/browser/src/presenter.rs",
        "crates/browser/window_compositor/src/scheduler.rs",
        "crates/browser/browser_app/src/web_modules.rs",
        "crates/browser/browser/src/lib.rs",
        "crates/browser/browser/src/browser_context.rs",
        "crates/browser/browser/src/page/canvas_2d.rs",
        "crates/browser/browser/src/page/construction.rs",
        "crates/browser/browser/src/page/local_frame.rs",
        "crates/browser/browser/src/page/widget.rs",
        "crates/browser/browser/src/page/compositor_input.rs",
    ] {
        let source = std::fs::read_to_string(root().join(path)).unwrap();
        for line in source.lines().map(strip_rust_line_comment) {
            for backend in ["platform_system", "platform_desktop", "platform_macos", "platform_ios", "platform_android", "platform_web", "platform_windows", "platform_linux"] {
                assert!(!names_identifier(line, backend), "{path} selected {backend}: {line}");
            }
        }
    }
}

/// Policies own the transport contracts. No production kernel dependency
/// selects the implementation. Integration tests may explicitly inject it.
#[test]
fn network_providers_depend_on_kernel_contracts() {
    let graph = graph();
    assert!(graph["network_transport"].is_empty());
    for name in ["http_client", "http_exchange", "native_websocket", "platform_http", "platform_web"] {
        assert!(graph[name].contains("network_transport"), "{name} bypasses the transport contract");
    }
    assert!(graph["platform_system"].contains("platform_http"));
    for (parent, children) in [
        ("transport", &["http_client", "xhr", "data_url", "file_url"][..]),
        ("xhr", &["xhr_contracts", "http_client", "cors", "data_url"][..]),
        ("http_client", &["http_exchange", "cors", "websocket", "native_websocket"][..]),
        ("http_exchange", &["url_loader", "cookies", "cors"][..]),
        ("file_url", &["url_loader"][..]),
    ] {
        for &child in children {
            assert!(graph[parent].contains(child), "{parent} must use {child}");
        }
    }
    for name in ["transport", "http_client", "http_exchange", "file_url", "xhr", "xhr_contracts", "cors", "data_url"] {
        assert!(!graph[name].contains("platform_http"), "{name} selects the platform");
    }
    assert!(graph["native_websocket"].contains("websocket"));
    assert!(!graph["native_websocket"].contains("platform_http"));
    assert!(!graph["platform_web"].contains("platform_http"));
    assert_eq!(graph["platform_http"].len(), 1);
}

/// Window handles and system event types are confined to the desktop backend.
/// The shared UI can assemble a different backend without porting its controls.
#[test]
fn desktop_window_dependencies_stay_at_the_platform_boundary() {
    let graph = graph();
    let providers = ["platform_linux", "platform_macos", "platform_ios", "platform_android", "platform_web", "platform_windows"];
    let mut shared = vec![
        "crates/browser/browser_app".to_owned(),
        "crates/browser/browser_profile".to_owned(),
        "crates/browser/browser_window".to_owned(),
        "crates/browser/browser_ui".to_owned(),
        "crates/browser/browser_devtools".to_owned(),
        "crates/browser/window_compositor".to_owned(),
        "crates/browser/browser_renderer".to_owned(),
        "crates/browser/web_contents".to_owned(),
        "apps/rechrom_ios".to_owned(),
        "apps/rechrom_android".to_owned(),
        "apps/rechrom_web".to_owned(),
        "apps/rechrom_desktop".to_owned(),
        "crates/browser/browser".to_owned(),
    ];
    for library in ["platform", "platform_system", "platform_desktop"].into_iter().chain(providers) {
        let deps = &graph[library];
        assert!(!deps.contains("browser") && !deps.contains("rechrom_app") && !deps.contains("browser_app") && !deps.contains("browser_profile") && !deps.contains("browser_renderer") && !deps.contains("browser_window") && !deps.contains("browser_ui") && !deps.contains("browser_devtools") && !deps.contains("window_compositor") && !deps.contains("web_contents") && !deps.contains("rechrom_ios") && !deps.contains("rechrom_android") && !deps.contains("rechrom_web"),
            "{library} calls back into the browser or application");
        if library != "platform_desktop" {
            assert!(!deps.contains("platform_desktop"), "{library} owns a desktop backend");
            shared.push(format!("crates/platform/{library}"));
        }
        if library == "platform" || providers.contains(&library) {
            assert!(!deps.contains("platform_system") && providers.iter().all(|name| !deps.contains(*name)),
                "{library} selects a concrete system backend");
        }
    }
    // Normal and build dependencies, including target-specific sections.
    // Both a standalone Page and the reusable application must be portable.
    for entry in ["rechrom_app", "rechrom_ios", "rechrom_android", "rechrom_web"] {
        assert!(graph[entry].contains("browser_app"));
    }
    assert!(graph["rechrom_web"].contains("platform_web"));
    for entry in ["rechrom_ios", "rechrom_android", "rechrom_web"] {
        assert!(!graph[entry].contains("platform_desktop"));
        assert!(!graph[entry].contains("rechrom_app"));
        assert!(!graph["rechrom_app"].contains(entry));
    }
    assert!(!graph["rechrom_ios"].contains("rechrom_android"));
    assert!(!graph["rechrom_android"].contains("rechrom_ios"));
    let mut pending = vec!["browser", "browser_app"];
    let mut seen = BTreeSet::new();
    while let Some(name) = pending.pop() {
        if seen.insert(name) {
            for dependency in &graph[name] {
                assert!(
                    !dependency.starts_with("platform_") && !matches!(dependency.as_str(), "rechrom_app" | "rechrom_ios" | "rechrom_android" | "rechrom_web"),
                    "portable host reaches a concrete platform via {name} -> {dependency}",
                );
                pending.push(dependency.as_str());
            }
        }
    }
    for engine in ["layout", "paint", "software_renderer"] {
        assert!(!graph["platform"].contains(engine), "platform directly depends on {engine}");
    }
    for provider in providers {
        assert!(!graph["browser"].contains(provider) && !graph["rechrom_app"].contains(provider),
            "select {provider} through the system or desktop backend");
    }
    for member in shared {
        let manifest = std::fs::read_to_string(root().join(&member).join("Cargo.toml")).unwrap();
        for line in manifest.lines().map(str::trim) {
            let name = line.split_once('=').map(|(name, _)| name.trim()).unwrap_or("");
            for native in ["winit", "softbuffer", "raw-window-handle"] {
                assert!(
                    name != native && !line.ends_with(&format!(".{native}]"))
                        && quoted_value(line, "package").as_deref() != Some(native),
                    "{member} should receive window services from its embedder: {line}",
                );
            }
        }
    }
}

#[test]
fn every_crate_has_a_tier_and_the_table_is_a_ladder() {
    let tiers = tiers();
    let missing: Vec<_> = graph().keys().filter(|name| !tiers.contains_key(name.as_str())).cloned().collect();
    assert!(missing.is_empty(), "crates without a ladder tier: {missing:?}");
    // Neighbours only: a pipeline stage names at most the previous stage's
    // facades among the pipeline engines.
    let pipeline: Vec<_> = ENGINES.iter().enumerate().filter(|(_, e)| e.pipeline).map(|(i, _)| i).collect();
    for (position, &index) in pipeline.iter().enumerate() {
        for used in ENGINES[index].uses {
            let target = engine_of(used).unwrap_or_else(|| panic!("{used} is not an engine facade"));
            if ENGINES[target].pipeline {
                assert!(
                    position > 0 && pipeline[position - 1] == target,
                    "{} may name only its direct upstream stage, not {used}",
                    ENGINES[index].name
                );
            }
        }
    }
}

#[test]
fn dependencies_follow_the_ladder() {
    let tiers = tiers();
    let mut violations = Vec::new();
    let mut used_allowances = BTreeSet::new();
    for (from, deps) in graph() {
        let Some(&from_tier) = tiers.get(from.as_str()) else { continue };
        for to in deps {
            let Some(&to_tier) = tiers.get(to.as_str()) else { continue };
            if edge_allowed(from_tier, to_tier, &to) {
                continue;
            }
            if let Some(entry) = ALLOWED.iter().find(|(a, b, _)| *a == from && *b == to) {
                used_allowances.insert((entry.0, entry.1));
                continue;
            }
            violations.push(format!("{from} -> {to}"));
        }
    }
    let stale: Vec<_> = ALLOWED
        .iter()
        .filter(|(a, b, _)| !used_allowances.contains(&(*a, *b)))
        .map(|(a, b, _)| format!("{a} -> {b}"))
        .collect();
    assert!(violations.is_empty(), "forbidden crate edges:\n{}", violations.join("\n"));
    assert!(stale.is_empty(), "stale ladder allowances (remove them):\n{}", stale.join("\n"));
}

/// The cc packages Viz, the renderer and the raster service may name
/// (AGENTS.md 1.3 Viz / Renderer, 1.4 raster). Everything else they need
/// comes from `gfx` (ui/gfx) or `viz_common` (components/viz/common).
const CC_PACKAGES_NAMED_BELOW_CC: &[(&str, &[&str])] = &[
    // components/viz/service/BUILD.gn depends on //cc/base: MathUtil
    // (surface_aggregator.cc, direct_renderer.cc, draw_polygon.cc,
    // software_renderer.cc) and Region (occlusion_culler.cc).
    ("viz", &[]),
    ("surface_data", &[]),
    ("display_damage", &[]),
    ("surface_store", &[]),
    ("frame_resolution", &[]),
    ("aggregator", &["cc_base"]),
    ("display_scheduler", &[]),
    ("renderer", &[]),
    ("render_contracts", &["cc_base"]),
    ("occlusion", &["cc_base"]),
    ("direct_renderer", &[]),
    ("render_pass_planning", &["cc_base"]),
    ("software_contracts", &[]),
    ("picture_playback", &[]),
    ("pass_filters", &[]),
    ("quad_order", &["cc_base"]),
    ("software_renderer", &["cc_base"]),
    ("video_sampling", &[]),
    // The cc/raster interfaces it implements and the cc/paint records it
    // replays.
    ("raster", &["cc_raster", "cc_paint"]),
    ("raster_contracts", &["cc_raster", "cc_paint"]),
    ("paint_replay", &[]),
    ("paint_canvas", &["cc_paint"]),
    ("drag_replay", &[]),
    ("link_drag", &[]),
    ("record_drag", &[]),
    ("image_drag", &[]),
    ("display_list", &[]),
    ("raster_source", &[]),
    ("opaque_raster", &[]),
    ("image_scaler", &[]),
    ("ui_surface", &["cc_raster"]),
];

#[test]
fn viz_renderer_and_raster_name_no_other_cc_package() {
    let graph = graph();
    // The cc shared roots (crates/compositor/README.md).
    let cc: BTreeSet<&str> = [
        "scroll_snap",
        "scroll_animation",
        "compositor_tree",
        "compositor_values",
        "compositor_animation",
        "cc_paint",
        "cc_raster",
        "cc_base",
    ]
    .into_iter()
    .collect();
    let mut violations = Vec::new();
    for (krate, allowed) in CC_PACKAGES_NAMED_BELOW_CC {
        let deps = graph.get(*krate).unwrap_or_else(|| panic!("{krate} is not a workspace crate"));
        for dep in deps {
            if cc.contains(dep.as_str()) && !allowed.contains(&dep.as_str()) {
                violations.push(format!("{krate} -> {dep}"));
            }
        }
    }
    assert!(violations.is_empty(), "cc packages named below cc:\n{}", violations.join("\n"));
}

/// The display selects the backend. Internal packages cannot pick a
/// grandchild or reach the Skia implementation via the family facade.
#[test]
fn renderer_packages_follow_assembly() {
    let family = normalize(&root().join("crates/renderer"));
    let packages: &[(&str, &[&str])] = &[
        (
            "renderer",
            &["direct_renderer", "occlusion", "render_contracts"],
        ),
        ("occlusion", &["render_contracts"]),
        (
            "direct/direct_renderer",
            &["quad_order", "render_contracts", "render_pass_planning"],
        ),
        ("direct/quad_order", &["render_contracts"]),
        ("direct/render_pass_planning", &["render_contracts"]),
        (
            "software/software_renderer",
            &["pass_filters", "picture_playback", "render_contracts", "software_contracts", "video_sampling"],
        ),
        ("software/software_contracts", &["render_contracts"]),
        ("software/picture_playback", &["software_contracts"]),
        ("software/pass_filters", &["render_contracts", "software_contracts"]),
        ("software/video_sampling", &[]),
        ("render_contracts", &[]),
    ];
    let expected: BTreeMap<_, _> = packages
        .iter()
        .map(|&(path, deps)| {
            let dir = family.join(path);
            let name = parse_manifest(&dir).name;
            assert_eq!(dir.file_name().unwrap(), name.as_str());
            let src = dir.join("src");
            assert!(src.join("lib.rs").is_file());
            let mut files = Vec::new();
            all_rust_files(&src, &mut files);
            for file in files {
                assert_eq!(
                    file.parent(),
                    Some(src.as_path()),
                    "nested module in {name}"
                );
                let stem = file.file_stem().unwrap().to_str().unwrap();
                assert!(stem
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'));
            }
            (name, (dir, deps))
        })
        .collect();
    let paths: BTreeSet<_> = expected.values().map(|(dir, _)| dir.clone()).collect();
    let mut manifests = Vec::new();
    manifests_under(&family, &mut manifests);
    let found: BTreeSet<_> = manifests
        .iter()
        .map(|p| p.parent().unwrap().to_owned())
        .collect();
    assert_eq!(found, paths);
    let members: BTreeSet<_> = workspace_members()
        .into_iter()
        .filter(|dir| dir.starts_with(&family))
        .collect();
    assert_eq!(members, paths);
    let names: BTreeSet<_> = expected.keys().map(String::as_str).collect();
    assert_eq!(
        engine_packages("Renderer")
            .into_iter()
            .collect::<BTreeSet<_>>(),
        names
    );
    for (name, deps) in graph() {
        let local: BTreeSet<_> = deps
            .iter()
            .map(String::as_str)
            .filter(|dep| names.contains(dep))
            .collect();
        if let Some((_, children)) = expected.get(&name) {
            assert_eq!(
                local,
                children.iter().copied().collect(),
                "dependencies of {name}"
            );
            let uses_skia = matches!(
                name.as_str(), "software_renderer" | "software_contracts" | "pass_filters"
            );
            let uses_raster = matches!(
                name.as_str(), "software_renderer" | "picture_playback" | "pass_filters" | "video_sampling"
            );
            assert_eq!(deps.contains("skia"), uses_skia, "{name} Skia boundary");
            assert_eq!(deps.contains("raster"), uses_raster, "{name} Raster boundary");
            if name == "video_sampling" {
                assert_eq!(deps, BTreeSet::from(["gfx".into(), "raster".into(), "viz_common".into()]));
            }
        } else if name == "platform" {
            assert_eq!(local, BTreeSet::from(["render_contracts"]));
        } else {
            for dep in local {
                assert!(
                    matches!(dep, "renderer" | "software_renderer"),
                    "{name} reaches into {dep}"
                );
            }
        }
    }
}

/// The walk selects its three engines. Only the invalidator knows its
/// object, box and cell implementations. The shared data packages are leaves.
#[test]
fn prepaint_packages_follow_assembly() {
    let graph = graph();
    let packages = engine_packages("Paint");
    for (owner, children) in [
        ("prepaint", &["culling", "invalidation", "paint_properties", "prepaint_data"][..]),
        ("paint_properties", &["prepaint_data"]),
        ("culling", &["prepaint_data"]),
        ("prepaint_data", &[]),
        ("invalidation", &["box_invalidation", "cell_invalidation", "invalidation_data", "object_invalidation"]),
        ("object_invalidation", &["invalidation_data"]),
        ("box_invalidation", &["invalidation_data"]),
        ("cell_invalidation", &[]),
        ("invalidation_data", &[]),
    ] {
        let actual: Vec<_> = graph[owner].iter().map(String::as_str)
            .filter(|dep| packages.contains(dep)).collect();
        assert_eq!(actual, children, "direct Paint dependencies of {owner}");
    }
}

/// The document chooses the timeline, CSS and Web Animations. Only the CSS
/// owner selects transitions and cc planning. No child reaches the facade.
#[test]
fn animation_packages_follow_assembly() {
    let graph = graph();
    let packages = engine_packages("animation");
    for (owner, children) in [
        ("animation", &["animation_data", "css_animations", "document_timeline", "web_animations"][..]),
        ("document_timeline", &["animation_data"]),
        ("web_animations", &["animation_data"]),
        ("css_animations", &["animation_data", "compositor_planning", "playback", "transitions", "web_animations"]),
        ("compositor_planning", &["animation_data"]),
        ("transitions", &["animation_data", "playback", "web_animations"]),
        ("playback", &["animation_data", "web_animations"]),
        ("animation_data", &[]),
    ] {
        let actual: Vec<_> = graph[owner].iter().map(String::as_str)
            .filter(|dep| packages.contains(dep)).collect();
        assert_eq!(actual, children, "direct animation dependencies of {owner}");
    }
}

/// Only direct parents select Viz services. The two branches share live
/// frame contracts. A copy must not introduce a second resolver dependency.
#[test]
fn viz_packages_follow_assembly() {
    let graph = graph();
    let packages = engine_packages("Viz");
    for (owner, children) in [
        ("viz", &["aggregator", "display_scheduler", "surface_data", "surface_store"][..]),
        ("surface_store", &["display_damage", "surface_data"]),
        ("display_damage", &["surface_data"]),
        ("aggregator", &["frame_resolution", "surface_data"]),
        ("frame_resolution", &["surface_data"]),
        ("surface_data", &[]),
        ("display_scheduler", &[]),
    ] {
        let actual: Vec<_> = graph[owner].iter().map(String::as_str)
            .filter(|dep| packages.contains(dep)).collect();
        assert_eq!(actual, children, "direct Viz dependencies of {owner}");
    }
}

/// The facade assembles the services. A replacement needs only the contracts,
/// and no leaf may select a sibling or reach back into the allocation owner.
#[test]
fn raster_components_are_independent() {
    let family = root().join("crates/graphics/raster");
    let mut manifests = Vec::new();
    manifests_under(&family, &mut manifests);
    let mut packages: BTreeSet<_> = engine_packages("raster").into_iter().collect();
    packages.insert("raster_contracts");
    let graph = graph();
    // cc consumes the same object-safe contract as the Page. Only the two
    // impl-side callers may import it directly outside the raster family.
    for (name, deps) in &graph {
        if !packages.contains(name.as_str()) && deps.contains("raster_contracts") {
            assert!(matches!(name.as_str(), "compositor" | "compositor_trees"), "{name} should use its raster facade");
        }
    }
    let mut found = BTreeSet::new();
    for manifest in manifests {
        let dir = manifest.parent().unwrap();
        let name = parse_manifest(dir).name;
        assert_eq!(dir.file_name().unwrap(), name.as_str());
        let deps = &graph[&name];
        let local: BTreeSet<_> = deps.iter().map(String::as_str)
            .filter(|dep| packages.contains(dep)).collect();
        let expected = match name.as_str() {
            "raster" => BTreeSet::from([
                "raster_contracts", "paint_replay", "drag_replay", "paint_canvas",
                "image_scaler", "ui_surface",
            ]),
            "paint_replay" => BTreeSet::from([
                "raster_contracts", "raster_source", "display_list", "paint_canvas",
            ]),
            "drag_replay" => BTreeSet::from([
                "raster_contracts", "link_drag", "record_drag", "image_drag", "paint_canvas",
            ]),
            "link_drag" | "record_drag" | "image_drag" => BTreeSet::from(["raster_contracts", "paint_canvas"]),
            "raster_source" => BTreeSet::from(["raster_contracts", "opaque_raster"]),
            "raster_contracts" => BTreeSet::new(),
            _ => BTreeSet::from(["raster_contracts"]),
        };
        assert_eq!(local, expected, "direct dependencies of {name}");
        if !matches!(name.as_str(), "paint_canvas" | "link_drag" | "image_scaler" | "ui_surface") {
            assert!(!deps.contains("skia"), "{name} must not select Skia directly");
        }
        found.insert(name);
    }
    assert_eq!(found.iter().map(String::as_str).collect::<BTreeSet<_>>(), packages);
}

/// Page document-side modules: everything in `crates/browser/browser/src/page.rs`
/// and `crates/browser/browser/src/page/` except the modules that own the impl
/// `CompositorEngine` instance (the Page's synchronous presenter and its
/// compositor input owner). The document side reaches the compositor only
/// through `layerize::commit` (Proxy queue) and the input queue.
const IMPL_OWNER_MODULES: &[&str] = &[
    // The in-Page presenter (tests and RenderHtml) holds the impl half; its
    // production stand-in mirrors the same entry signatures.
    "crates/browser/browser/src/page/synchronous_presenter/present.rs",
    "crates/browser/browser/src/page/compositor_input.rs",
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn names_compositor(text: &str) -> bool {
    text.lines().any(|line| {
        let code = line.split("//").next().unwrap_or("");
        code.match_indices("compositor::").any(|(index, _)| {
            !code[..index].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == ':')
        })
    })
}

#[test]
fn page_document_side_names_no_compositor() {
    let browser = root().join("crates/browser/browser/src");
    let mut found = vec![browser.join("page.rs")];
    rust_files(&browser.join("page"), &mut found);
    rust_files(&root().join("crates/browser/document_engines/src"), &mut found);
    rust_files(&root().join("crates/compositor/main_compositor/src"), &mut found);
    let mut violations = Vec::new();
    for path in found {
        let relative = path.strip_prefix(root()).unwrap().to_string_lossy().replace('\\', "/");
        if IMPL_OWNER_MODULES.contains(&relative.as_str()) {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        if names_compositor(&text) {
            violations.push(relative);
        }
    }
    assert!(violations.is_empty(), "Page document-side files naming compositor::\n{}", violations.join("\n"));
}

/// Page is a router (AGENTS.md 1.1, 1.6 "Live objects change only through
/// their owner"): each input goes to its owner's typed method, which
/// returns a `foundation::LifecycleInvalidation`. No umbrella mutation enum
/// crate sits between producers and Page; `page_mutation` was deleted
/// (crates/browser/README.md, C4) and must not come back.
#[test]
fn no_page_mutation_crate() {
    let graph = graph();
    assert!(!graph.contains_key("page_mutation"), "page_mutation is a workspace crate again");
    let dependents: Vec<_> = graph
        .iter()
        .filter(|(_, deps)| deps.contains("page_mutation"))
        .map(|(from, _)| from.clone())
        .collect();
    assert!(dependents.is_empty(), "crates depend on page_mutation: {dependents:?}");
    assert!(!root().join("crates/page_mutation").exists(), "crates/page_mutation exists");
}

/// One node handle (AGENTS.md 1.6): `dom::Node` / `dom::Element` name every
/// DOM node in every engine. The retired per-engine handles, their aliases
/// and the projected element copy must not come back under any crate.
#[test]
fn one_node_handle() {
    const RETIRED: [&str; 5] = [
        "DOMOwnerHandle",
        "NodeRef",
        "NativeTargetId",
        "ProjectedElement",
        "PageMutation",
    ];
    let mut files = Vec::new();
    rust_files(&root().join("crates"), &mut files);
    rust_files(&root().join("apps"), &mut files);
    rust_files(&root().join("devtools"), &mut files);
    let mut found = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).expect("read Rust source");
        for (number, line) in text.lines().enumerate() {
            // Rust line comments may cite the history; code may not name it.
            let code = line.split("//").next().unwrap_or("");
            for name in RETIRED {
                let named = code.match_indices(name).any(|(at, _)| {
                    let before = code[..at].chars().next_back();
                    let after = code[at + name.len()..].chars().next();
                    let ident = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
                    !ident(before) && !ident(after)
                });
                if named {
                    found.push(format!("{}:{}: {name}", file.display(), number + 1));
                }
            }
        }
    }
    assert!(found.is_empty(), "retired node handles named:\n{}", found.join("\n"));
}

/// `webapi_bindings` is the WebAPI engine's shared JS <-> IDL runtime layer
/// (Blink bindings/core/v8 helpers). Every WebAPI area builds on it, so it
/// names only roots and the `javascript` embedding API, never a document
/// engine (`dom`, `style`, `layout`, `paint`, `interaction`, ...)
/// (crates/script/webapi/README.md).
#[test]
fn webapi_bindings_names_no_engine() {
    let tiers = tiers();
    let graph = graph();
    let deps = graph.get("webapi_bindings").expect("webapi_bindings is a workspace crate");
    let engines: Vec<_> = deps
        .iter()
        .filter(|dep| dep.as_str() != "javascript")
        .filter(|dep| !matches!(tiers.get(dep.as_str()), Some(Tier::Root(_))))
        .cloned()
        .collect();
    assert!(engines.is_empty(), "webapi_bindings names engine crates: {engines:?}");
}

/// WebAPI area packages (`webapi_<area>` other than `webapi_bindings`) are
/// vertical slices by Blink module: each names `webapi_bindings`, roots and
/// its upstream engines, never the `webapi` facade or another area. Shared
/// needs move to `webapi_bindings` or a value root; cross-area wiring
/// happens in the facade (crates/script/webapi/README.md).
#[test]
fn webapi_areas_never_name_areas() {
    let graph = graph();
    let is_area = |name: &str| name.starts_with("webapi_") && name != "webapi_bindings";
    let mut violations = Vec::new();
    for (from, deps) in &graph {
        if !is_area(from) {
            continue;
        }
        for to in deps {
            if to == "webapi" || is_area(to) {
                violations.push(format!("{from} -> {to}"));
            }
        }
    }
    assert!(violations.is_empty(), "WebAPI areas naming the facade or another area:\n{}", violations.join("\n"));
}

/// The painter families (`paint_painter_<family>`, everything named
/// `paint_painter_*` except the shared `paint_painter_base`) are registered
/// like the Layout algorithm packages (AGENTS.md 1.3 Paint): (a) no family
/// names another family, (b) only the `paint` facade names a family, and
/// (c) a family's crate root exports only `registration`, whose `Register`
/// fills the `PainterRegistry`. Cross-family calls go through the registry.
/// Dev-dependencies do not count: a family's unit tests may register the
/// families they paint through.
#[test]
fn paint_painter_families_register_only() {
    let graph = graph();
    let is_family = |name: &str| name.starts_with("paint_painter_") && name != "paint_painter_base";
    let families: Vec<_> = graph.keys().filter(|name| is_family(name)).cloned().collect();
    assert!(!families.is_empty(), "no paint_painter_* family crates");
    let mut violations = Vec::new();
    for (from, deps) in &graph {
        for to in deps.iter().filter(|to| is_family(to)) {
            if is_family(from) {
                violations.push(format!("{from} -> {to}: a family names another family"));
            } else if from != "paint" {
                violations.push(format!("{from} -> {to}: only the paint facade names a family"));
            }
        }
    }
    for family in &families {
        let lib = root().join("crates/paint").join(family).join("src/lib.rs");
        let text = std::fs::read_to_string(&lib).unwrap_or_else(|_| panic!("read {}", lib.display()));
        let mut depth = 0i32;
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("").trim();
            if depth == 0 && code.starts_with("pub ") && code != "pub mod registration;" {
                violations.push(format!("{family}/src/lib.rs:{}: {code}", number + 1));
            }
            depth += code.matches('{').count() as i32 - code.matches('}').count() as i32;
        }
    }
    assert!(violations.is_empty(), "painter families must register only (AGENTS.md 1.3 Paint):\n{}", violations.join("\n"));
}

fn engine_packages(name: &str) -> Vec<&'static str> {
    let engine = ENGINES.iter().find(|engine| engine.name == name).unwrap_or_else(|| panic!("no engine {name}"));
    engine.facades.iter().chain(engine.internals).copied().collect()
}

fn is_webapi_crate(name: &str) -> bool {
    name.starts_with("webapi") || engine_packages("webapi").contains(&name)
}

/// The runtime never names WebAPI. `javascript` defines the host traits
/// (`JavaScriptHostBindings`, `JavaScriptHostRuntime`) and `webapi`
/// implements them. `webapi_bindings` and the area packages name
/// `javascript` for its HostValue / HostResult types; the edge never points
/// back (crates/script/webapi/README.md, "`javascript` names no `webapi`").
#[test]
fn javascript_names_no_webapi() {
    let graph = graph();
    let mut violations = Vec::new();
    for from in engine_packages("javascript") {
        let deps = graph.get(from).unwrap_or_else(|| panic!("{from} is not a workspace crate"));
        violations.extend(deps.iter().filter(|to| is_webapi_crate(to)).map(|to| format!("{from} -> {to}")));
    }
    assert!(violations.is_empty(), "JavaScript runtime naming WebAPI:\n{}", violations.join("\n"));
}

/// Canvas and the GPU engines own context state and validation over plain
/// typed arguments; script values, dictionaries and exceptions are WebAPI's
/// (crates/graphics/canvas/README.md, crates/graphics/gpu/README.md). Their packages name no
/// `webapi*` crate and no `javascript` package.
#[test]
fn canvas_and_gpu_name_no_script() {
    let graph = graph();
    let script = engine_packages("javascript");
    let mut violations = Vec::new();
    for engine in ["canvas_element", "canvas", "gpu", "webaudio", "media"] {
        for from in engine_packages(engine) {
            let deps = graph.get(from).unwrap_or_else(|| panic!("{from} is not a workspace crate"));
            violations.extend(
                deps.iter()
                    .filter(|to| is_webapi_crate(to) || script.contains(&to.as_str()))
                    .map(|to| format!("{from} -> {to}")),
            );
        }
    }
    assert!(violations.is_empty(), "canvas / gpu packages naming script crates:\n{}", violations.join("\n"));
}

/// WebAPI area packages bind script to document engines through their
/// public facades, as Blink bindings call core objects. They never name a
/// Paint package (facade or internal), `skia`, or a Layout internal package:
/// geometry and used values reach an area through its `doors` as foundation
/// values, or through the `layout` facade if an area ever needs it
/// (AGENTS.md 1.3 Layout: the facade is the only Layout package other
/// engines name).
#[test]
fn webapi_areas_name_no_paint_or_layout_internals() {
    let graph = graph();
    let paint = engine_packages("Paint");
    let layout_internals = ENGINES.iter().find(|engine| engine.name == "Layout").unwrap().internals;
    let is_area = |name: &str| name.starts_with("webapi_") && name != "webapi_bindings";
    let mut violations = Vec::new();
    for (from, deps) in &graph {
        if !is_area(from) {
            continue;
        }
        for to in deps {
            if to == "skia" || paint.contains(&to.as_str()) || layout_internals.contains(&to.as_str()) {
                violations.push(format!("{from} -> {to}"));
            }
        }
    }
    assert!(violations.is_empty(), "WebAPI areas naming Paint, Skia or Layout internals:\n{}", violations.join("\n"));
}

/// Root items of the `paint` facade other engines may name (AGENTS.md 1.3
/// Paint): the engine, its one mutation entry, the lifecycle values and the
/// artifact output.
const PAINT_DOORS: &[&str] = &[
    "PaintEngine",
    "PaintMutation",
    "PaintUpdateInput",
    "PaintUpdateResult",
    "Until",
    "LocalFrameViewPaintInput",
    "PaintLifecycleObserver",
    "PaintLifecyclePhase",
    "PaintOutput",
    "EditingPaintState",
];

/// Topic modules of the `paint` facade other engines may name.
const PAINT_TOPICS: &[&str] = &["registry", "mutation", "artifact", "queries"];

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `paint::<segment>` may be named outside `crates/paint/**`.
fn paint_item_allowed(segment: &str, in_test: bool) -> bool {
    PAINT_DOORS.contains(&segment) || PAINT_TOPICS.contains(&segment) || (in_test && segment == "testing")
}

/// Flattens a use tree (`a::{b, c::{d as e}}`) into full leaf paths.
fn flatten_use_tree(tree: &str, prefix: &str, out: &mut Vec<String>) {
    let mut depth = 0usize;
    let mut start = 0;
    let mut items = Vec::new();
    for (index, c) in tree.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                items.push(&tree[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    items.push(&tree[start..]);
    let join = |head: &str| match (prefix.is_empty(), head.is_empty()) {
        (true, _) => head.to_owned(),
        (false, true) => prefix.to_owned(),
        (false, false) => format!("{prefix}::{head}"),
    };
    for item in items {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        match (item.find('{'), item.ends_with('}')) {
            (Some(open), true) => {
                let head = item[..open].trim().trim_end_matches("::").trim();
                flatten_use_tree(&item[open + 1..item.len() - 1], &join(head), out);
            }
            _ => out.push(join(item)),
        }
    }
}

/// The name a flattened use path binds in the importing scope.
fn use_binding(path: &str) -> &str {
    if let Some((_, alias)) = path.rsplit_once(" as ") {
        return alias.trim();
    }
    let mut segments = path.rsplit("::").map(str::trim);
    match segments.next() {
        Some("self") => segments.next().unwrap_or(""),
        Some(last) => last,
        None => "",
    }
}

/// The rest of a `use` statement after its `use` keyword, if `code` starts
/// one (`use`, `pub use`, `pub(crate) use`, ...).
fn use_statement_start(code: &str) -> Option<&str> {
    let mut rest = code.trim_start();
    if let Some(after) = rest.strip_prefix("pub") {
        let after = after.trim_start();
        rest = match after.strip_prefix('(') {
            Some(scope) => scope.split_once(')')?.1.trim_start(),
            None => after,
        };
    }
    rest.strip_prefix("use ").or_else(|| rest.strip_prefix("use{"))
}

/// Outside `crates/paint/**`, Rust source names the `paint` facade only
/// through its doors and topics (AGENTS.md 1.3 Paint): the root items in
/// `PAINT_DOORS`, the `paint::mutation`, `paint::artifact` and
/// `paint::queries` topics, and `paint::testing` from test code (files under
/// `tests/`, `tests.rs`, `*_tests.rs`, `*_test.rs`, and lines after a
/// `#[cfg(test)]`). Groups (`use paint::{..}`) are checked item by item,
/// aliasing the crate (`use paint as x;`) is forbidden and `::paint::`
/// counts. Only crates whose manifest names the `paint` crate can name it;
/// in a file that binds a local `paint` (`mod paint`, `use super::paint`),
/// bare expression paths are that local item and only use roots count.
#[test]
fn paint_three_doors() {
    let paint_dir = normalize(&root().join("crates/paint"));
    let mut manifests = Vec::new();
    for top in ["crates", "apps", "devtools"] {
        manifests_under(&root().join(top), &mut manifests);
    }
    let mut found = Vec::new();
    for manifest in manifests {
        let dir = normalize(manifest.parent().unwrap());
        if dir.starts_with(&paint_dir) {
            continue;
        }
        let text = std::fs::read_to_string(&manifest).unwrap();
        let names_paint = text.lines().any(|raw| {
            quoted_value(strip_comment(raw), "path").is_some_and(|path| normalize(&dir.join(path)) == paint_dir)
        });
        if !names_paint {
            continue;
        }
        let mut files = Vec::new();
        crate_rust_files(&dir, &mut files);
        for file in files {
            check_facade_names(&file, "paint", &paint_item_allowed, &mut found);
        }
    }
    assert!(
        found.is_empty(),
        "outside crates/paint, name the paint facade only through its doors (paint::{{{}}}) and topics \
         (paint::{{{}}}::..; paint::testing only in tests), AGENTS.md 1.3 Paint:\n{}",
        PAINT_DOORS.join(", "),
        PAINT_TOPICS.join(", "),
        found.join("\n")
    );
}

/// Every `Cargo.toml` under `dir`, skipping build output.
fn manifests_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "target") {
                manifests_under(&path, out);
            }
        } else if path.file_name().is_some_and(|name| name == "Cargo.toml") {
            out.push(path);
        }
    }
}

/// The Rust files of the crate rooted at `dir`, not descending into nested
/// crates (their own `Cargo.toml`) or build output.
fn crate_rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "target") && !path.join("Cargo.toml").exists() {
                crate_rust_files(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn is_test_source(file: &Path) -> bool {
    let name = file.file_name().unwrap().to_string_lossy();
    file.components().any(|c| c.as_os_str() == "tests")
        || name == "tests.rs"
        || name.ends_with("_tests.rs")
        || name.ends_with("_test.rs")
        || declared_under_cfg_test(file)
}

/// Records in `found` every path in `file` that names the facade crate
/// `krate` through a root segment `allowed(segment, in_test)` rejects.
fn check_facade_names(file: &Path, krate: &str, allowed: &dyn Fn(&str, bool) -> bool, found: &mut Vec<String>) {
    let module = format!("mod {krate}");
    let prefix = format!("{krate}::");
    let text = std::fs::read_to_string(file).expect("read Rust source");
    let test_file = is_test_source(file);
    // Rust line comments may cite anything; code may not name it.
    let lines: Vec<&str> = text.lines().map(|line| line.split("//").next().unwrap_or("")).collect();

    // First pass: collect `use` statements (flattened) and note whether the
    // file binds a local `krate`; second pass checks uses and expressions.
    let mut shadowed = lines.iter().any(|code| {
        code.match_indices(module.as_str()).any(|(at, _)| {
            !code[..at].chars().next_back().is_some_and(is_ident_char)
                && !code[at + module.len()..].chars().next().is_some_and(is_ident_char)
        })
    });
    let mut in_use = vec![false; lines.len()];
    let mut in_test = test_file;
    let mut statements = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let Some(rest) = use_statement_start(lines[index]) else {
            index += 1;
            continue;
        };
        let start = index;
        let mut statement = String::from(rest);
        while !statement.contains(';') && index + 1 < lines.len() {
            index += 1;
            statement.push(' ');
            statement.push_str(lines[index]);
        }
        for line in &mut in_use[start..=index] {
            *line = true;
        }
        let mut paths = Vec::new();
        flatten_use_tree(statement.split(';').next().unwrap_or(""), "", &mut paths);
        let paths: Vec<String> = paths.iter().map(|path| path.trim().to_owned()).collect();
        // A use leaf binding `krate` from elsewhere (`use super::paint;`,
        // `use cc_paint as paint;`) shadows the crate in this file.
        let first = |path: &str| {
            let head = path.trim_start_matches("::").split("::").next().unwrap_or("");
            head.split_whitespace().next().unwrap_or("").to_owned()
        };
        if paths.iter().any(|path| first(path) != krate && use_binding(path) == krate) {
            shadowed = true;
        }
        statements.push((start, paths));
        index += 1;
    }
    let mut statement_iter = statements.iter().peekable();
    for (number, code) in lines.iter().enumerate() {
        // `#[cfg(test)]` or a compound predicate naming `test`
        // (`#[cfg(all(test, feature = ".."))]`).
        if code.contains("#[cfg(test)]")
            || (code.contains("#[cfg(") && (code.contains("(test,") || code.contains("(test)")))
        {
            in_test = true;
        }
        if statement_iter.peek().is_some_and(|(start, _)| *start == number) {
            let (_, paths) = statement_iter.next().unwrap();
            for path in paths {
                let mut segments = path.trim_start_matches("::").split("::").map(str::trim);
                if segments.next().and_then(|s| s.split_whitespace().next()) != Some(krate) {
                    continue;
                }
                let ok = match segments.next() {
                    Some(segment) => allowed(segment.split_whitespace().next().unwrap_or(""), in_test),
                    // `use paint;` / `use paint as x;`
                    None => false,
                };
                if !ok {
                    found.push(format!("{}:{}: use {path}", file.display(), number + 1));
                }
            }
            continue;
        }
        if in_use[number] {
            continue;
        }
        for (at, _) in code.match_indices(prefix.as_str()) {
            let before = &code[..at];
            let absolute = before.ends_with("::")
                && !before[..before.len() - 2].trim_end().chars().next_back().is_some_and(is_ident_char);
            let crate_path = absolute || !before.chars().next_back().is_some_and(|c| is_ident_char(c) || c == ':');
            if !crate_path || (shadowed && !absolute) {
                continue;
            }
            let segment: String = code[at + prefix.len()..].chars().take_while(|&c| is_ident_char(c)).collect();
            if !allowed(&segment, in_test) {
                found.push(format!("{}:{}: {}", file.display(), number + 1, code.trim()));
            }
        }
    }
}

/// Root items of the `style` facade other engines may name (AGENTS.md 1.3
/// Style) cover construction, frame inputs, tree requests,
/// recalculation, queries and the values those operations carry.
const STYLE_DOORS: &[&str] = &["StyleEngine", "StyleUpdateResult", "DocumentStyleError", "PreferredColorScheme"];

/// Topic modules of the `style` facade other engines may name: the
/// assembly, frame and tree inputs, the `StyleQuery` read view and value topics.
const STYLE_TOPICS: &[&str] =
    &["embedder", "mutation", "queries", "media_queries", "editing_style", "responsive_image", "cssom_rules"];

/// Facade items outside crates still name directly. They predate the
/// three doors; each moves under a topic (`style::mutation` /
/// `style::queries` or a CSSOM value topic) or behind a door. Remove an
/// entry in the commit that removes its last outside use; do not add one.
const STYLE_OUTSIDE_ALLOWANCES: &[&str] = &[
    // CSSOM sheet and declaration projections (webapi_css, browser,
    // document_resources).
    "CSSInlineDeclarationMutation",            // TODO(style-three-doors): remove
    "CSSOMPropertyID",                         // TODO(style-three-doors): remove
    "CSSStyleSheetImportRequest",              // TODO(style-three-doors): remove
    "CSSStyleSheetImportRequests",             // TODO(style-three-doors): remove
    "CSSSupportsCondition",                    // TODO(style-three-doors): remove
    "CSSSupportsPropertyValue",                // TODO(style-three-doors): remove
    "DOMWrapperWorld",                         // TODO(style-three-doors): remove
    "DocumentCSSOMContext",                    // TODO(style-three-doors): remove
    "DocumentCSSOMSource",                     // TODO(style-three-doors): remove
    "GetInlineCSSDeclaration",                 // TODO(style-three-doors): remove
    "GetInlineCSSDeclarationWithContext",      // TODO(style-three-doors): remove
    "GetInlineCSSPropertyPriority",            // TODO(style-three-doors): remove
    "GetInlineCSSText",                        // TODO(style-three-doors): remove
    "ParseCSSDeclarationList",                 // TODO(style-three-doors): remove
    "ParseCSSWithBase",                        // TODO(style-three-doors): remove
    "SetInlineCSSDeclaration",                // TODO(style-three-doors): remove
    "SetInlineCSSDeclarationWithContext",      // TODO(style-three-doors): remove
    "SetInlineCSSProperty",                    // TODO(style-three-doors): remove
    "SetInlineCSSPropertyWithContext",         // TODO(style-three-doors): remove
    "SetInlineCSSText",                        // TODO(style-three-doors): remove
    // Value and parser modules re-exported from internal crates.
    "css_markup",                              // TODO(style-three-doors): remove
    "css_property_names",                      // TODO(style-three-doors): remove
    "parsed_style_sheet",                      // TODO(style-three-doors): remove
    "selector_document",                       // TODO(style-three-doors): remove
];

/// Facade items outside test code still names besides `style::testing`.
const STYLE_OUTSIDE_TEST_ALLOWANCES: &[&str] = &[
    "ParseCSS",              // TODO(style-three-doors): move test fixtures to style::testing
    "*",                     // TODO(style-three-doors): remove (browser incremental_style_tests.rs)
    "document_style_engine", // TODO(style-three-doors): remove (browser page.rs tests)
    "resolver",              // TODO(style-three-doors): remove (browser page/lifecycle/style_step.rs tests)
];

/// Whether `style::<segment>` may be named outside `crates/style/**`.
fn style_item_allowed(segment: &str, in_test: bool) -> bool {
    STYLE_DOORS.contains(&segment)
        || STYLE_TOPICS.contains(&segment)
        || STYLE_OUTSIDE_ALLOWANCES.contains(&segment)
        || (in_test && (segment == "testing" || STYLE_OUTSIDE_TEST_ALLOWANCES.contains(&segment)))
}

/// Outside crates that depend on an internal Style package: (from, to,
/// citation). Any dependency section counts. Remove an entry in the commit
/// that removes its edge; a stale entry fails.
const STYLE_INTERNAL_ALLOWED: &[(&str, &str, &str)] = &[
    // FontFace parses its descriptors with the CSS parser (also a ladder
    // `ALLOWED` edge): core/css/font_face.cc FontFace::Create ->
    // AtRuleDescriptorParser.
    ("style_contracts", "style_parser", "third_party/blink/renderer/core/css/css_parser_context.h"),
    ("dom_node", "style_parser", "third_party/blink/renderer/core/css/font_face.cc"),
    // @font-face source loading compiles the descriptors it fetches:
    // core/css/css_font_face_src_value.cc, core/css/font_face.cc
    // FontFace::InitCSSFontFace.
    ("document_resources", "style_parser", "third_party/blink/renderer/core/css/css_font_face_src_value.cc"),
];

/// The internal Style packages, lowest first. A package names only Style
/// packages before it, so none names the `style` facade (last) and the
/// order stays one-way. `style_invalidation` (InvalidationSet and pending
/// batches) sits below `style_sheets` because RuleSet's
/// RuleFeatureSet builds invalidation sets (core/css/rule_feature_set.cc).
const STYLE_ORDER: &[&str] = &[
    "style_model",
    "style_parser",
    "style_computed_declaration",
    "style_invalidation",
    "style_sheets",
    "user_agent_sheets",
    "sheet_sources",
    "active_sheets",
    "rule_sync",
    "sheet_update",
    "style_variables",
    "container_selection",
    "container_evaluation",
    "container_query",
    "selector_core",
    "easy_selector",
    "selector_checking",
    "matching",
    "style_computed",
    "appearance",
    "adjuster",
    "style_builder",
    "substitution",
    "interpolation",
    "cascade",
    "resolver",
    "recalc",
    "traversal",
    "rule_changes",
    "invalidator",
    "style",
];

/// Adapter-layer type names still present in `crates/style`. S2 removes
/// them (Blink has no backend/collaborator layer between StyleResolver,
/// StyleCascade, RuleSet and the Document); a name not listed fails.
/// Remove an entry when its name goes; do not add one.
const STYLE_ADAPTER_NAME_ALLOWANCES: &[&str] = &[
    // `trait *Backend`
    "CascadeExpansionBackend",          // TODO(style-three-doors): remove
    "StyleCascadeBackend",              // TODO(style-three-doors): remove
    "StyleResolverBackend",             // TODO(style-three-doors): remove
    "StyleResolverBaseStyleBackend",    // TODO(style-three-doors): remove
    "StyleResolverRuleMatchingBackend", // TODO(style-three-doors): remove
    "StyleResolverStateBackend",        // TODO(style-three-doors): remove
    "StyleResolverViewportBackend",     // TODO(style-three-doors): remove
    // `Persistent*`
    "PersistentAttributeSource", // TODO(style-three-doors): remove
    "PersistentDocument",        // TODO(style-three-doors): remove
    "PersistentHashTrieMap",     // TODO(style-three-doors): remove
];

/// Files of the `style` facade (relative to `crates/style/style`) that
/// still allow `dead_code`. Remove an entry when its allowance goes.
const STYLE_DEAD_CODE_ALLOWANCES: &[&str] = &[];

/// Every `.rs` file under `dir`, nested crates included, skipping build
/// output.
fn all_rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "target") {
                all_rust_files(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The package name and every path-dependency directory (any dependency
/// section, dev-dependencies included) of the manifest `manifest`.
fn manifest_path_deps(manifest: &Path) -> (String, Vec<PathBuf>) {
    let dir = normalize(manifest.parent().unwrap());
    let text = std::fs::read_to_string(manifest).unwrap();
    let mut name = None;
    let mut section = String::new();
    let mut deps = Vec::new();
    for raw in text.lines() {
        let line = strip_comment(raw).trim();
        if line.starts_with('[') {
            section = line.to_owned();
            continue;
        }
        if section == "[package]" && name.is_none() {
            name = quoted_value(line, "name");
        }
        if let Some(path) = quoted_value(line, "path") {
            if section != "[package]" && section != "[lib]" && !section.starts_with("[[") {
                deps.push(normalize(&dir.join(path)));
            }
        }
    }
    let name = name.unwrap_or_else(|| dir.file_name().unwrap().to_string_lossy().into_owned());
    (name, deps)
}

/// The Style engine's three doors (AGENTS.md 1.3 Style):
///
/// (a) outside `crates/style/**`, Rust source names the `style` facade only
///     through `STYLE_DOORS`, `STYLE_TOPICS` and `style::testing` in test
///     code (the same rules as `paint_three_doors`), plus the listed
///     pre-door allowances; outside manifests name no internal Style
///     package except `STYLE_INTERNAL_ALLOWED`;
/// (b) `crates/style` declares no adapter layer: no `trait *Backend`, no
///     `*Collaborators`, no `Persistent*` and no `Production*` names beyond
///     the remaining `STYLE_ADAPTER_NAME_ALLOWANCES` (a trait stays only
///     for a Blink virtual class or an embedder service), and no new
///     `dead_code` allowance in the facade;
/// (c) the Style packages follow `STYLE_ORDER` one way and none names the
///     facade. Production resolution must use the matcher supplied
///     by the document, including when collecting shadow rules. Only
///     the sheet layer builds the document's rule indexes.
#[test]
fn style_three_doors() {
    let style_root = normalize(&root().join("crates/style"));
    let mut violations = Vec::new();

    // Follow all production paths through DOM, animation updates and
    // shared text primitives. Only the embedding selects these engines.
    let deps = graph();
    let mut visited = BTreeSet::new();
    let mut pending = vec!["style"];
    while let Some(owner) = pending.pop() {
        if !visited.insert(owner) {
            continue;
        }
        for child in &deps[owner] {
            if matches!(
                child.as_str(),
                "skia" | "font_engine" | "canvas_2d" | "compositor_tree"
                    | "layout_style_paint" | "paint_input_types" | "canvas_resource"
                    | "image_resource" | "weborigin" | "icu_text"
                    | "dom_node" | "navigation_history" | "icu" | "icu_bidi" | "icu_break" | "text_codec" | "text_break" | "animation" | "animation_data" | "compositor_animation" | "browser_tracing"
            ) {
                violations.push(format!("style reaches {child} through {owner}"));
            } else {
                pending.push(child.as_str());
            }
        }
    }

    // A caller can bypass the facade without depending on Style at all.
    // Only the document and its layout-tree host own the raw update queues.
    let node_host = root().join("crates/dom/dom_node/src");
    let layout_host = root().join("crates/dom/dom/src/layout_mapping");
    for top in ["crates", "apps", "devtools", "tools"] {
        let mut sources = Vec::new();
        all_rust_files(&root().join(top), &mut sources);
        for file in sources {
            if file.starts_with(&node_host) || file.starts_with(&layout_host) {
                continue;
            }
            let text = std::fs::read_to_string(&file).expect("read Rust source");
            if !text.contains("StyleState")
                || is_test_source(&file)
                || file.parent().is_some_and(declared_under_cfg_test)
            {
                continue;
            }
            let code = text.lines().map(strip_rust_line_comment).collect::<Vec<_>>().join("\n");
            for (number, code) in blank_rust_strings(&code).lines().enumerate() {
                if names_identifier(code, "StyleState") || names_identifier(code, "StyleStateMut") {
                    violations.push(format!(
                        "{}:{}: query the document or style engine instead of accessing raw StyleState",
                        file.display(), number + 1
                    ));
                }
            }
        }
    }

    // (c) Assembly subtrees can group packages at any depth. Use each
    // manifest's package name, including for renamed path dependencies.
    let mut style_manifests = Vec::new();
    manifests_under(&style_root, &mut style_manifests);
    let packages: BTreeMap<PathBuf, String> = style_manifests
        .iter()
        .map(|manifest| (normalize(manifest.parent().unwrap()), manifest_path_deps(manifest).0))
        .collect();
    let facade_dir = packages.iter().find(|(_, name)| *name == "style").expect("style facade").0.clone();
    let resolver_dir = packages.iter().find(|(_, name)| *name == "resolver").expect("style resolver").0;
    let collector = packages.iter().find(|(_, name)| *name == "matching").expect("style matcher").0.join("src/element_rule_collector.rs");
    let mut on_disk: Vec<_> = packages.values().cloned().collect();
    on_disk.sort();
    let mut listed: Vec<String> = STYLE_ORDER.iter().map(|name| name.to_string()).collect();
    listed.sort();
    assert_eq!(on_disk, listed, "crates/style packages and STYLE_ORDER differ; update STYLE_ORDER and the Style tier");
    let style_engine = engine_packages("Style");
    for name in STYLE_ORDER {
        assert!(style_engine.contains(name), "{name} is not a Style package in ENGINES");
    }
    let font_backend = normalize(&root().join("crates/text/font_engine"));
    for manifest in &style_manifests {
        let (name, deps) = manifest_path_deps(manifest);
        if production_path_deps(manifest.parent().unwrap()).1.contains(&font_backend) {
            violations.push(format!("{name} -> font_engine: inject services through font_contracts"));
        }
        let rank = STYLE_ORDER.iter().position(|other| *other == name).unwrap();
        for to in deps.iter().filter_map(|dep| packages.get(dep)) {
            // Only the local composition root selects UA sheets, source parsing, a collector or
            // synchronizer. Other Style crates borrow the assembled service.
            if matches!(to.as_str(), "user_agent_sheets" | "sheet_sources" | "active_sheets" | "rule_sync")
                && name != "sheet_update"
            {
                violations.push(format!("{name} -> {to}: enter the sheet branch through sheet_update"));
            }
            if matches!(to.as_str(), "traversal" | "rule_changes")
                && name != "invalidator"
            {
                violations.push(format!("{name} -> {to}: enter the invalidation branch through invalidator"));
            }
            if matches!(to.as_str(), "container_selection" | "container_evaluation") && name != "container_query" {
                violations.push(format!("{name} -> {to}: assemble through container_query"));
            }
            if matches!(to.as_str(), "easy_selector" | "selector_checking") && name != "matching" {
                violations.push(format!("{name} -> {to}: assemble through matching"));
            }
            if matches!(to.as_str(), "substitution" | "interpolation") && name != "cascade" {
                violations.push(format!("{name} -> {to}: assemble through cascade"));
            }
            if to == "appearance" && name != "adjuster" {
                violations.push(format!("{name} -> {to}: select control appearance through adjuster"));
            }
            if to == "adjuster" && name != "resolver" {
                violations.push(format!("{name} -> {to}: select adjustment through resolver"));
            }
            // The document selects sibling engines. Borrow rule indexes,
            // matching evidence and recalc marks from the lower packages.
            if matches!(to.as_str(),
                "sheet_update" | "invalidator" | "recalc" | "resolver"
            ) && name != "style" {
                violations.push(format!("{name} -> {to}: only the document assembles this Style branch"));
            }
            if to == "style_computed_declaration" && name != "style" {
                violations.push(format!("{name} -> {to}: read computed declarations through style"));
            }
            if to == "cascade" && name != "resolver" {
                violations.push(format!("{name} -> {to}: select the cascade through resolver"));
            }
            if to == "style_builder" && !matches!(name.as_str(), "cascade" | "resolver") {
                violations.push(format!("{name} -> {to}: shared property application belongs to the resolution branch"));
            }
            match STYLE_ORDER.iter().position(|other| *other == to.as_str()) {
                Some(to_rank) if to_rank < rank => {}
                _ => violations.push(format!("{name} -> {to}: Style packages name only packages below them")),
            }
        }
    }

    // (a) Outside manifests: no internal Style package; outside source:
    // the facade only through its doors and topics.
    let mut manifests = Vec::new();
    for top in ["crates", "apps", "devtools", "tools"] {
        manifests_under(&root().join(top), &mut manifests);
    }
    let mut used_allowances = BTreeSet::new();
    let mut found = Vec::new();
    for manifest in manifests {
        let dir = normalize(manifest.parent().unwrap());
        if dir.starts_with(&style_root) {
            continue;
        }
        let (from, deps) = manifest_path_deps(&manifest);
        for to in deps.iter().filter_map(|dep| packages.get(dep)).filter(|name| *name != "style") {
            match STYLE_INTERNAL_ALLOWED.iter().find(|(f, t, _)| *f == from && *t == to.as_str()) {
                Some(entry) => {
                    used_allowances.insert((entry.0, entry.1));
                }
                None => violations.push(format!("{from} -> {to}: outside Style, depend on the `style` facade only")),
            }
        }
        if !deps.contains(&facade_dir) {
            continue;
        }
        let mut files = Vec::new();
        crate_rust_files(&dir, &mut files);
        for file in files {
            // The isolated SVG document uses the same Style update as a
            // frame. No legacy parser or selector access in its decoder.
            check_facade_names(&file, "style", &|name, in_test| {
                style_item_allowed(name, in_test)
                    && (from != "document_image" || in_test || !STYLE_OUTSIDE_ALLOWANCES.contains(&name))
            }, &mut found);
        }
    }
    for (from, to, _) in STYLE_INTERNAL_ALLOWED {
        if !used_allowances.contains(&(*from, *to)) {
            violations.push(format!("stale STYLE_INTERNAL_ALLOWED entry {from} -> {to}: remove it"));
        }
    }
    if !found.is_empty() {
        violations.push(format!(
            "outside crates/style, name the style facade only through its doors (style::{{{}}}) and topics \
             (style::{{{}}}::..; style::testing only in tests):",
            STYLE_DOORS.join(", "),
            STYLE_TOPICS.join(", ")
        ));
        violations.extend(found);
    }

    // (b) No adapter names in crates/style; no new dead_code in the facade.
    let mut files = Vec::new();
    all_rust_files(&style_root, &mut files);
    for file in files {
        let text = std::fs::read_to_string(&file).expect("read Rust source");
        let in_facade = file.starts_with(&facade_dir);
        let in_resolver = file.starts_with(resolver_dir);
        let relative = file.strip_prefix(&facade_dir).ok().map(|path| path.to_string_lossy().replace('\\', "/"));
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            if in_facade && code.contains("dead_code") {
                let relative = relative.as_deref().unwrap_or("");
                if !STYLE_DEAD_CODE_ALLOWANCES.contains(&relative) {
                    violations.push(format!(
                        "{}:{}: no `dead_code` allowance in the style facade",
                        file.display(),
                        number + 1
                    ));
                }
            }
            let tokens: Vec<&str> =
                code.split(|c: char| !is_ident_char(c)).filter(|token| !token.is_empty()).collect();
            if (in_resolver || file == collector) && tokens.contains(&"StyleRuleMatchingEngine") && !declared_under_cfg_test(&file) {
                violations.push(format!(
                    "{}:{}: borrow the document's IStyleRuleMatchingEngine instead of selecting a default",
                    file.display(),
                    number + 1
                ));
            }
            // The standalone cascade entry points select the built-in
            // implementation. Resolution must use the selected instance,
            // including when computing one value or retrying a pass.
            if in_resolver && tokens.iter().any(|name| matches!(
                *name, "StyleCascade" | "ApplyMatchResult" | "ApplyMatchResultWithFilter"
            )) && !declared_under_cfg_test(&file) {
                violations.push(format!(
                    "{}:{}: apply declarations through the selected IStyleCascadeEngine",
                    file.display(),
                    number + 1
                ));
            }
            if in_facade && tokens.contains(&"BuildRuleSetIn") && !declared_under_cfg_test(&file) {
                violations.push(format!(
                    "{}:{}: build document rule indexes through the selected sheet synchronizer",
                    file.display(),
                    number + 1
                ));
            }
            for (index, token) in tokens.iter().enumerate() {
                let upper_after = |prefix: &str| {
                    token.strip_prefix(prefix).and_then(|rest| rest.chars().next()).is_some_and(char::is_uppercase)
                };
                let adapter = (*token == "trait"
                    && tokens.get(index + 1).is_some_and(|next| next.ends_with("Backend")))
                    .then(|| tokens[index + 1])
                    .or_else(|| {
                        (token.ends_with("Collaborators") || upper_after("Persistent") || upper_after("Production"))
                            .then_some(*token)
                    });
                if let Some(name) = adapter {
                    if !STYLE_ADAPTER_NAME_ALLOWANCES.contains(&name) {
                        violations.push(format!(
                            "{}:{}: `{name}`: no backend / collaborator / Persistent / Production adapter names in \
                             crates/style; name the Blink class",
                            file.display(),
                            number + 1
                        ));
                    }
                }
            }
        }
    }

    assert!(violations.is_empty(), "Style three doors (AGENTS.md 1.3 Style):\n{}", violations.join("\n"));
}

/// Root items of the `layerize` facade other engines may name (AGENTS.md
/// 1.3 Layerize): the engine. Its doors (`new`, `Apply`, `Update`, `Query`,
/// `Shutdown`, and `CreateVideoSurfaceForeignLayer` for now) are methods on
/// it; the values they carry live in the topics.
const LAYERIZE_DOORS: &[&str] = &["LayerizeEngine"];

/// Topic modules of the `layerize` facade other engines may name: the
/// `LayerizeMutation` / `LayerizeUpdateInput` values, the `LayerizeQuery`
/// read view, the ProxyMain host and the boundary-6 commit vocabulary.
const LAYERIZE_TOPICS: &[&str] = &["mutation", "queries", "host", "commit"];

/// Topics of the facade the impl side may name:
/// only the commit vocabulary (boundary 6; also
/// crates/layerize/layerize/tests/layerize_boundary.rs).
const LAYERIZE_COMPOSITOR_TOPICS: &[&str] = &["commit"];

// ---------------------------------------------------------------------------
// Layerize package names. ADJUST AT THE L3 MERGE to the crates the layerize
// split actually created (directories under crates/layerize with their own
// Cargo.toml). Names listed here but absent on disk are the planned split and
// are tolerated; a package on disk that is not listed fails.
// ---------------------------------------------------------------------------

/// The Layerize packages, lowest first: the cc main layers with LayerTreeHost,
/// CommitState and AnimationHost (cc/layers and cc/trees/layer_tree_host sit
/// below cc/trees/proxy_main), the boundary-6 commit vocabulary over them,
/// the main host and paint engines, Blink compositing over paint services,
/// with the `layerize` facade ranked last by layerize_rank. Each package
/// depends only on earlier packages.
const LAYERIZE_INTERNALS: &[&str] = &[
    "layerize_layer_tree", "layerize_commit",
    "layerize_layer_update", "layerize_commit_preparation", "layerize_host",
    "layerize_picture_recording", "layerize_scrollbar_raster", "layerize_paint",
    "layerize_compositing",
];

fn layerize_rank(name: &str) -> Option<usize> {
    if name == "layerize" {
        Some(LAYERIZE_INTERNALS.len())
    } else {
        LAYERIZE_INTERNALS.iter().position(|other| *other == name)
    }
}

/// The commit vocabulary package the impl side may depend on directly
/// (cc/trees/proxy_main.h, proxy_impl.h; it re-exports the layer tree and
/// cc/trees/commit_state.h from `layerize_layer_tree`).
const LAYERIZE_COMMIT_PACKAGE: &str = "layerize_commit";

/// cc shared-root names the Layerize family names but does not declare.
/// They are cc value capabilities, not an adapter layer.
const LAYERIZE_SHARED_ROOT_NAMES: &[&str] = &[
    // cc_paint (cc/paint): the Skia record value capability over SkRegion.
    // cc_paint (cc/paint/solid_color_analyzer.cc): the CPU solid-color
    // analysis value.
    "CpuSolidColorBackend",
    // compositor_tree (cc/base/region.h): the SkRegion value capability of
    // cc::Region / InvalidationRegion.
];


/// Files of the Layerize family (path relative to `crates/layerize`,
/// matched as a path suffix so it survives the split) that may allow
/// `dead_code`. Remove an entry when its allowance goes.
const LAYERIZE_DEAD_CODE_ALLOWANCES: &[&str] = &[
    // `const _` compile-time Send + Sync assertions whose helper fns are
    // never called.
    "src/layerize_engine.rs",
    "src/layerize_engine/doors.rs",
    // `#[cfg(test)]` fixtures (Blink paint_property_test_helpers.h,
    // test_paint_artifact.h); not every test uses every helper.
    "src/testing.rs",
];

/// Whether `layerize::<segment>` may be named outside `crates/layerize/**`.
fn layerize_item_allowed(segment: &str, in_test: bool) -> bool {
    LAYERIZE_DOORS.contains(&segment) || LAYERIZE_TOPICS.contains(&segment) || (in_test && segment == "testing")
}

/// Whether `layerize::<segment>` may be named by the impl side.
fn layerize_compositor_item_allowed(segment: &str, _in_test: bool) -> bool {
    LAYERIZE_COMPOSITOR_TOPICS.contains(&segment)
}

/// The Layerize engine's three doors (AGENTS.md 1.3 Layerize):
///
/// (a) outside `crates/layerize/**`, Rust source names the `layerize` facade
///     only through `LAYERIZE_DOORS`, `LAYERIZE_TOPICS` and
///     `layerize::testing` in test code (the rules of `paint_three_doors`);
///     the impl side names only `layerize::commit`. No outside
///     manifest depends on an internal Layerize package, except that
///     impl packages may depend on `LAYERIZE_COMMIT_PACKAGE`;
/// (b) `crates/layerize` has no adapter layer: no `*Backend`, `*Family`,
///     `*Adapter`, `*Collaborators`, `Production*` or `Persistent*` names
///     and no `adapter` module, beyond the cc shared-root names; no
///     `dead_code` allowance outside `LAYERIZE_DEAD_CODE_ALLOWANCES`;
/// (c) the Layerize packages follow `LAYERIZE_INTERNALS` one way (facade ->
///     pac -> commit -> cc layer tree) and none names the facade.
#[test]
fn layerize_three_doors() {
    let family_root = normalize(&root().join("crates/layerize"));
    let compositor_root = normalize(&root().join("crates/compositor"));
    let facade = "layerize";
    let mut violations = Vec::new();

    // The family's packages, by directory.
    let mut family_manifests = Vec::new();
    manifests_under(&family_root, &mut family_manifests);
    let family: BTreeMap<PathBuf, String> = family_manifests
        .iter()
        .map(|manifest| (normalize(manifest.parent().unwrap()), manifest_path_deps(manifest).0))
        .collect();
    assert!(family.values().any(|name| name == facade), "crates/layerize has no `layerize` facade package");

    // (c) Every Layerize package is listed and names only earlier ones.
    let layerize_engine = ENGINES.iter().find(|engine| engine.name == "Layerize").expect("Layerize engine");
    for name in family.values() {
        if layerize_rank(name).is_none() {
            violations.push(format!("{name}: not in LAYERIZE_INTERNALS; add it in its layer"));
        }
        if !layerize_engine.facades.contains(&name.as_str()) && !layerize_engine.internals.contains(&name.as_str()) {
            violations.push(format!("{name}: not a Layerize package in ENGINES"));
        }
    }
    for manifest in &family_manifests {
        let (name, deps) = manifest_path_deps(manifest);
        let rank = layerize_rank(&name);
        for to in deps.iter().filter_map(|dep| family.get(dep)) {
            let to_rank = layerize_rank(to);
            match (rank, to_rank) {
                (Some(rank), Some(to_rank)) if to_rank < rank => {}
                _ => violations.push(format!("{name} -> {to}: Layerize packages name only packages below them")),
            }
        }
    }

    // (a) Outside manifests: no internal Layerize package (the impl side
    // may take the commit vocabulary root); outside source: the facade only
    // through its doors and topics.
    let mut manifests = Vec::new();
    for top in ["crates", "apps", "devtools", "tools"] {
        manifests_under(&root().join(top), &mut manifests);
    }
    let mut found = Vec::new();
    for manifest in manifests {
        let dir = normalize(manifest.parent().unwrap());
        if dir.starts_with(&family_root) {
            continue;
        }
        let (from, deps) = manifest_path_deps(&manifest);
        let in_impl = dir.starts_with(&compositor_root) && from != MAIN_COMPOSITOR;
        let mut names_facade = false;
        for to in deps.iter().filter_map(|dep| family.get(dep)) {
            if to == facade {
                names_facade = true;
            } else if !(in_impl && to == LAYERIZE_COMMIT_PACKAGE) {
                violations.push(format!(
                    "{from} -> {to}: outside Layerize, depend on the `layerize` facade only \
                     (impl packages may take `{LAYERIZE_COMMIT_PACKAGE}`)"
                ));
            }
        }
        if !names_facade {
            continue;
        }
        let allowed: &dyn Fn(&str, bool) -> bool = if in_impl {
            &layerize_compositor_item_allowed as &dyn Fn(&str, bool) -> bool
        } else {
            &layerize_item_allowed
        };
        let mut files = Vec::new();
        crate_rust_files(&dir, &mut files);
        for file in files {
            check_facade_names(&file, facade, allowed, &mut found);
        }
    }
    if !found.is_empty() {
        violations.push(format!(
            "outside crates/layerize, name the layerize facade only through its doors (layerize::{{{}}}) and \
             topics (layerize::{{{}}}::..; layerize::testing only in tests); the impl side names only \
             layerize::{{{}}}:",
            LAYERIZE_DOORS.join(", "),
            LAYERIZE_TOPICS.join(", "),
            LAYERIZE_COMPOSITOR_TOPICS.join(", ")
        ));
        violations.extend(found);
    }

    // (b) No adapter names, no adapter module and no unlisted dead_code in
    // the family.
    let mut files = Vec::new();
    all_rust_files(&family_root, &mut files);
    for file in files {
        let text = std::fs::read_to_string(&file).expect("read Rust source");
        let relative = file
            .strip_prefix(&family_root)
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if relative.split('/').any(|part| part == "adapter" || part == "adapter.rs") {
            violations.push(format!("{}: no `adapter` module in crates/layerize", file.display()));
        }
        let dead_code_allowed = LAYERIZE_DEAD_CODE_ALLOWANCES
            .iter()
            .any(|entry| relative == *entry || relative.ends_with(&format!("/{entry}")));
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            if code.contains("dead_code") && !dead_code_allowed {
                violations.push(format!(
                    "{}:{}: no `dead_code` allowance in crates/layerize",
                    file.display(),
                    number + 1
                ));
            }
            let tokens: Vec<&str> =
                code.split(|c: char| !is_ident_char(c)).filter(|token| !token.is_empty()).collect();
            for (index, token) in tokens.iter().enumerate() {
                if *token == "mod" && tokens.get(index + 1) == Some(&"adapter") {
                    violations.push(format!("{}:{}: no `adapter` module in crates/layerize", file.display(), number + 1));
                }
                let upper_after = |prefix: &str| {
                    token.strip_prefix(prefix).and_then(|rest| rest.chars().next()).is_some_and(char::is_uppercase)
                };
                let adapter = token.ends_with("Backend")
                    || token.ends_with("Family")
                    || token.ends_with("Adapter")
                    || token.ends_with("Collaborators")
                    || upper_after("Production")
                    || upper_after("Persistent");
                if adapter
                    && !LAYERIZE_SHARED_ROOT_NAMES.contains(token)
                {
                    violations.push(format!(
                        "{}:{}: `{token}`: no backend / family / adapter / collaborator / Persistent / Production \
                         names in crates/layerize; name the Blink or cc class",
                        file.display(),
                        number + 1
                    ));
                }
            }
        }
    }

    assert!(violations.is_empty(), "Layerize three doors (AGENTS.md 1.3 Layerize):\n{}", violations.join("\n"));
}

/// Root items of the `compositor` facade other crates may name (AGENTS.md
/// 1.3 Compositor): the engine (its doors `new`, `Shutdown`,
/// `RunMainThreadTask`, `BeginFrame`, `Apply` and `Poll` are methods on it),
/// its construction values, the boundary-6 Proxy task values under the
/// impl side's names, and the boundary-7 frame and resource aliases.
const COMPOSITOR_DOORS: &[&str] = &[
    "CompositorEngine",
    "CompositorConfig",
    "CompositorServices",
    "CompositorExecutor",
    "CompositorViewportState",
    "ProxyImplInit",
    "MainToImplTask",
    "ImplToMainTask",
    "BeginMainFrameState",
    "CompositorFrame",
    "CompositorRenderPass",
    "CompositorFrameMetadata",
    "CompositorFrameSubmission",
    "TransferableResource",
    "RasterResourceLease",
];

/// Topic modules of the `compositor` facade other crates may name: the
/// `CompositorMutation` input, the impl input values, the
/// `CompositorOutput` / `CompositorError` results, the boundary-7 frame and
/// BeginFrame values, and the transferable / returned resources.
const COMPOSITOR_TOPICS: &[&str] = &["mutation", "input", "output", "frame", "resources", "slim"];

/// The Page assembly and impl runner own the engine (AGENTS.md 1.5).
/// The window display owns the slim tree that embeds their Surfaces.
const COMPOSITOR_ENGINE_USERS: &[&str] = &["browser", "browser_window"];
const WINDOW_PRESENTATION_TOPICS: &[&str] = &["frame", "slim"];

/// The cc shared roots under `crates/compositor`
/// (crates/compositor/README.md): any crate may name them; they name no
/// impl package and not the facade.
const COMPOSITOR_SHARED_ROOTS: &[&str] = &[
    "scroll_snap",
    "scroll_animation",
    "compositor_tree",
    "compositor_values",
    "compositor_animation",
    "cc_paint",
    "cc_raster",
    "cc_base",
];

// ---------------------------------------------------------------------------
// Compositor impl package names, the crates that exist under
// crates/compositor (`compositor_layers` sits between `compositor_trees` and
// `compositor_draw`). COMPOSITOR_ORDER
// (minus the facade) and COMPOSITOR_LEAVES are the internal, impl-only
// packages: no crate outside crates/compositor may depend on them. Names
// listed but absent on disk are tolerated; a package on disk listed neither
// here nor in COMPOSITOR_SHARED_ROOTS fails.
// ---------------------------------------------------------------------------

/// The ordered impl packages, lowest first, with the `compositor` facade
/// last: raster task graphs -> resource pools -> tilings and tile priority
/// -> draw properties, damage and the frame -> the LayerImpl family ->
/// LayerTreeHostImpl, LayerTreeImpl and tree sync -> facade. A package
/// names only packages before it and the leaves, so none names the facade.
const COMPOSITOR_ORDER: &[&str] = &[
    "compositor_raster",
    "compositor_resource",
    "compositor_tile",
    "compositor_draw",
    "compositor_layers",
    "compositor_trees",
    "compositor",
];

/// Impl leaf packages: any ordered package may name them; they name no
/// impl package. `compositor_input` (InputHandler routing, scroll latching
/// and snap) and `compositor_scheduler` (the BeginFrame state machine).
const COMPOSITOR_LEAVES: &[&str] = &["compositor_input", "compositor_scheduler"];

/// The two facades share value roots and communicate only through queues.
const MAIN_COMPOSITOR: &str = "main_compositor";
const COMPOSITOR_FACADE: &str = "compositor";

/// Adapter-style names the compositor family names but does not own as an
/// impl layer: value capabilities declared in the cc shared roots or in the
/// value roots shared with Paint and Viz.
const COMPOSITOR_SHARED_ROOT_NAMES: &[&str] = &[
    // cc_base (cc/base/region.h): the SkRegion capability of cc::Region.
    // cc_paint (cc/paint): the Skia record capability, solid-color analysis
    // (solid_color_analyzer.cc) and the discardable-image map
    // (discardable_image_map.cc), over paint_artifact's PaintOpBuffer
    // capabilities.
    "CpuSolidColorBackend",
    "SolidColorBackend",
    "CpuDiscardableBackend",
    "DiscardableImageBackend",
    "PaintRectBackend",
    // cc_raster (cc/raster/raster_buffer_provider.h).
    // compositor_values: gfx::RRectF transform (ui/gfx/geometry/rrect_f.h),
    // cc/metrics/event_metrics.h, cc/trees/layer_tree_mutator.h.
    "EventMetricsBackend",
    "LayerTreeMutatorBackend",
    // viz_common (components/viz/common): CopyOutputRequest, LatencyInfo
    // (ui/latency) and SharedImage values.
    "CopyOutputRequestBackend",
    "LatencyInfoBackend",
    "SharedImageBackend",
];

/// Impl service-trait names still present in the compositor family. cc
/// calls LayerTreeHostImpl, LayerTreeImpl, TileManager and the frame
/// builders directly; these `*Backend` traits go as compositor plan C3/C4
/// makes their owners concrete. Remove an entry when its name goes; do not
/// add one.
const COMPOSITOR_ADAPTER_NAME_ALLOWANCES: &[&str] = &[
    // `*Backend` service traits of compositor_trees and the facade.
    "ClientResourceProviderBackend",      // TODO(compositor plan C3/C4): remove
    "RegionBackend",                      // TODO(compositor plan C3/C4): remove (compositor_trees)
    "TraceValueBackend",                  // TODO(compositor plan C3/C4): remove
    // `CompositorError::Backend(io::Error)`: name the failing service.
    "Backend", // TODO(compositor plan C3/C4): remove
];

/// Whether `compositor::<segment>` may be named outside `crates/compositor`.
fn compositor_item_allowed(segment: &str, in_test: bool) -> bool {
    COMPOSITOR_DOORS.contains(&segment) || COMPOSITOR_TOPICS.contains(&segment) || (in_test && segment == "testing")
}

/// The Compositor engine's doors (AGENTS.md 1.3 Compositor):
///
/// (a) outside `crates/compositor/**`, Rust source names the `compositor`
///     facade only through `COMPOSITOR_DOORS` and `COMPOSITOR_TOPICS` (the
///     rules of `paint_three_doors`). Only `COMPOSITOR_ENGINE_USERS` and
///     the window presenter (frame and slim only) depend on the facade.
///     No outside manifest (any dependency section)
///     depends on an impl package (`COMPOSITOR_ORDER` without the facade,
///     `COMPOSITOR_LEAVES`);
/// (b) the compositor family has no adapter layer: no `*Backend`,
///     `*Family`, `*Adapter`, `*Collaborators`, `Production*` or
///     `Persistent*` names beyond the shared-root value capabilities and the
///     `COMPOSITOR_ADAPTER_NAME_ALLOWANCES` leftovers, and no `adapter`
///     module;
/// (c) the impl packages follow `COMPOSITOR_ORDER` one way, leaves and
///     shared roots name no impl package (nor the facade), and every
///     package under `crates/compositor` is classified.
#[test]
fn compositor_three_doors() {
    let family_root = normalize(&root().join("crates/compositor"));
    let mut violations = Vec::new();

    let mut family_manifests = Vec::new();
    manifests_under(&family_root, &mut family_manifests);
    let family: BTreeMap<PathBuf, String> = family_manifests
        .iter()
        .map(|manifest| (normalize(manifest.parent().unwrap()), manifest_path_deps(manifest).0))
        .collect();
    assert!(
        family.values().any(|name| name == COMPOSITOR_FACADE),
        "crates/compositor has no `compositor` facade package"
    );
    let is_impl = |name: &str| COMPOSITOR_ORDER.contains(&name) || COMPOSITOR_LEAVES.contains(&name);

    // (c) Classification and one-way order.
    let compositor_engine = ENGINES.iter().find(|engine| engine.name == "Compositor").expect("Compositor engine");
    for name in family.values() {
        let name = name.as_str();
        if name != MAIN_COMPOSITOR && !is_impl(name) && !COMPOSITOR_SHARED_ROOTS.contains(&name) {
            violations.push(format!(
                "{name}: classify as a main facade, impl package or shared root"
            ));
        }
        if is_impl(name) && !compositor_engine.facades.contains(&name) && !compositor_engine.internals.contains(&name)
        {
            violations.push(format!("{name}: not a Compositor package in ENGINES"));
        }
    }
    for manifest in &family_manifests {
        let (name, deps) = manifest_path_deps(manifest);
        let rank = COMPOSITOR_ORDER.iter().position(|other| *other == name);
        for to in deps.iter().filter_map(|dep| family.get(dep)) {
            let to = to.as_str();
            if to == MAIN_COMPOSITOR {
                violations.push(format!("{name} -> {to}: impl packages and shared roots cannot own the main compositor"));
            }
            if !is_impl(to) {
                continue;
            }
            // Leaves and shared roots have no rank, so they name no impl
            // package; an ordered package names the leaves and lower ranks.
            let ok = match (rank, COMPOSITOR_ORDER.iter().position(|other| *other == to)) {
                (Some(_), None) => COMPOSITOR_LEAVES.contains(&to),
                (Some(rank), Some(to_rank)) => to_rank < rank,
                (None, _) => false,
            };
            if !ok {
                violations.push(format!(
                    "{name} -> {to}: an impl package names only the leaves and impl packages below it in \
                     COMPOSITOR_ORDER; the main facade, leaves and shared roots name no impl package"
                ));
            }
        }
    }

    // (a) Outside manifests: no impl package, the facade only from its
    // users; outside source: the facade only through its doors and topics.
    let mut manifests = Vec::new();
    for top in ["crates", "apps", "devtools", "tools"] {
        manifests_under(&root().join(top), &mut manifests);
    }
    let mut found = Vec::new();
    for manifest in manifests {
        let dir = normalize(manifest.parent().unwrap());
        if dir.starts_with(&family_root) {
            continue;
        }
        let (from, deps) = manifest_path_deps(&manifest);
        let mut names_facade = false;
        for to in deps.iter().filter_map(|dep| family.get(dep)) {
            if to == COMPOSITOR_FACADE {
                names_facade = true;
                if from != "window_compositor" && !COMPOSITOR_ENGINE_USERS.contains(&from.as_str()) {
                    violations.push(format!(
                        "{from} -> compositor: only {} own the engine and window_compositor owns presentation",
                        COMPOSITOR_ENGINE_USERS.join(", ")
                    ));
                }
            } else if is_impl(to) {
                violations.push(format!(
                    "{from} -> {to}: outside crates/compositor, depend on a facade or a cc shared \
                     root only"
                ));
            }
        }
        if !names_facade {
            continue;
        }
        let mut files = Vec::new();
        crate_rust_files(&dir, &mut files);
        for file in files {
            if from == "window_compositor" {
                let mut forbidden = Vec::new();
                check_facade_names(&file, COMPOSITOR_FACADE,
                    &|name, _| WINDOW_PRESENTATION_TOPICS.contains(&name), &mut forbidden);
                violations.extend(forbidden.into_iter().map(|item| {
                    format!("window_compositor may only use compositor::frame and compositor::slim: {item}")
                }));
            } else {
                check_facade_names(&file, COMPOSITOR_FACADE, &compositor_item_allowed, &mut found);
            }
        }
    }
    if !found.is_empty() {
        violations.push(format!(
            "outside crates/compositor, name the compositor facade only through its doors (compositor::{{{}}}) \
             and topics (compositor::{{{}}}::..):",
            COMPOSITOR_DOORS.join(", "),
            COMPOSITOR_TOPICS.join(", ")
        ));
        violations.extend(found);
    }

    // (b) No adapter names and no adapter module in the family.
    let mut files = Vec::new();
    all_rust_files(&family_root, &mut files);
    for file in files {
        let relative = file
            .strip_prefix(&family_root)
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if relative.split('/').any(|part| part == "adapter" || part == "adapter.rs") {
            violations.push(format!("{}: no `adapter` module in crates/compositor", file.display()));
        }
        let text = std::fs::read_to_string(&file).expect("read Rust source");
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let tokens: Vec<&str> =
                code.split(|c: char| !is_ident_char(c)).filter(|token| !token.is_empty()).collect();
            for (index, token) in tokens.iter().enumerate() {
                if *token == "mod" && tokens.get(index + 1) == Some(&"adapter") {
                    violations.push(format!(
                        "{}:{}: no `adapter` module in crates/compositor",
                        file.display(),
                        number + 1
                    ));
                }
                let upper_after = |prefix: &str| {
                    token.strip_prefix(prefix).and_then(|rest| rest.chars().next()).is_some_and(char::is_uppercase)
                };
                let adapter = token.ends_with("Backend")
                    || token.ends_with("Family")
                    || token.ends_with("Adapter")
                    || token.ends_with("Collaborators")
                    || upper_after("Production")
                    || upper_after("Persistent");
                if adapter
                    && !COMPOSITOR_SHARED_ROOT_NAMES.contains(token)
                    && !COMPOSITOR_ADAPTER_NAME_ALLOWANCES.contains(token)
                {
                    violations.push(format!(
                        "{}:{}: `{token}`: no backend / family / adapter / collaborator / Persistent / Production \
                         names in crates/compositor; name the cc class",
                        file.display(),
                        number + 1
                    ));
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "Compositor three doors (AGENTS.md 1.3 Compositor):\n{}",
        violations.join("\n")
    );
}

/// Root items of the `interaction` facade other crates may name (AGENTS.md
/// 1.4 `interaction`): the frame's `Interaction` (its doors `Apply`, `Bind`
/// and `Query` are methods on it) and the `InteractionEngine` that runs
/// `Apply` inside the frame's script realm (`Advance`).
const INTERACTION_DOORS: &[&str] = &["Interaction", "InteractionEngine"];

/// Topic modules of the `interaction` facade the Page names: the
/// `InteractionMutation` / `InteractionBinding` inputs, the
/// `InteractionQuery` read view, the `InteractionOutput` values, the host
/// input events and the embedder services the Page implements.
const INTERACTION_PAGE_TOPICS: &[&str] = &["mutation", "queries", "output", "input_events", "embedder"];

/// Topic modules of the `interaction` facade the WebAPI bindings name (as
/// Blink bindings call core/dom/events, core/editing, core/html/forms,
/// core/clipboard, core/fileapi, core/navigation, core/timing objects).
const INTERACTION_WEBAPI_TOPICS: &[&str] = &[
    "events",
    "script",
    "clipboard",
    "fileapi",
    "abort",
    "navigation",
    "forms",
    "close_watcher",
    "editor",
    "pointer",
    "performance",
];

/// The facade package.
const INTERACTION_FACADE: &str = "interaction";

/// Only the branch root may select a concrete hit-test algorithm.
const INTERACTION_HIT_TEST_ALGORITHMS: &[&str] = &[
    "interaction_hit_test_traversal",
    "interaction_fragment_hit_testing",
    "interaction_touch_adjustment",
];

/// The Interaction packages in layers, lowest first. A package names only
/// packages in lower layers, so peers in one layer never name each other and
/// none names the facade (last). Derived from the manifests: the host input
/// values and the chrome / frame client outputs are leaves. Hit Testing
/// assembles frame queries over its core. Event dispatch also reads the
/// input and output values. FocusController
/// and the main-thread scroll update sit over dispatch and hit testing;
/// editing (FrameSelection, Editor) calls focus; the default actions
/// (activation, forms, popups) call editing; the EventHandler managers
/// (core/input) drive every unit; the facade owns the frame.
const INTERACTION_LAYERS: &[&[&str]] = &[
    &["interaction_input", "interaction_output"],
    &["interaction_query"],
    &["interaction_gesture_detection"],
    &["interaction_hit_testing_core"],
    INTERACTION_HIT_TEST_ALGORITHMS,
    &["interaction_hit_testing"],
    &["interaction_event_dispatch"],
    &["interaction_event_timing", "interaction_focus_controller", "interaction_scrolling"],
    &["interaction_focus"],
    &["interaction_editing_core"],
    &["pointer_selection_frame"],
    &["frame_caret", "drag_caret", "selection_paint", "dom_selection", "pointer_selection_commit", "pointer_selection_range", "selection_focus", "selection_geometry", "selection_handles", "line_navigation", "sentence_navigation", "word_navigation", "selection_mutation", "text_control_selection", "clipboard_commands", "delete_commands", "block_formatting", "history_replay", "typing_commands", "format_commands", "fragment_commands", "list_commands", "move_commands", "selection_commands", "style_commands", "drag_editing", "control_insertion", "selection_deletion", "apply_style", "markup_export", "markup_import", "paragraph_move", "whitespace_rebalance", "paragraph_break", "text_insertion", "typing_deletion", "fragment_preparation", "smart_replace", "nbsp_normalization", "composition_markers", "key_bindings", "character_input", "text_entry", "text_newline", "text_paste", "text_input_info"],
    &["editor_keyboard", "text_input", "input_method", "interaction_caret", "pointer_selection", "selection_modifier", "history_commands", "fragment_insertion", "interaction_typing"],
    &["interaction_selection", "editor_commands", "selection_replacement"],
    &["interaction_editing"],
    &["interaction_type_ahead", "input_values", "navigation_request", "close_watcher"],
    &["popup_context", "radio_navigation"],
    &["keyboard_activation", "checkable_activation", "label_activation", "summary_activation", "select_popup", "menu_list_selection", "list_box_selection", "option_selection", "color_picker", "file_picker", "details_toggle", "dialog", "interest", "menu_triangle", "popover", "popover_invoker"],
    &[
        "anchor", "picker", "form_data", "form_history", "form_reset", "range_input", "keyboard_default", "spin_button", "temporal_input", "activation", "interaction_form_submission", "interaction_form_validation",
        "popup", "select_control", "interaction_validation_message",
    ],
    &["interaction_default"],
    &[
        "interaction_autoscroll",
        "interaction_cursor",
        "interaction_hover",
    ],
    &["interaction_input_frame"],
    &[
        "interaction_drag",
        "interaction_drag_source",
        "interaction_gesture_input",
        "interaction_keyboard_input",
        "interaction_mouse_input",
        "interaction_pointer_input",
        "interaction_wheel_input",
        "interaction_scroll_controls",
    ],
    &["interaction_event_handling"],
    &["interaction"],
];

/// Editing siblings such as the IME must not pull in a document parser
/// through a shared helper. The default importer belongs to assembly.
#[test]
fn editing_core_is_independent_of_markup_engines() {
    let graph = graph();
    let mut pending = vec!["interaction_editing_core"];
    let mut seen = BTreeSet::new();
    while let Some(name) = pending.pop() {
        if seen.insert(name) {
            for dep in &graph[name] {
                assert!(
                    !matches!(dep.as_str(), "html_parser" | "markup_import" | "markup_export"),
                    "interaction_editing_core reaches {dep} through {name}"
                );
                pending.push(dep.as_str());
            }
        }
    }
}

/// Outside crates that depend on an internal Interaction package: (from,
/// to, citation). Any dependency section counts. Remove an entry in the
/// commit that removes its edge; a stale entry fails. Empty: every outside
/// crate depends on the facade only.
const INTERACTION_INTERNAL_ALLOWED: &[(&str, &str, &str)] = &[];

/// Names in `crates/interaction` that match the adapter patterns but name a
/// Blink class or a shared DOM owner, not an adapter layer.
const INTERACTION_ADAPTER_NAME_ALLOWANCES: &[&str] = &[
    // platform/fonts/font_family.h FontFamily, FontDescription::SetFamily;
    // core/page/drag_image.cc DragImage::Create (the drag label's system
    // font family).
    "FontFamily",
    "SetFamily",
    "DragLabelSystemFontFamily",
    // core/css/css_property_names.h CSSPropertyID::kFontFamily
    // (core/editing/commands/style_commands.cc).
    "kFontFamily",
    // platform/weborigin/kurl.h KURL::ProtocolIsInHTTPFamily
    // (core/html/anchor_element_utils.cc).
    "IsHTTPFamily",
    // The DOM owner's persistent document (dom::persistent_document), read
    // by the markup serializer (core/editing/serializers/markup_accumulator.cc).
    "PersistentDocument",
];

/// Whether `interaction::<segment>` may be named outside `crates/interaction`.
fn interaction_item_allowed(segment: &str, _in_test: bool) -> bool {
    INTERACTION_DOORS.contains(&segment)
        || INTERACTION_PAGE_TOPICS.contains(&segment)
        || INTERACTION_WEBAPI_TOPICS.contains(&segment)
}

/// The Interaction engine's doors (AGENTS.md 1.4 `interaction`):
///
/// (a) outside `crates/interaction/**`, Rust source names the `interaction`
///     facade only through `INTERACTION_DOORS`, `INTERACTION_PAGE_TOPICS`
///     and `INTERACTION_WEBAPI_TOPICS` (the rules of `paint_three_doors`);
///     the unit modules (`*_unit`, `core`, `frame`, ...) are crate-private.
///     No outside manifest (any dependency section) depends on an internal
///     Interaction package, beyond `INTERACTION_INTERNAL_ALLOWED`;
/// (b) the family has no adapter layer: no `*Backend`, `*Family`,
///     `*Adapter`, `*Collaborators`, `Production*` or `Persistent*` names
///     beyond `INTERACTION_ADAPTER_NAME_ALLOWANCES`, and no `adapter` module;
/// (c) the Interaction packages follow `INTERACTION_LAYERS` one way, every
///     package under `crates/interaction` is listed, and none names the
///     facade.
#[test]
fn interaction_three_doors() {
    let family_root = normalize(&root().join("crates/interaction"));
    let mut violations = Vec::new();

    let mut family_manifests = Vec::new();
    manifests_under(&family_root, &mut family_manifests);
    let family: BTreeMap<PathBuf, String> = family_manifests
        .iter()
        .map(|manifest| (normalize(manifest.parent().unwrap()), manifest_path_deps(manifest).0))
        .collect();
    assert!(
        family.values().any(|name| name == INTERACTION_FACADE),
        "crates/interaction has no `interaction` facade package"
    );
    let layer_of = |name: &str| INTERACTION_LAYERS.iter().position(|layer| layer.contains(&name));

    // (c) Every package is layered and names only lower layers.
    let interaction_engine = engine_packages("interaction");
    for name in family.values() {
        if layer_of(name.as_str()).is_none() {
            violations.push(format!("{name}: not in INTERACTION_LAYERS; add it in its layer"));
        }
        if !interaction_engine.contains(&name.as_str()) {
            violations.push(format!("{name}: not an interaction package in ENGINES"));
        }
    }
    for manifest in &family_manifests {
        let (name, deps) = manifest_path_deps(manifest);
        let layer = layer_of(&name);
        for to in deps.iter().filter_map(|dep| family.get(dep)) {
            let branch = match to.as_str() {
                "interaction_gesture_detection" => Some("interaction"),
                "interaction_hit_testing_core" if INTERACTION_HIT_TEST_ALGORITHMS.contains(&name.as_str()) => None,
                "interaction_hit_testing_core" => Some("interaction_hit_testing"),
                leaf if INTERACTION_HIT_TEST_ALGORITHMS.contains(&leaf) => Some("interaction_hit_testing"),
                "interaction_autoscroll" | "interaction_cursor" | "interaction_hover"
                    if name == "interaction_input_frame" => None,
                "interaction_input_frame" if matches!(name.as_str(),
                    "interaction_gesture_input" | "interaction_keyboard_input" |
                    "interaction_mouse_input" | "interaction_pointer_input" |
                    "interaction_drag" | "interaction_drag_source" | "interaction_scroll_controls") => None,
                "interaction_input_frame" | "interaction_autoscroll" | "interaction_cursor" | "interaction_drag" | "interaction_drag_source"
                | "interaction_gesture_input" | "interaction_hover"
                | "interaction_keyboard_input"
                | "interaction_mouse_input" | "interaction_pointer_input"
                | "interaction_wheel_input" | "interaction_scroll_controls" => Some("interaction_event_handling"),
                "input_values" if matches!(name.as_str(), "temporal_input" | "interaction_form_validation" | "spin_button" | "range_input") => None,
                "navigation_request" if name == "anchor" => None,
                "select_popup" | "menu_list_selection" | "list_box_selection" | "option_selection" => Some("select_control"),
                "radio_navigation" => Some("keyboard_activation"),
                "keyboard_activation" | "checkable_activation" | "label_activation" | "summary_activation" => Some("activation"),
                "color_picker" | "file_picker" => Some("picker"),
                "picker" | "anchor" | "navigation_request" | "input_values" | "range_input" | "keyboard_default" | "spin_button" | "temporal_input" | "form_data" | "form_history" | "form_reset" | "activation" | "interaction_form_submission" | "interaction_form_validation"
                | "popup" | "select_control" | "interaction_validation_message" => Some("interaction_default"),
                "close_watcher" if matches!(name.as_str(), "popup_context" | "dialog" | "popover") => None,
                "popup_context" if matches!(name.as_str(), "details_toggle" | "dialog" | "interest" | "menu_triangle" | "popover" | "popover_invoker") => None,
                "close_watcher" | "details_toggle" | "dialog" | "interest" | "menu_triangle" | "popover" | "popover_invoker" | "popup_context" => Some("popup"),
                "interaction_type_ahead" if name == "select_control" => None,
                "interaction_type_ahead" => Some("temporal_input"),
                "interaction_focus_controller" => Some("interaction_focus"),
                "clipboard_commands" | "delete_commands" | "history_commands" | "typing_commands" | "block_formatting" | "format_commands" | "fragment_commands" | "list_commands" | "move_commands" | "selection_commands" | "style_commands" => Some("editor_commands"),
                "frame_caret" | "drag_caret" | "selection_paint" => Some("interaction_caret"),
                "line_navigation" | "sentence_navigation" | "word_navigation" => Some("selection_modifier"),
                "dom_selection" | "pointer_selection" | "selection_focus" | "selection_geometry" | "selection_handles" | "selection_modifier" | "selection_mutation" | "text_control_selection" => Some("interaction_selection"),
                "pointer_selection_frame" if matches!(name.as_str(), "pointer_selection" | "pointer_selection_commit" | "pointer_selection_range") => None,
                "pointer_selection_frame" => Some("pointer_selection"),
                "pointer_selection_commit" | "pointer_selection_range" => Some("pointer_selection"),
                "history_replay" => Some("history_commands"),
                "text_insertion" | "typing_deletion" => Some("interaction_typing"),
                "smart_replace" | "nbsp_normalization" => Some("fragment_insertion"),
                "fragment_preparation" | "fragment_insertion" => Some("selection_replacement"),
                "composition_markers" => Some("input_method"),
                "key_bindings" | "character_input" => Some("editor_keyboard"),
                "editor_keyboard" => Some("interaction_editing"),
                "text_entry" | "text_newline" | "text_paste" => Some("text_input"),
                "interaction_editing_core" if matches!(name.as_str(), "editor_keyboard" | "key_bindings" | "character_input" | "text_entry" | "text_newline" | "text_paste" | "composition_markers" | "frame_caret" | "drag_caret" | "interaction_caret" | "dom_selection" | "pointer_selection" | "pointer_selection_commit" | "pointer_selection_frame" | "pointer_selection_range" | "selection_focus" | "selection_geometry" | "selection_handles" | "selection_modifier" | "line_navigation" | "sentence_navigation" | "word_navigation" | "text_control_selection" | "interaction_selection" | "clipboard_commands" | "delete_commands" | "history_commands" | "history_replay" | "typing_commands" | "block_formatting" | "format_commands" | "fragment_commands" | "list_commands" | "move_commands" | "selection_commands" | "style_commands" | "editor_commands" | "drag_editing" | "control_insertion" | "selection_deletion" | "apply_style" | "markup_export" | "markup_import" | "paragraph_move" | "whitespace_rebalance" | "paragraph_break" | "text_insertion" | "typing_deletion" | "interaction_typing" | "smart_replace" | "nbsp_normalization" | "fragment_preparation" | "fragment_insertion" | "selection_replacement" | "input_method" | "text_input" | "text_input_info") => None,
                "interaction_editing_core" | "interaction_caret" | "interaction_selection" | "editor_commands" | "drag_editing" | "control_insertion" | "selection_deletion" | "apply_style" | "markup_export" | "markup_import" | "paragraph_move" | "whitespace_rebalance" | "paragraph_break" | "interaction_typing" | "selection_replacement" | "input_method" | "text_input" | "text_input_info" => Some("interaction_editing"),
                _ => None,
            };
            if let Some(root) = branch.filter(|root| *root != name) {
                violations.push(format!("{name} -> {to}: use the {root} assembly"));
            }
            match (layer, layer_of(to.as_str())) {
                (Some(layer), Some(to_layer)) if to_layer < layer => {}
                _ => violations.push(format!(
                    "{name} -> {to}: Interaction packages name only packages in lower INTERACTION_LAYERS"
                )),
            }
        }
    }

    // (a) Outside manifests: no internal package; outside source: the facade
    // only through its doors and topics.
    let mut manifests = Vec::new();
    for top in ["crates", "apps", "devtools", "tools"] {
        manifests_under(&root().join(top), &mut manifests);
    }
    let mut used_allowances = BTreeSet::new();
    let mut found = Vec::new();
    for manifest in manifests {
        let dir = normalize(manifest.parent().unwrap());
        if dir.starts_with(&family_root) {
            continue;
        }
        let (from, deps) = manifest_path_deps(&manifest);
        let mut names_facade = false;
        for to in deps.iter().filter_map(|dep| family.get(dep)) {
            if to == INTERACTION_FACADE {
                names_facade = true;
                continue;
            }
            match INTERACTION_INTERNAL_ALLOWED.iter().find(|(f, t, _)| *f == from && t == to) {
                Some(entry) => {
                    used_allowances.insert((entry.0, entry.1));
                }
                None => violations.push(format!(
                    "{from} -> {to}: outside crates/interaction, depend on the `interaction` facade only"
                )),
            }
        }
        if !names_facade {
            continue;
        }
        let mut files = Vec::new();
        crate_rust_files(&dir, &mut files);
        for file in files {
            check_facade_names(&file, INTERACTION_FACADE, &interaction_item_allowed, &mut found);
        }
    }
    for (from, to, _) in INTERACTION_INTERNAL_ALLOWED {
        if !used_allowances.contains(&(*from, *to)) {
            violations.push(format!("stale INTERACTION_INTERNAL_ALLOWED entry {from} -> {to}: remove it"));
        }
    }
    if !found.is_empty() {
        violations.push(format!(
            "outside crates/interaction, name the interaction facade only through its doors \
             (interaction::{{{}}}), Page topics (interaction::{{{}}}::..) and WebAPI topics \
             (interaction::{{{}}}::..):",
            INTERACTION_DOORS.join(", "),
            INTERACTION_PAGE_TOPICS.join(", "),
            INTERACTION_WEBAPI_TOPICS.join(", ")
        ));
        violations.extend(found);
    }

    // (b) No adapter names and no adapter module in the family.
    let mut files = Vec::new();
    all_rust_files(&family_root, &mut files);
    for file in files {
        let relative = file
            .strip_prefix(&family_root)
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if relative.split('/').any(|part| part == "adapter" || part == "adapter.rs") {
            violations.push(format!("{}: no `adapter` module in crates/interaction", file.display()));
        }
        let text = std::fs::read_to_string(&file).expect("read Rust source");
        // Checking only interaction:: paths misses method chains and
        // implicit deref. Restrict the actual owner types and signatures
        // inside the facade, including impl blocks in the unit files.
        if relative.starts_with("interaction/src/") {
            let code: String = text.lines().map(strip_rust_line_comment).collect::<Vec<_>>().join(" ");
            let words: Vec<_> = code.split(|c: char| !is_ident_char(c))
                .filter(|word| !word.is_empty()).collect();
            for item in words.windows(3) {
                if matches!(item, ["pub", "struct", "EventHandlingUnit" | "EventDispatchUnit"
                    | "EditingUnit" | "ScrollingUnit" | "FocusUnit" | "HitTestingUnit"
                    | "PageEventHandlerSource" | "PageInputControllers"]) {
                    violations.push(format!("{relative}: {} must remain crate-private", item[2]));
                }
            }
            let compact: String = code.split_whitespace().collect();
            if compact.contains("DerefforInteraction<") || compact.contains("DerefMutforInteraction<") {
                violations.push(format!("{relative}: Interaction cannot dereference to its implementation"));
            }
            let normalized = code.split_whitespace().collect::<Vec<_>>().join(" ");
            for function in normalized.split("pub fn ").skip(1) {
                let signature = function.split(['{', ';']).next().unwrap_or_default();
                let Some((_, result)) = signature.split_once("->") else { continue };
                if let Some(owner) = result.split(|c: char| !is_ident_char(c)).find(|name| {
                    matches!(*name, "EventHandlingUnit" | "EventDispatchUnit" | "EditingUnit"
                        | "FocusUnit" | "HitTestingUnit" | "ScrollingUnit" | "OutputUnit"
                        | "PageEventHandlerSource" | "PageInputControllers" | "ResidentCursorOwners"
                        | "DefaultActionState" | "PageFrameSelection" | "FocusController"
                        | "ValidationMessageClient" | "FrameAlignedInputQueue" | "LocalFrameScrollOwners"
                        | "UserScrollAnimatorRegistry" | "ProgrammaticScrollAnimatorRegistry")
                }) {
                    violations.push(format!("{relative}: public method exposes {owner}"));
                }
            }
        }
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let tokens: Vec<&str> =
                code.split(|c: char| !is_ident_char(c)).filter(|token| !token.is_empty()).collect();
            for (index, token) in tokens.iter().enumerate() {
                if *token == "mod" && tokens.get(index + 1) == Some(&"adapter") {
                    violations.push(format!(
                        "{}:{}: no `adapter` module in crates/interaction",
                        file.display(),
                        number + 1
                    ));
                }
                let upper_after = |prefix: &str| {
                    token.strip_prefix(prefix).and_then(|rest| rest.chars().next()).is_some_and(char::is_uppercase)
                };
                let adapter = token.ends_with("Backend")
                    || token.ends_with("Family")
                    || token.ends_with("Adapter")
                    || token.ends_with("Collaborators")
                    || upper_after("Production")
                    || upper_after("Persistent");
                if adapter && !INTERACTION_ADAPTER_NAME_ALLOWANCES.contains(token) {
                    violations.push(format!(
                        "{}:{}: `{token}`: no backend / family / adapter / collaborator / Persistent / Production \
                         names in crates/interaction; name the Blink class",
                        file.display(),
                        number + 1
                    ));
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "Interaction three doors (AGENTS.md 1.4 interaction):\n{}",
        violations.join("\n")
    );
}

/// Root items of the `layout` facade other crates may name (AGENTS.md 1.3
/// Layout): the engine (its doors `new`, `Apply`, `Update`,
/// `Fragments` and `Query` are methods on it), `CreateLayoutRegistry`
/// with the `LayoutOptions` it takes and the `LayoutRegistry` it
/// builds for `LayoutEngine::new`.
const LAYOUT_DOORS: &[&str] = &["LayoutEngine", "CreateLayoutRegistry", "LayoutOptions", "LayoutRegistry"];

/// Topic modules of the `layout` facade: the registry, the `Apply` inputs,
/// the lifecycle results, the borrowed result Paint and Interaction walk,
/// the query views, the plain values and the LayoutObject-side types code
/// outside core/layout reads directly.
const LAYOUT_TOPICS: &[&str] = &["registry", "mutation", "lifecycle", "result", "queries", "values", "object"];

/// The facade package and the base package every algorithm builds on.
const LAYOUT_FACADE: &str = "layout";
const LAYOUT_BASE: &str = "layout_base";

/// Synchronous services over resident layout. These services have no
/// Measure/Layout slot and cannot depend on concrete layout algorithms.
const LAYOUT_QUERIES: &[&str] = &[
    "intersection_geometry", "pointer_queries", "selection_queries",
    "scroll_queries", "scroll_markers", "scroll_timelines",
];

/// Layout publishes inputs to PrePaint after geometry has settled.
const LAYOUT_PAINT_SERVICES: &[&str] = &[
    "layout_paint",
    "paint_publication",
    "retained_paint",
    "scroll_properties",
];

/// Object construction, editor updates and intrinsic sizing use object
/// contracts. The parent formatting contexts own Measure and Layout.
const LAYOUT_OBJECT_SERVICES: &[&str] = &["form_controls", "list_markers", "float_placement", "shape_outside", "out_of_flow", "fragment_repeater"];

/// The value roots under `crates/layout` any engine may name.
const LAYOUT_SHARED_ROOTS: &[&str] = &["layout_geometry", "layout_style", "layout_style_paint", "paint_input_types"];

/// Each production edge names the owning package, the child it assembles
/// and the Chromium call site. Extra edges and stale entries both fail.
const LAYOUT_PACKAGE_EDGES: &[(&str, &str, &str)] = &[
    ("scroll_queries", "scroll_markers", "core/dom/scroll_marker_group_data.cc:81-125 and core/dom/scroll_marker_pseudo_element.cc:166-217"),
    ("scroll_queries", "scroll_timelines", "core/animation/scroll_timeline.cc:95-166 and core/animation/view_timeline.cc:303-378"),
    ("layout_paint", "paint_publication", "core/frame/local_frame_view.cc:3034 and core/paint/paint_layer.cc:386-514"),
    ("layout_paint", "retained_paint", "core/layout/layout_object.cc:2970-3120"),
    ("layout_paint", "scroll_properties", "core/paint/paint_layer_scrollable_area.cc:2417-2440"),
    ("float_placement", "shape_outside", "core/layout/floats_utils.cc:118-166 and shapes/shape_outside_info.cc:194-236"),
    // Only the SVG branch assembles the algorithms used during inline
    // collection and conversion to physical fragment items.
    ("layout_algo_svg", "layout_algo_svg_text_attributes", "core/layout/inline/inline_node.cc:1126-1214"),
    ("layout_algo_svg", "layout_algo_svg_text", "core/layout/inline/fragment_items_builder.cc:444-455"),
    ("grid_layout", "grid_tracks", "core/layout/grid/grid_layout_algorithm.cc:1192-1262"),
    ("grid_lanes_layout", "grid_tracks", "core/layout/grid_lanes/grid_lanes_layout_algorithm.cc:2595-2656,2884-2916"),
    ("inline_layout", "line_layout", "core/layout/inline/inline_layout_algorithm.cc:1240-1251"),
    ("inline_layout", "inline_runs", "core/layout/inline/text_fit_utils.cc"),
    ("inline_formatting", "inline_runs", "core/layout/inline/inline_node.cc:298-314"),
    ("line_layout", "inline_runs", "core/layout/inline/line_breaker.cc:ShapeText"),
    ("inline_layout", "inline_formatting", "core/layout/inline/inline_node.cc:637,1106,1932-1942,2339"),
    ("block_layout", "block_flow", "core/layout/block_node.cc:186-210,538-560,1491-1500"),
    // Anonymous column boxes also use BlockLayoutAlgorithm.
    ("out_of_flow", "simplified_oof", "core/layout/out_of_flow_layout_part.cc:2873-2944"),
    ("multicol_layout", "column_content", "core/layout/column_layout_algorithm.cc:432-448,935-948,1628-1642"),
    ("column_content", "block_flow", "core/layout/column_layout_algorithm.cc:446,944,1638"),
    ("paged_layout", "page_container", "core/layout/paginated_root_layout_algorithm.cc:200-292"),
    ("paged_layout", "page_area", "core/layout/page_border_box_layout_algorithm.cc:27-47"),
    ("page_area", "block_flow", "core/layout/page_border_box_layout_algorithm.cc:42-46"),
    ("table_layout", "table_section", "core/layout/table/table_layout_algorithm.cc:1251,1341"),
    ("table_layout", "table_row", "core/layout/block_node.cc:161-166"),
];

/// Names in `crates/layout` that match the adapter patterns but name a
/// font_engine service Layout implements, not a Layout adapter layer.
const LAYOUT_ADAPTER_NAME_ALLOWANCES: &[&str] = &[
    // platform/text/hyphenation.h Hyphenation, which the layout environment
    // supplies from the embedder's provider (text_break hyphenation).
    "HyphenationBackend",
    // platform/fonts/shaping/shaping_line_breaker.h ShapeCallback, which
    // LineBreaker implements (core/layout/inline/line_breaker.cc).
    "ShapeLineBackend",
];

/// Whether `layout::<segment>` may be named outside `crates/layout`.
fn layout_item_allowed(segment: &str, in_test: bool) -> bool {
    LAYOUT_DOORS.contains(&segment) || LAYOUT_TOPICS.contains(&segment) || (in_test && segment == "testing")
}

/// The package name and production (normal and build) path dependencies of
/// the manifest in `dir`; dev-dependencies are left out.
fn production_path_deps(dir: &Path) -> (Option<String>, Vec<PathBuf>) {
    let Ok(text) = std::fs::read_to_string(dir.join("Cargo.toml")) else { return (None, Vec::new()) };
    let mut name = None;
    let mut section = String::new();
    let mut deps = Vec::new();
    for raw in text.lines() {
        let line = strip_comment(raw).trim();
        if line.starts_with('[') {
            section = line.to_owned();
            continue;
        }
        if section == "[package]" && name.is_none() {
            name = quoted_value(line, "name");
        }
        if is_dependency_section(&section) {
            if let Some(path) = quoted_value(line, "path") {
                deps.push(normalize(&dir.join(path)));
            }
        }
    }
    (name, deps)
}

/// Whether `file` is a module its parent declares under `#[cfg(test)]`
/// (`#[cfg(test)] mod test_thread;` in `lib.rs`), so all of it is test code.
fn declared_under_cfg_test(file: &Path) -> bool {
    let Some(stem) = file.file_stem().and_then(|stem| stem.to_str()) else { return false };
    if matches!(stem, "mod" | "lib" | "main") {
        return false;
    }
    let Some(dir) = file.parent() else { return false };
    let mut parents = vec![dir.join("lib.rs"), dir.join("main.rs"), dir.join("mod.rs")];
    if let (Some(up), Some(name)) = (dir.parent(), dir.file_name()) {
        parents.push(up.join(format!("{}.rs", name.to_string_lossy())));
    }
    let declaration = format!("mod {stem};");
    parents.iter().filter_map(|parent| std::fs::read_to_string(parent).ok()).any(|text| {
        let lines: Vec<&str> = text.lines().map(|line| line.split("//").next().unwrap_or("").trim()).collect();
        lines.iter().enumerate().any(|(index, code)| {
            (*code == declaration || code.ends_with(&format!(" {declaration}")))
                && lines[..index]
                    .iter()
                    .rev()
                    .find(|line| !line.is_empty())
                    .is_some_and(|line| line.contains("#[cfg(test)]"))
        })
    })
}

/// The Layout engine's doors (AGENTS.md 1.3 Layout):
///
/// (a) outside `crates/layout/**`, Rust source names the `layout` facade
///     only through `LAYOUT_DOORS` and `LAYOUT_TOPICS`, and `layout::testing`
///     from test code (the rules of `paint_three_doors`; a module its parent
///     declares under `#[cfg(test)]` is test code, and a test may link the
///     facade with `use layout as _;`). No outside manifest has a production
///     edge (normal or build dependency) to `layout_base`, a query or an algorithm
///     package; dev-dependencies are exempt, as in
///     `crates/layout/layout/tests/dependency_boundary.rs`;
/// (b) `crates/layout` declares no adapter layer: no `*Backend`, `*Adapter`,
///     `*Collaborators` or `Production*` names beyond
///     `LAYOUT_ADAPTER_NAME_ALLOWANCES`, and no `adapter` module;
/// (c) every package under `crates/layout` is the facade, `layout_base`, a
///     Layout algorithm, an object or query service, or a shared value root.
///     The shared roots name only each other,
///     `layout_base` names only the shared roots. Algorithms and services
///     may name `layout_base`, shared roots and the specific children in
///     `LAYOUT_PACKAGE_EDGES`.
///     Only the facade assembles them. Other dependencies of algorithms
///     and services must be ladder roots.
#[test]
fn layout_three_doors() {
    let family_root = normalize(&root().join("crates/layout"));
    let tiers = tiers();
    let mut violations = Vec::new();

    let mut family_manifests = Vec::new();
    manifests_under(&family_root, &mut family_manifests);
    let family: BTreeMap<PathBuf, String> = family_manifests
        .iter()
        .map(|manifest| (normalize(manifest.parent().unwrap()), manifest_path_deps(manifest).0))
        .collect();
    assert!(
        family.values().any(|name| name == LAYOUT_FACADE),
        "crates/layout has no `layout` facade package"
    );
    let layout_engine = engine_packages("Layout");
    let is_algo = |name: &str| name.starts_with("layout_algo_")
        || matches!(name, "inline_layout" | "inline_formatting" | "line_layout" | "inline_runs" | "grid_tracks" | "block_layout" | "block_flow" | "multicol_layout" | "column_content" | "simplified_oof" | "paged_layout" | "page_container" | "page_area" | "fieldset_layout" | "flex_layout" | "grid_layout" | "grid_lanes_layout" | "mathml_layout" | "replaced_layout" | "table_layout" | "table_row" | "table_section");
    let is_service = |name: &str| {
        LAYOUT_QUERIES.contains(&name) || LAYOUT_OBJECT_SERVICES.contains(&name)
            || LAYOUT_PAINT_SERVICES.contains(&name)
    };
    let is_internal = |name: &str| name == LAYOUT_BASE || is_algo(name) || is_service(name);

    // (c) Classification and production edges inside the family.
    for name in family.values() {
        let name = name.as_str();
        if name != LAYOUT_FACADE && !is_internal(name) && !LAYOUT_SHARED_ROOTS.contains(&name) {
            violations.push(format!(
                "{name}: neither the facade, layout_base, an algorithm, a service nor a shared root"
            ));
        }
        if (name == LAYOUT_FACADE || is_internal(name)) && !layout_engine.contains(&name) {
            violations.push(format!("{name}: not a Layout package in ENGINES"));
        }
    }
    let mut used_edges = BTreeSet::new();
    for (dir, from) in &family {
        let from = from.as_str();
        if from == LAYOUT_FACADE {
            for dep in production_path_deps(dir).1 {
                if let Some(name) = family.get(&dep) {
                    if matches!(name.as_str(), "inline_formatting" | "line_layout" | "inline_runs") {
                        violations.push(format!("layout -> {name}: use the inline_layout branch exports"));
                    }
                    if matches!(name.as_str(), "scroll_markers" | "scroll_timelines") {
                        violations.push(format!("layout -> {name}: use the scroll_queries branch exports"));
                    }
                    if name == "block_flow" {
                        violations.push(format!("layout -> {name}: use the block_layout branch exports"));
                    }
                    if matches!(name.as_str(), "page_container" | "page_area") {
                        violations.push(format!("layout -> {name}: use the paged_layout branch exports"));
                    }
                    if name == "simplified_oof" {
                        violations.push(format!("layout -> {name}: use the out_of_flow branch exports"));
                    }
                    if name == "column_content" {
                        violations.push(format!("layout -> {name}: use the multicol_layout branch exports"));
                    }
                    if name == "shape_outside" {
                        violations.push(format!("layout -> {name}: use the float_placement branch exports"));
                    }
                    if matches!(name.as_str(), "table_row" | "table_section") {
                        violations.push(format!("layout -> {name}: use the table_layout branch exports"));
                    }
                    if matches!(name.as_str(), "layout_algo_svg_text" | "layout_algo_svg_text_attributes") {
                        violations.push(format!("layout -> {name}: use the layout_algo_svg branch exports"));
                    }
                }
            }
            continue;
        }
        for dep in production_path_deps(dir).1 {
            let Some(to) = family.get(&dep) else {
                // Outside the family, algorithms and services name only ladder roots.
                let to = production_path_deps(&dep).0.unwrap_or_else(|| dep.display().to_string());
                if (is_algo(from) || is_service(from)) && !matches!(tiers.get(to.as_str()), Some(Tier::Root(_))) {
                    violations.push(format!(
                        "{from} -> {to}: algorithms and services may only name ladder roots outside Layout"
                    ));
                }
                continue;
            };
            let to = to.as_str();
            let ok = if to == LAYOUT_FACADE {
                false
            } else if LAYOUT_SHARED_ROOTS.contains(&from) || from == LAYOUT_BASE {
                LAYOUT_SHARED_ROOTS.contains(&to)
            } else if is_service(from) || is_algo(from) {
                if to == LAYOUT_BASE || LAYOUT_SHARED_ROOTS.contains(&to) {
                    true
                } else if let Some(entry) = LAYOUT_PACKAGE_EDGES.iter().find(|(f, t, _)| *f == from && *t == to) {
                    used_edges.insert((entry.0, entry.1));
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if !ok {
                violations.push(format!(
                    "{from} -> {to}: shared roots and layout_base name only shared roots; algorithms and services name \
                     layout_base, shared roots and LAYOUT_PACKAGE_EDGES. No internal package names the \
                     facade"
                ));
            }
        }
    }
    for (from, to, _) in LAYOUT_PACKAGE_EDGES {
        if !used_edges.contains(&(*from, *to)) {
            violations.push(format!("stale LAYOUT_PACKAGE_EDGES entry {from} -> {to}: remove it"));
        }
    }

    // (a) Outside manifests: no production edge to an internal package;
    // outside source: the facade only through its doors and topics.
    let mut manifests = Vec::new();
    for top in ["crates", "apps", "devtools", "tools"] {
        manifests_under(&root().join(top), &mut manifests);
    }
    let mut found = Vec::new();
    for manifest in manifests {
        let dir = normalize(manifest.parent().unwrap());
        if dir.starts_with(&family_root) {
            continue;
        }
        let (from, all_deps) = manifest_path_deps(&manifest);
        for to in production_path_deps(&dir).1.iter().filter_map(|dep| family.get(dep)) {
            if is_internal(to.as_str()) {
                violations.push(format!(
                    "{from} -> {to}: outside crates/layout, depend on the `layout` facade or a shared root \
                     (dev-dependencies excepted)"
                ));
            }
        }
        if !all_deps.iter().filter_map(|dep| family.get(dep)).any(|to| to == LAYOUT_FACADE) {
            continue;
        }
        let mut files = Vec::new();
        crate_rust_files(&dir, &mut files);
        for file in files {
            let test_module = declared_under_cfg_test(&file);
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            let test_file = test_module
                || file.components().any(|c| c.as_os_str() == "tests")
                || name == "tests.rs"
                || name.ends_with("_tests.rs")
                || name.ends_with("_test.rs");
            let allowed = |segment: &str, in_test: bool| layout_item_allowed(segment, in_test || test_module);
            let mut file_found = Vec::new();
            check_facade_names(&file, LAYOUT_FACADE, &allowed, &mut file_found);
            // A test binary may link the facade (the layout objects DOM
            // retains) without naming an item.
            file_found.retain(|entry| !(test_file && entry.ends_with(": use layout as _")));
            found.extend(file_found);
        }
    }
    if !found.is_empty() {
        violations.push(format!(
            "outside crates/layout, name the layout facade only through its doors (layout::{{{}}}) and topics \
             (layout::{{{}}}::..; layout::testing only in tests):",
            LAYOUT_DOORS.join(", "),
            LAYOUT_TOPICS.join(", ")
        ));
        violations.extend(found);
    }

    // (b) No adapter names and no adapter module in the family.
    let mut files = Vec::new();
    all_rust_files(&family_root, &mut files);
    for file in files {
        let relative = file
            .strip_prefix(&family_root)
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if relative.split('/').any(|part| part == "adapter" || part == "adapter.rs") {
            violations.push(format!("{}: no `adapter` module in crates/layout", file.display()));
        }
        let text = std::fs::read_to_string(&file).expect("read Rust source");
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let tokens: Vec<&str> =
                code.split(|c: char| !is_ident_char(c)).filter(|token| !token.is_empty()).collect();
            for (index, token) in tokens.iter().enumerate() {
                if *token == "mod" && tokens.get(index + 1) == Some(&"adapter") {
                    violations.push(format!("{}:{}: no `adapter` module in crates/layout", file.display(), number + 1));
                }
                let production = token
                    .strip_prefix("Production")
                    .and_then(|rest| rest.chars().next())
                    .is_some_and(char::is_uppercase);
                let adapter = token.ends_with("Backend")
                    || token.ends_with("Adapter")
                    || token.ends_with("Collaborators")
                    || production;
                if adapter && !LAYOUT_ADAPTER_NAME_ALLOWANCES.contains(token) {
                    violations.push(format!(
                        "{}:{}: `{token}`: no backend / adapter / collaborator / Production names in \
                         crates/layout; name the Blink class",
                        file.display(),
                        number + 1
                    ));
                }
            }
        }
    }

    assert!(violations.is_empty(), "Layout three doors (AGENTS.md 1.3 Layout):\n{}", violations.join("\n"));
}

/// Root items of the `font_engine` facade other engines may name (AGENTS.md
/// 1.4 font_engine): the engine (its doors `Apply`, `Query` and the `&mut`
/// shaping and metrics calls are methods on it), its shared handle, the
/// read view, the per-frame metrics and the values the doors return.
const FONT_DOORS: &[&str] =
    &["FontEngine", "FontEngineHandle", "FontEngineQuery", "FontEngineMetrics", "FontCompute", "FontPending", "FontError"];

/// Topic modules of the `font_engine` facade: the `Apply` input, the
/// shaping results, the FontDescription values, the system-font requests
/// and typed settings, and the embedder services.
const FONT_TOPICS: &[&str] = &["mutation", "shaping", "description", "system", "embedder"];

const FONT_FACADE: &str = "font_engine";

/// Filename suffixes of Blink's per-platform font sources
/// (`font_cache_win.cc`, `font_platform_data_mac.mm`, ...). Their modules
/// are font_engine internals; others reach them through the `system` topic.
const FONT_PLATFORM_SUFFIXES: &[&str] = &["_win", "_mac", "_linux", "_android", "_fuchsia", "_ios", "_apple"];

/// Whether `font_engine::<segment>` may be named outside `crates/text/font_engine`.
fn font_item_allowed(segment: &str, in_test: bool) -> bool {
    FONT_DOORS.contains(&segment) || FONT_TOPICS.contains(&segment) || (in_test && segment == "testing")
}

/// Every symbol `file` exports with `#[no_mangle]` / `#[unsafe(no_mangle)]`
/// or `#[export_name]`, with its line, and every line that opens an
/// `extern "Rust"` import block.
fn link_symbols(file: &Path) -> (Vec<(usize, String)>, Vec<usize>) {
    let text = std::fs::read_to_string(file).expect("read Rust source");
    let lines: Vec<&str> = text.lines().map(|line| line.split("//").next().unwrap_or("")).collect();
    let mut exports = Vec::new();
    let mut imports = Vec::new();
    for (index, code) in lines.iter().enumerate() {
        if code.contains("no_mangle") || code.contains("export_name") {
            let name = lines[index..].iter().take(4).find_map(|line| {
                let at = line.find("fn ")?;
                let name: String = line[at + 3..].chars().take_while(|&c| is_ident_char(c)).collect();
                (!name.is_empty()).then_some(name)
            });
            exports.push((index + 1, name.unwrap_or_default()));
        }
        let compact: String = code.split_whitespace().collect::<Vec<_>>().join(" ");
        if compact.contains("extern \"Rust\" {") || compact.ends_with("extern \"Rust\"") {
            imports.push(index + 1);
        }
    }
    (exports, imports)
}

/// The font engine's doors (AGENTS.md 1.4 font_engine):
///
/// (a) outside `crates/text/font_engine`, Rust source names the `font_engine`
///     facade only through `FONT_DOORS` and `FONT_TOPICS`, and
///     `font_engine::testing` from test code (the rules of
///     `layout_three_doors`);
/// (b) no hidden link edge: `font_engine` and `text_break` neither export a
///     `#[no_mangle]` symbol nor declare an `extern "Rust"` import block (a
///     Blink call between platform/fonts and core is a direct call through
///     the doors, or an injected embedder service), and no outside
///     `extern "Rust"` block declares a symbol either of them exports;
/// (c) font_engine's per-platform modules (`font_cache_win`, ...) are named
///     only inside `crates/text/font_engine`;
/// (d) The platform/text roots share `text_properties`. Font contracts
///     can name properties without depending on segmentation. The font
///     implementation may name both the contracts and `text_break`.
#[test]
fn font_engine_three_doors() {
    let font_dir = normalize(&root().join("crates/text/font_engine"));
    let contracts_dir = normalize(&root().join("crates/text/font_contracts"));
    let properties_dir = normalize(&root().join("crates/text/text_properties"));
    let text_break_dir = normalize(&root().join("crates/text/text_break"));
    let tiers = tiers();
    let mut violations = Vec::new();

    // These consumers retain font values and injected services. None
    // needs to construct a font resolver, shaper or outline backend.
    for path in [
        "crates/dom/dom_node",
        "crates/layout/paint_input_types",
        "crates/layout/layout_style",
        "crates/graphics/canvas/canvas_2d",
        "crates/paint/prepaint/paint_properties",
    ] {
        if production_path_deps(&root().join(path)).1.contains(&font_dir) {
            violations.push(format!("{path} -> font_engine: use font_contracts"));
        }
    }

    // SVG scope identity is a value, shared without pulling a concrete
    // ComputedStyle (and its resident layout font) into paint records.
    let layout_style = normalize(&root().join("crates/layout/layout_style"));
    if production_path_deps(&root().join("crates/layout/paint_input_types")).1.contains(&layout_style) {
        violations.push("paint_input_types -> layout_style: share CSS values via style_values".to_owned());
    }

    // (d) Contracts stay below the font implementation.
    for (name, dir, allowed) in [
        (FONT_FACADE, &font_dir, &["text_break", "font_contracts"][..]),
        ("font_contracts", &contracts_dir, &["text_properties"][..]),
        ("text_break", &text_break_dir, &["text_properties"][..]),
        ("text_properties", &properties_dir, &[][..]),
    ] {
        if tiers.get(name) != Some(&Tier::Root(Root::Platform)) {
            violations.push(format!("{name}: must be a Platform root in ROOTS"));
        }
        for dep in production_path_deps(dir).1 {
            let to = production_path_deps(&dep).0.unwrap_or_else(|| dep.display().to_string());
            let ok = allowed.contains(&to.as_str()) || tiers.get(to.as_str()) == Some(&Tier::Root(Root::Base));
            if !ok {
                violations.push(format!(
                    "{name} -> {to}: expected a Base root or one of {allowed:?}"
                ));
            }
        }
    }

    // (b) Inside: no link-time exports or imports.
    let mut exported = BTreeSet::new();
    let mut platform_modules = BTreeSet::new();
    for dir in [&font_dir, &contracts_dir, &text_break_dir, &properties_dir] {
        let mut files = Vec::new();
        all_rust_files(dir, &mut files);
        for file in files {
            let (exports, imports) = link_symbols(&file);
            for (line, name) in exports {
                violations.push(format!(
                    "{}:{line}: `{name}` is exported with no_mangle / export_name; call it through a door or topic",
                    file.display()
                ));
                exported.insert(name);
            }
            for line in imports {
                violations.push(format!(
                    "{}:{line}: extern \"Rust\" import block; pass the service in (Blink's FontSelector is a \
                     constructor argument), never link to a higher crate",
                    file.display()
                ));
            }
            if dir == &font_dir {
                let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
                if FONT_PLATFORM_SUFFIXES.iter().any(|suffix| stem.ends_with(suffix)) {
                    platform_modules.insert(stem);
                }
            }
        }
    }

    // (a), (b), (c) Outside.
    let mut manifests = Vec::new();
    for top in ["crates", "apps", "devtools", "tools"] {
        manifests_under(&root().join(top), &mut manifests);
    }
    let mut found = Vec::new();
    for manifest in manifests {
        let dir = normalize(manifest.parent().unwrap());
        if dir.starts_with(&font_dir) || dir.starts_with(&text_break_dir) || dir.starts_with(&properties_dir) {
            continue;
        }
        let names_font = manifest_path_deps(&manifest).1.iter().any(|dep| dep == &font_dir);
        let mut files = Vec::new();
        crate_rust_files(&dir, &mut files);
        for file in files {
            let text = std::fs::read_to_string(&file).expect("read Rust source");
            let code: Vec<&str> = text.lines().map(|line| line.split("//").next().unwrap_or("")).collect();
            // (c)
            for (number, line) in code.iter().enumerate() {
                let tokens = line.split(|c: char| !is_ident_char(c));
                for token in tokens.filter(|token| platform_modules.contains(*token)) {
                    violations.push(format!(
                        "{}:{}: `{token}` is a font_engine platform module; name font_engine::system instead",
                        file.display(),
                        number + 1
                    ));
                }
            }
            // (b) An outside import block naming a font_engine export.
            let (_, imports) = link_symbols(&file);
            for start in imports {
                for (offset, line) in code[start - 1..].iter().enumerate() {
                    if let Some(at) = line.find("fn ") {
                        let name: String = line[at + 3..].chars().take_while(|&c| is_ident_char(c)).collect();
                        if exported.contains(&name) {
                            violations.push(format!(
                                "{}:{}: `{name}` links into font_engine / text_break internals; use its topic",
                                file.display(),
                                start + offset
                            ));
                        }
                    }
                    if line.contains('}') {
                        break;
                    }
                }
            }
            // (a)
            if !names_font {
                continue;
            }
            let test_module = declared_under_cfg_test(&file);
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            let test_file = test_module
                || file.components().any(|c| c.as_os_str() == "tests")
                || name == "tests.rs"
                || name.ends_with("_tests.rs")
                || name.ends_with("_test.rs");
            let allowed = |segment: &str, in_test: bool| font_item_allowed(segment, in_test || test_module);
            let mut file_found = Vec::new();
            check_facade_names(&file, FONT_FACADE, &allowed, &mut file_found);
            file_found.retain(|entry| !(test_file && entry.ends_with(": use font_engine as _")));
            found.extend(file_found);
        }
    }
    if !found.is_empty() {
        violations.push(format!(
            "outside crates/text/font_engine, name the font_engine facade only through its doors \
             (font_engine::{{{}}}) and topics (font_engine::{{{}}}::..; font_engine::testing only in tests):",
            FONT_DOORS.join(", "),
            FONT_TOPICS.join(", ")
        ));
        violations.extend(found);
    }

    assert!(violations.is_empty(), "font_engine doors (AGENTS.md 1.4 font_engine):\n{}", violations.join("\n"));
}

#[path = "ladder/loader.rs"]
mod loader;
#[path = "ladder/page.rs"]
mod page;

/// Check every package in the assembly tree, including nested branches.
/// Only the family assembly may select both Fetch and the default decoder.
#[test]
fn loader_three_doors() {
    let loader_root = normalize(&root().join("crates/loader"));
    let web_font = normalize(&root().join("crates/text/web_font"));
    let expected: BTreeMap<_, _> = loader::PACKAGES.iter().copied()
        .map(|(path, name)| (loader_root.join(path), name.to_owned()))
        .collect();
    let mut manifests = Vec::new();
    for top in ["crates", "apps", "devtools", "tools"] {
        manifests_under(&root().join(top), &mut manifests);
    }
    let mut found = BTreeMap::new();
    let mut violations = Vec::new();
    for manifest in manifests {
        let dir = normalize(manifest.parent().unwrap());
        let (from, deps) = manifest_path_deps(&manifest);
        let inside = dir.starts_with(&loader_root);
        if inside {
            found.insert(dir, from.clone());
        }
        // Only DecodeEngine's standalone constructors select the WOFF codec.
        if (inside || from == "web_font_base") && from != "decoder"
            && deps.contains(&web_font) {
            violations.push(format!("{from} -> web_font"));
        }
        for dep in deps.iter().filter(|dir| dir.starts_with(&loader_root)) {
            let Some(to) = expected.get(dep) else { continue };
            let allowed = if inside {
                match from.as_str() {
                    "loader" => matches!(to.as_str(),
                        "frame" | "load_loop" | "loader_contracts" |
                        "document_loader" | "document_state" | "decoder" | "decode_contracts" |
                        "fetcher" | "resources" | "document_fetch" | "transport" | "html_parser" | "image_codec"),
                    "html_parser" => matches!(to.as_str(),
                        "document_parser" | "dom_parser" | "parser_contracts" | "html"),
                    "dom_parser" => matches!(to.as_str(), "parser_contracts" | "html" | "xml_parser"),
                    "document_parser" => matches!(to.as_str(),
                        "parser_contracts" | "html" | "xml_parser"),
                    "html" => matches!(to.as_str(), "html_scanner" | "tokenizer" | "parser_contracts"),
                    "html_scanner" => matches!(to.as_str(), "tokenizer" | "parser_contracts"),
                    "tokenizer" => matches!(to.as_str(), "html_input" | "html_tokens"),
                    "xml_parser" => to == "parser_contracts",
                    "frame" => matches!(to.as_str(),
                        "frame_contracts" | "load_loop" | "loader_contracts" | "document_loader" |
                        "document_state" | "document_parser" | "resources" | "url_loader"),
                    "frame_contracts" => matches!(to.as_str(),
                        "loader_contracts" | "document_state" | "resources" | "url_loader"),
                    "load_loop" => matches!(to.as_str(),
                        "loader_contracts" | "document_state" | "resources" | "url_loader"),
                    "loader_contracts" => matches!(to.as_str(),
                        "document_state" | "resources" | "url_loader"),
                    "document_loader" => matches!(to.as_str(),
                        "document_state" | "parser_contracts" | "resources" | "url_loader"),
                    "document_state" => matches!(to.as_str(),
                        "parser_contracts" | "resources" | "url_loader"),
                    "fetcher" => matches!(to.as_str(),
                        "resources" | "decode_contracts" | "image_codec" | "url_loader"),
                    "resources" => matches!(to.as_str(),
                        "resource_load" | "decode_contracts" | "image_codec" | "url_loader"),
                    "document_fetch" => matches!(to.as_str(), "resources" | "decode_contracts" | "url_loader"),
                    "resource_load" | "file_url" => to == "url_loader",
                    "transport" => matches!(to.as_str(),
                        "url_loader" | "cookies" | "filename" | "file_url" | "data_url" | "http_client" | "xhr" | "cors"),
                    "http_client" => matches!(to.as_str(),
                        "url_loader" | "cookies" | "cors" | "http_exchange" | "websocket" | "native_websocket"),
                    "http_exchange" => matches!(to.as_str(), "url_loader" | "cookies" | "cors"),
                    "xhr" => matches!(to.as_str(),
                        "xhr_contracts" | "http_client" | "url_loader" | "websocket" |
                        "cookies" | "cors" | "data_url"),
                    "xhr_contracts" => matches!(to.as_str(), "url_loader" | "cookies" | "websocket"),
                    "cors" | "data_url" => to == "url_loader",
                    "websocket" => to == "url_loader",
                    "native_websocket" => matches!(to.as_str(), "websocket" | "cookies"),
                    "decoder" => matches!(to.as_str(),
                        "decode_contracts" | "image_codec" | "bitmap" | "document_images"),
                    "bitmap" => matches!(to.as_str(), "decode_contracts" | "image_codec"),
                    "document_images" => to == "decode_contracts",
                    "image_decoders" => matches!(to.as_str(), "image_codec" | "avif_decoder"),
                    "decode_contracts" | "avif_decoder" => to == "image_codec",
                    _ => false,
                }
            } else {
                matches!(to.as_str(), "loader" | "html_parser" | "image_decoders")
            };
            if !allowed {
                violations.push(format!("{from} -> {to}"));
            }
        }
    }
    assert_eq!(found, expected, "update the Loader assembly tree and dependency rules");
    let members: BTreeSet<_> = workspace_members().into_iter()
        .filter(|dir| dir.starts_with(&loader_root)).collect();
    assert_eq!(members, expected.into_keys().collect(), "unregistered Loader package");
    assert!(violations.is_empty(), "Loader doors (AGENTS.md 1.3 Loader):\n{}", violations.join("\n"));
}

/// foundation (crates/base) holds Blink platform/wtf and heap, and the Blink
/// platform geometry and graphics values every tier names (LayoutUnit,
/// PhysicalRect, Length and calc(), Color, TransformOperations). Values one
/// engine owns live in that engine; values several engines above the platform
/// share live in a named value root (weborigin, style_values, dom_values, gfx).
/// A new foundation module needs a deliberate entry here.
const FOUNDATION_MODULES: &[&str] = &[
    "atomic_string", "begin_frame", "blink_geometry", "blink_string", 
    "calculation_expression_node", "calculation_operator", "calculation_value", 
    "canvas_child_paint_state", "casting", "clear_collection_scope", "color", 
    "compositor_element_id", "cpp_ostream", "disallow_new_wrapper", 
    "display_adjustment_context", "dynamic_range_limit", "evaluation_input", "gc_heap", 
    "gc_member", "graphics_enums", "graphics_types", "hanging_punctuation", 
    "hash_containers", "hash_functions", "heap_hash_containers", "heap_vector", 
    "identity_hash", "image_animation_enum", "infinite_int_rect", "keywords", 
    "language", "layout_boundary_geometry", "layout_boundary_style", 
    "layout_boundary_transform", "layout_features", "layout_hit_test", "length", 
    "length_box", "length_functions", "length_point", "length_size", 
    "lifecycle_invalidation", "math_functions", "math_transform", "native_path", 
    "nullable_utf16_string", "number_conversion", "overlay_scrollbar_clip_behavior", 
    "overscroll", "paint_invalidation_reason", "paint_property_update_reason", 
    "paint_rect", "path_forward", "physical_conversions", "physical_rect", 
    "pod_interval_tree", "qualified_name", "range_geometry", "rapidhash", 
    "resolved_underline_position", "scoped_refptr", "scrollbar_part", 
    "scrollbar_theme_settings", "shape_path", "string_statics", "string_view", 
    "svg_path_byte_stream", "svg_path_string_source", "text", "text_decoration_geometry", "text_offset_map", 
    "text_position", "threading_traits", "touch_action", "transform_operation_type", 
    "transform_operations", "unicode", "unique_object_id", "unsupported_layout", 
    "values_equivalent", "vector_ext", "wtf_size_t", "wtf_uchar",
];

#[test]
fn foundation_holds_only_base_values() {
    let lib = std::fs::read_to_string(root().join("crates/base/foundation/src/lib.rs")).expect("read foundation lib.rs");
    let mut found: Vec<String> = lib
        .lines()
        .filter_map(|line| line.strip_prefix("pub mod ").or_else(|| line.strip_prefix("mod ")))
        .map(|rest| rest.trim_end_matches(';').trim().to_string())
        .collect();
    found.sort();
    found.dedup();
    let extra: Vec<_> = found.iter().filter(|m| !FOUNDATION_MODULES.contains(&m.as_str())).collect();
    assert!(
        extra.is_empty(),
        "new foundation modules {extra:?}: move engine values to their engine or a named value root, or list them in FOUNDATION_MODULES"
    );
}

/// The Page's rendering lifecycle has one home: page/lifecycle.rs and its
/// step modules (page/lifecycle/). Only they run Paint's or Layout's
/// lifecycle updates. DocumentEngines::Layout() borrows an engine. Calls
/// on that engine advance the lifecycle. Other Page code may send inputs.
#[test]
fn browser_runs_rendering_updates_only_from_page_lifecycle() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read browser src").flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let src = root().join("crates/browser/browser/src");
    let mut files = Vec::new();
    walk(&src, &mut files);
    let mut offenders = Vec::new();
    for path in files {
        let relative = path.strip_prefix(&src).unwrap().to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
        if relative == "page/lifecycle.rs" || relative.starts_with("page/lifecycle/") || relative.contains("test") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        for marker in [
            "PaintUpdateInput", "LayoutDocumentWithEngine", "FrameUpdate::PreparePaint",
            "FrameUpdate::ScrollPaint", "FrameUpdate::PaintInputs", "layout.Layout()", ".Layout();",
            ".Layout().updated", ".Layout().laid_out", ".Layout().font_pending",
        ] {
            // Cited exception: clipboard markup sanitization lays out its own
            // inert Document (Blink CreateSanitizedFragmentFromMarkupWithContext
            // runs UpdateStyleAndLayout on a staging Document, not a frame).
            if marker != "PaintUpdateInput" && relative == "markup_sanitization.rs" {
                continue;
            }
            if text.contains(marker) {
                offenders.push(format!("{relative}: {marker}"));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "rendering lifecycle updates outside page/lifecycle: {offenders:?}"
    );
}

/// Rust source of `crates/browser/browser/src` outside test files, as
/// (relative path, text with `//` comments removed).
fn browser_page_sources() -> Vec<(String, String)> {
    let src = root().join("crates/browser/browser/src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    files.sort();
    let mut out = Vec::new();
    for path in files {
        let relative = path.strip_prefix(&src).unwrap().to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
        if relative.contains("test") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        let code: Vec<&str> = text.lines().map(strip_rust_line_comment).collect();
        out.push((relative, code.join("\n")));
    }
    out
}

/// `line` without its trailing `//` comment (a `//` inside a string literal
/// is kept; the char literal `'"'` does not open a string).
fn strip_rust_line_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_string = false;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' if in_string => index += 1,
            b'"' if !in_string && index > 0 && bytes[index - 1] == b'\'' && bytes.get(index + 1) == Some(&b'\'') => {}
            b'"' => in_string = !in_string,
            b'/' if !in_string && bytes.get(index + 1) == Some(&b'/') => return &line[..index],
            _ => {}
        }
        index += 1;
    }
    line
}

/// Whether `code` names `needle` as a whole identifier (or path) token: no
/// identifier character directly before or after it.
fn names_identifier(code: &str, needle: &str) -> bool {
    code.match_indices(needle).any(|(at, _)| {
        let before = code[..at].chars().next_back();
        let after = code[at + needle.len()..].chars().next();
        !before.is_some_and(is_ident_char) && !after.is_some_and(is_ident_char)
    })
}

/// Whether `code` reads the field `field` (`.field` not followed by an
/// identifier character).
fn reads_field(code: &str, field: &str) -> bool {
    let needle = format!(".{field}");
    code.match_indices(&needle).any(|(at, _)| !code[at + needle.len()..].chars().next().is_some_and(is_ident_char))
}

/// The lines of the brace block opened on `lines[start]` (or the first line
/// after it holding `{`), up to its closing brace.
fn brace_block<'a>(lines: &[&'a str], start: usize) -> Vec<&'a str> {
    let mut depth = 0i32;
    let mut opened = false;
    let mut out = Vec::new();
    for line in &lines[start..] {
        out.push(*line);
        for c in line.chars() {
            match c {
                '{' => {
                    depth += 1;
                    opened = true;
                }
                '}' => depth -= 1,
                ';' if !opened => return out,
                _ => {}
            }
        }
        if opened && depth <= 0 {
            break;
        }
    }
    out
}

/// The retired frame-model names stay gone. The Page has three state
/// concepts, as Blink's Page / LocalFrame / Document: `PageState`, each
/// `LocalFrame` under the Page (including its root), and each frame's document and engines,
/// which a navigation replaces. No runtime/domain wrapper, page-service bag,
/// "for new document" rebuild path or page-owner rebinding may come back.
#[test]
fn browser_frame_model_names_no_retired_concepts() {
    const RETIRED: &[(&str, &str)] = &[
        ("LocalFrameRuntime", "LocalFrame owns its engine slots"),
        ("FrameLoaderFactory", "each LocalFrame initializes its own loader"),
        ("IFrameAttachmentEngine", "a child initializes its loader independently of the parent"),
        ("PageLoader", "Page binds the selected fetcher and decoder directly"),
        ("LocalFrameDomain", "the Page owns the main frame and each frame owns its children"),
        ("FrameDocument", "LocalFrame holds document, style, layout and animation directly"),
        ("FrameTree", "reach the frame hierarchy through PageState::MainFrame()"),
        ("local_frames", "the Page owns only the root and a weak lookup index"),
        ("PageDomainServices", "page-level services are PageState fields"),
        ("ForNewDocument", "a navigation replaces the frame's DocumentEngines; the Page state is not rebuilt"),
        ("LocalFramePageOwner::Rebind", "a LocalFrame's PageState owner is fixed for the Page's life"),
        ("PageInteraction", "each frame's Interaction is attached through InteractionEngine::Attach; its Window lends script per turn (WithFrameTurn)"),
        ("PageScripts", "the main frame's Window is LocalFrame::DomWindow, like every frame's"),
        ("FrameWindow", "a frame's Window is the LocalDOMWindow WindowAgent::InitializeWindow creates"),
        ("DispatchHost", "a frame turn lends its Window's ScriptState as TurnScope::script"),
        ("NativeEventHandlerHostState", "EventHandler timers post on the frame's FrameScheduler"),
        ("NativeFocusFrame", "focus frames are Interaction's FocusPage"),
        ("FrameDocumentRef", "an owner bound to one Document uses WeakDocument to resolve its current frame"),
        ("PrepareMainDocument", "the main frame prepares its Documents through LocalFrame::PrepareDocument, as every frame does"),
        ("CreateMainFrameDocument", "the main frame prepares its Documents through LocalFrame::PrepareDocument, as every frame does"),
        ("PublishChildHistory", "a subframe commit is LocalFrame::DidCommitSubframeHistory through its SubframeWebClient"),
    ];
    let mut offenders = Vec::new();
    for (relative, code) in browser_page_sources() {
        for (name, why) in RETIRED {
            if names_identifier(&code, name) {
                offenders.push(format!("{relative}: {name} ({why})"));
            }
        }
        // A `Rebind` method declared on LocalFramePageOwner, however it is called.
        let lines: Vec<&str> = code.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            let trimmed = line.trim_start();
            if (trimmed.starts_with("impl LocalFramePageOwner") || trimmed.starts_with("impl super::local_frame::LocalFramePageOwner"))
                && brace_block(&lines, index).iter().any(|l| names_identifier(l, "fn Rebind"))
            {
                offenders.push(format!(
                    "{relative}: fn Rebind in impl LocalFramePageOwner (a LocalFrame's PageState owner is fixed for the Page's life)"
                ));
            }
        }
    }
    assert!(offenders.is_empty(), "retired frame-model concepts reappeared in crates/browser/browser/src: {offenders:?}");
}

/// A per-document owner is one type for the main frame and an iframe, as
/// Blink's LocalFrame / Document are: no new owner may split into a
/// `Root(..)` (main frame) / `Child..` (iframe) enum. The listed enums are
/// the splits still open (none since the frame owners became
/// FrameDocumentRef values); the test fails on a stale entry too.
#[test]
fn browser_adds_no_root_child_owner_split() {
    const ALLOWED: &[(&str, &str)] = &[
    ];
    let mut found = Vec::new();
    for (relative, code) in browser_page_sources() {
        let lines: Vec<&str> = code.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            let trimmed = line.trim_start();
            let Some(at) = trimmed.find("enum ") else { continue };
            let before = &trimmed[..at];
            if !(before.is_empty() || before.ends_with("pub ") || before.ends_with(") ")) {
                continue;
            }
            let name: String = trimmed[at + "enum ".len()..].chars().take_while(|c| is_ident_char(*c)).collect();
            if name.is_empty() {
                continue;
            }
            let body = brace_block(&lines, index);
            let has_variant = |variant: &str| {
                body.iter().any(|l| {
                    l.trim_start()
                        .strip_prefix(variant)
                        .is_some_and(|rest| !rest.chars().next().is_some_and(is_ident_char))
                })
            };
            let has_root = body.iter().any(|l| l.trim_start().starts_with("Root("));
            if has_root && has_variant("Child") {
                found.push((relative.clone(), name));
            }
        }
    }
    let new: Vec<_> = found
        .iter()
        .filter(|(file, name)| !ALLOWED.iter().any(|(f, n)| *f == file.as_str() && *n == name.as_str()))
        .map(|(file, name)| format!("{file}: enum {name}"))
        .collect();
    assert!(
        new.is_empty(),
        "new Root/Child owner enums in crates/browser/browser/src {new:?}: give the main frame and an iframe one owner over \
         LocalFrame / DocumentEngines instead of a Root/Child split"
    );
    let stale: Vec<_> = ALLOWED
        .iter()
        .filter(|(file, name)| !found.iter().any(|(f, n)| f.as_str() == *file && n.as_str() == *name))
        .map(|(file, name)| format!("{file}: enum {name}"))
        .collect();
    assert!(stale.is_empty(), "Root/Child split folded, remove its allowance from ALLOWED: {stale:?}");
}

/// The Page lends the root through MainFrame(). Its weak lookup index is
/// private to the same API. Parent-child links define the traversal order.
#[test]
fn browser_reaches_main_frame_through_accessor() {
    let mut offenders = Vec::new();
    for (relative, code) in browser_page_sources() {
        if matches!(relative.as_str(), "page/frame_api.rs" | "page/construction.rs") {
            continue;
        }
        if reads_field(&code, "main_frame") || reads_field(&code, "subframes_by_id") {
            offenders.push(relative);
        }
    }
    assert!(
        offenders.is_empty(),
        "Frame ownership accessed directly in {offenders:?}. Use MainFrame() or FindFrame()."
    );
}

/// Frame code reaches the Page only through the frame API (page/frame_api.rs:
/// LocalFrame::Page, ScheduleVisualUpdate, CurrentDocument, the widget's
/// local root, ...), not by naming PageState or upgrading a Page
/// back-pointer. A hard ban: only the Page core files below name PageState
/// (the widget, VisualViewport and presenter reach it through their local
/// root, `WebFrameWidget::Page` in frame_api.rs).
#[test]
fn browser_frame_code_names_no_page_state() {
    // The Page core may name PageState freely: its lifecycle, construction
    // and frame API, and the Page-level owner Page::GetChromeClient's
    // ChromeClientImpl (with its ChromeClient output routing).
    const CORE: &[&str] = &[
        "page/lifecycle.rs",
        "page/construction.rs",
        "page/frame_api.rs",
        "page/chrome_client.rs",
    ];
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read browser src").flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let src = root().join("crates/browser/browser/src");
    let mut files = Vec::new();
    walk(&src.join("page"), &mut files);
    let mut over = Vec::new();
    for path in files {
        let relative = path.strip_prefix(&src).unwrap().to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
        if relative.contains("test")
            || CORE.contains(&relative.as_str())
            || relative.starts_with("page/lifecycle/")
        {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        let count: usize = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .map(|line| {
                let mut n = line.matches(".page.upgrade()").count();
                let mut rest = line;
                while let Some(i) = rest.find("PageState") {
                    let before = rest[..i].chars().next_back();
                    let after = rest[i + "PageState".len()..].chars().next();
                    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
                    if !word(before) && !word(after) {
                        n += 1;
                    }
                    rest = &rest[i + "PageState".len()..];
                }
                n
            })
            .sum();
        if count > 0 {
            over.push(format!("{relative}: {count}"));
        }
    }
    assert!(
        over.is_empty(),
        "frame code names PageState or upgrades a Page back-pointer; reach the Page through the frame API (page/frame_api.rs): {over:?}"
    );
}

/// The main frame is an ordinary LocalFrame (Blink): page code branches on
/// `IsMainFrame()` only where Blink does, and each such branch is preceded
/// by a `// Blink:` comment naming the Blink code that branches (the
/// comment block directly above the line, or a comment on the line itself).
/// The allow-list holds each file's exact count; a removed branch lowers it,
/// a new branch needs its Blink reason and a raised entry.
#[test]
fn browser_main_frame_branches_are_cited() {
    const ALLOWED: &[(&str, usize)] = &[
        // FrameNavigationClient::IsMainFrame (FrameLoadRequest and the
        // Navigation API top-level gate) and FrameLoader::StartNavigation's
        // SetRequestContextFrameType.
        ("page/anchor_navigation.rs", 2),
        // DOMVisualViewport: only the main frame reads the Page's
        // VisualViewport (window.visualViewport of a subframe is its
        // LocalFrameView). LocalDOMWindow::GetViewportSize: only the main
        // frame's viewport depends on the page scale
        // (local_dom_window.cc:1746-1749).
        ("page/frame_dom_host.rs", 2),
        // Document::LayoutUpdated: ChromeClient::MainFrameLayoutUpdated
        // (WebViewImpl::ResizeAfterLayout) runs for the main frame only
        // (document.cc:3183-3185).
        ("page/lifecycle/frame_step.rs", 1),
        // DOMVisualViewport: only the main frame's Window resize can
        // enqueue a resize for the Page's VisualViewport.
        ("page/lifecycle/page_animator.rs", 1),
        // LocalFrameView::GetScrollableArea: the RootFrameViewport is the
        // main frame's alone.
        ("page/frame_view_host.rs", 1),
        // LocalFrameView::ShouldPaintBaseBackgroundColor and StyleEngine::
        // UpdateColorSchemeBackground (Document::IsInMainFrame).
        ("page/lifecycle.rs", 1),
        // StyleEngine::StyleEngine: the outermost Document creates the
        // Page's CSSFontSelector (style_engine.cc:251-286); RenderFrameImpl::
        // DidChangeName updates the unique name of a subframe only.
        ("page/local_frame.rs", 2),
    ];
    let src = root().join("crates/browser/browser/src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let mut found: Vec<(String, usize)> = Vec::new();
    let mut uncited = Vec::new();
    for path in files {
        let relative = path.strip_prefix(&src).unwrap().to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
        if relative.contains("test") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        let lines: Vec<&str> = text.lines().collect();
        let mut count = 0;
        for (index, line) in lines.iter().enumerate() {
            if line.trim_start().starts_with("//") || !strip_rust_line_comment(line).contains("IsMainFrame()") {
                continue;
            }
            count += strip_rust_line_comment(line).matches("IsMainFrame()").count();
            let mut cited = line.contains("// Blink:");
            let mut above = index;
            while !cited && above > 0 {
                above -= 1;
                let previous = lines[above].trim_start();
                if !previous.starts_with("//") {
                    break;
                }
                cited = previous.starts_with("// Blink:");
            }
            if !cited {
                uncited.push(format!("{relative}:{}", index + 1));
            }
        }
        if count != 0 {
            found.push((relative, count));
        }
    }
    assert!(
        uncited.is_empty(),
        "IsMainFrame() branches without a `// Blink:` citation in crates/browser/browser/src: {uncited:?}"
    );
    let over: Vec<_> = found
        .iter()
        .filter(|(file, count)| {
            *count > ALLOWED.iter().find(|(f, _)| f == file).map_or(0, |(_, n)| *n)
        })
        .map(|(file, count)| format!("{file}: {count}"))
        .collect();
    assert!(
        over.is_empty(),
        "new main-frame branches in crates/browser/browser/src; the main frame is an ordinary LocalFrame (branch only where Blink does, with a `// Blink:` citation and a raised entry): {over:?}"
    );
    let stale: Vec<_> = ALLOWED
        .iter()
        .filter(|(file, n)| found.iter().find(|(f, _)| f == file).map_or(0, |(_, c)| *c) < *n)
        .map(|(file, n)| format!("{file}: {n}"))
        .collect();
    assert!(stale.is_empty(), "main-frame branches removed, lower their ALLOWED entries: {stale:?}");
}

/// `code` with the contents of its string literals blanked (escapes and the
/// char literal `'"'` handled as `strip_rust_line_comment` does).
fn blank_rust_strings(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut in_string = false;
    let mut chars = code.chars().peekable();
    let mut previous = '\0';
    while let Some(c) = chars.next() {
        match c {
            '\\' if in_string => {
                chars.next();
                out.push(' ');
                out.push(' ');
                previous = ' ';
                continue;
            }
            '"' if !in_string && previous == '\'' && chars.peek() == Some(&'\'') => out.push(c),
            '"' => {
                in_string = !in_string;
                out.push(c);
            }
            '\n' => out.push(c),
            _ if in_string => out.push(' '),
            _ => out.push(c),
        }
        previous = c;
    }
    out
}

/// R10: the Page holds no loader, script or frame client. Every frame's
/// FrameLoader is its LocalFrame's, every Document's Window its
/// the current DocumentEngines, and every frame's WebLocalFrameClient binding its
/// LocalFrameClientImpl's; `struct Page` and `struct PageState` name none of
/// them. The concrete LoaderEngine, ResourceFetcher, DecodeEngine and construction
/// of DocumentLoader stay inside `crates/loader`, even in standalone parsing.
#[test]
fn browser_page_owns_no_loader_or_script() {
    const FORBIDDEN: &[&str] = &[
        "LoaderEngine",
        "FrameLoader",
        "ScriptEngine",
        "WebApiEngine",
        "LocalDOMWindow",
        "DocumentResourceFetcher",
        "WebLocalFrameClient",
        "LocalFrameClientImpl",
    ];
    let mut offenders = Vec::new();
    for (relative, code) in browser_page_sources() {
        let lines: Vec<&str> = code.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            let trimmed = line.trim_start();
            let Some(rest) = trimmed
                .strip_prefix("pub struct ")
                .or_else(|| trimmed.strip_prefix("pub(crate) struct "))
                .or_else(|| trimmed.strip_prefix("pub(super) struct "))
                .or_else(|| trimmed.strip_prefix("struct "))
            else {
                continue;
            };
            let name: String = rest.chars().take_while(|c| is_ident_char(*c)).collect();
            if name != "Page" && name != "PageState" {
                continue;
            }
            for field in brace_block(&lines, index) {
                for forbidden in FORBIDDEN {
                    if names_identifier(field, forbidden) {
                        offenders.push(format!("{relative}: struct {name} names {forbidden}"));
                    }
                }
            }
        }
    }
    let mut files = Vec::new();
    for dir in ["crates", "apps", "devtools"] {
        rust_files(&root().join(dir), &mut files);
    }
    let loader = root().join("crates/loader");
    for path in files {
        if path.starts_with(&loader) {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        let code: Vec<&str> = text.lines().map(strip_rust_line_comment).collect();
        let code = blank_rust_strings(&code.join("\n"));
        // The browser schedules a turn. Only the script implementation
        // knows which pipeline and executor run that turn.
        if path.starts_with(root().join("crates/browser"))
            && names_identifier(&code, "DocumentPipeline")
        {
            offenders.push(format!("{}: names the concrete script pipeline", path.display()));
        }
        for implementation in ["LoaderEngine", "ResourceFetcher", "DecodeEngine"] {
            if names_identifier(&code, implementation) {
                offenders.push(format!("{}: names {implementation} outside crates/loader", path.display()));
            }
        }
        if code.contains("DocumentLoader::") {
            offenders.push(format!("{}: constructs a DocumentLoader outside crates/loader", path.display()));
        }
    }
    assert!(offenders.is_empty(), "the Page owns a loader, script or frame client: {offenders:?}");
}

/// R10: every LocalFrame's `loader::LocalFrameClient` is the one
/// LocalFrameClientImpl (core/exported/local_frame_client_impl.h) in
/// crates/browser/browser/src/page/local_frame_client.rs; the main frame and a child
/// differ only by its WebLocalFrameClient binding, never by another client
/// type. Test files may implement it for fixtures.
#[test]
fn one_local_frame_client_impl() {
    let mut files = Vec::new();
    for dir in ["crates", "apps", "devtools"] {
        rust_files(&root().join(dir), &mut files);
    }
    let mut impls = Vec::new();
    for path in files {
        let display = path.strip_prefix(root()).unwrap_or(&path).to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
        if display.contains("test") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        for line in text.lines().map(strip_rust_line_comment) {
            let trimmed = line.trim_start();
            if !trimmed.starts_with("impl") {
                continue;
            }
            let Some(at) = trimmed.find("LocalFrameClient for ") else {
                continue;
            };
            let path_before = trimmed[..at].rsplit(|c: char| c.is_whitespace() || c == '<').next().unwrap_or("");
            // WebLocalFrameClient and Interaction's doors::LocalFrameClient
            // are other interfaces.
            if path_before.ends_with("Web") || path_before.ends_with("doors::") {
                continue;
            }
            impls.push(format!("{display}: {}", trimmed.trim()));
        }
    }
    assert!(
        impls.len() == 1 && impls[0].contains("crates/browser/browser/src/page/local_frame_client.rs"),
        "exactly one `impl loader::LocalFrameClient` (LocalFrameClientImpl in page/local_frame_client.rs) expected: {impls:?}"
    );
}

/// Every folder under `crates/` and `devtools/` is either a group or one
/// package, never both (AGENTS.md 1.1): a package's `Cargo.toml` and `src/`
/// never sit beside another package's folder, so the tree reads like the
/// architecture and an engine's facade is a sibling of its internal
/// packages (`crates/paint/paint`, `crates/layout/layout`).
#[test]
fn folders_are_groups_or_leaf_crates() {
    fn walk(dir: &Path, offenders: &mut Vec<String>) {
        let is_crate = dir.join("Cargo.toml").exists();
        let mut children = Vec::new();
        for entry in std::fs::read_dir(dir).expect("read crates folder").flatten() {
            let path = entry.path();
            if path.is_dir() {
                children.push(path);
            }
        }
        for child in &children {
            let child_is_crate = child.join("Cargo.toml").exists();
            if is_crate && child_is_crate {
                offenders.push(format!(
                    "{} is a package and contains the package {}",
                    dir.display(),
                    child.display()
                ));
            }
            if !is_crate {
                walk(child, offenders);
            }
        }
    }
    let mut offenders = Vec::new();
    walk(&root().join("crates"), &mut offenders);
    walk(&root().join("devtools"), &mut offenders);
    assert!(offenders.is_empty(), "folders must be groups or leaf packages: {offenders:#?}");
}

/// The Layout input model (R14 P1, AGENTS.md 1.2 boundary 3): Layout's frame
/// state is Layout-internal and changes only through its typed doors
/// (`LayoutMutation::SetLayoutSize`, `SetFrameEnvironment`, ...). Embedders
/// hand it a `FrameEnvironment` and a layout size, so `ConstraintSpace` is
/// named only under `crates/layout`, and the retired whole-space doors
/// (`LayoutMutation::Constraints`, `EmitConstraints`,
/// `StyleMutation::FontMetricsChanged`, `PaintMutation::ResourcesChanged`)
/// are named nowhere. Comments are not checked.
#[test]
fn constraint_space_is_layout_internal() {
    const RETIRED: [&str; 4] = [
        "LayoutMutation::Constraints",
        "EmitConstraints",
        "FontMetricsChanged",
        "PaintMutation::ResourcesChanged",
    ];
    let workspace = normalize(&root());
    let this_file = normalize(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ladder.rs"));
    let layout = workspace.join("crates/layout");
    let mut files = Vec::new();
    for dir in ["crates", "apps", "devtools", "tools"] {
        all_rust_files(&workspace.join(dir), &mut files);
    }
    let mut violations = Vec::new();
    for path in files {
        let path = normalize(&path);
        if path == this_file {
            continue;
        }
        let in_layout = path.starts_with(&layout);
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let relative = path
            .strip_prefix(&workspace)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            if !in_layout && names_identifier(code, "ConstraintSpace") {
                violations.push(format!("{relative}:{}: ConstraintSpace", number + 1));
            }
            for retired in RETIRED {
                if names_identifier(code, retired) {
                    violations.push(format!("{relative}:{}: {retired}", number + 1));
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "ConstraintSpace outside crates/layout, or a retired whole-space door:\n{}",
        violations.join("\n")
    );
}

/// The trait rule (R14 P2/P3, AGENTS.md 1.3): inside the Interaction and
/// Compositor engines a `pub` trait with zero or one implementation in the
/// whole workspace exists only for a Blink/cc virtual, client or delegate
/// interface whose implementer lives in a higher crate, an embedder service,
/// or a boundary push target. Each such trait carries a `// Kept: <class>,
/// impl in <crate>` line in the comment block directly above it; a
/// single-implementation trait without one is a concrete class behind an
/// adapter and must become the concrete type.
#[test]
fn single_impl_traits_are_cited() {
    // The header of an `impl` item, from `impl` to its `{` or `;`.
    fn impl_headers(code: &str, out: &mut Vec<String>) {
        let bytes = code.as_bytes();
        let mut from = 0;
        while let Some(at) = code[from..].find("impl") {
            let start = from + at;
            from = start + 4;
            let before_ok = start == 0 || !is_ident_char(code[..start].chars().next_back().unwrap());
            let after = code[start + 4..].chars().next();
            if !before_ok || !matches!(after, Some('<') | Some(' ') | Some('\t') | Some('\r') | Some('\n')) {
                continue;
            }
            let mut end = start + 4;
            while end < bytes.len() && bytes[end] != b'{' && bytes[end] != b';' {
                end += 1;
            }
            out.push(code[start + 4..end].split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }
    // The implemented trait's last path segment of a header `<G> Path<A> for T`.
    fn implemented_trait(header: &str) -> Option<String> {
        let mut text = header.trim();
        if text.starts_with('<') {
            let mut depth = 0;
            let mut cut = text.len();
            for (i, c) in text.char_indices() {
                match c {
                    '<' => depth += 1,
                    '>' => {
                        depth -= 1;
                        if depth == 0 {
                            cut = i + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            text = text[cut..].trim();
        }
        let mut depth = 0;
        let mut split = None;
        for (i, c) in text.char_indices() {
            match c {
                '<' | '(' | '[' => depth += 1,
                '>' | ')' | ']' => depth -= 1,
                _ if depth == 0 && text[i..].starts_with(" for ") => {
                    split = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let path = text[..split?].trim().trim_start_matches('!');
        let path = path.split('<').next()?.trim();
        Some(path.rsplit("::").next()?.trim().to_string())
    }
    fn is_test_file(path: &Path) -> bool {
        let text = path.to_string_lossy().replace('\\', "/");
        let name = path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        text.contains("/tests/") || text.contains("/benches/") || name == "tests" || name.ends_with("_test") || name.ends_with("_tests") || name == "testing"
    }

    let mut all = Vec::new();
    all_rust_files(&root().join("crates"), &mut all);
    all_rust_files(&root().join("apps"), &mut all);
    all_rust_files(&root().join("devtools"), &mut all);
    let mut impl_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut headers = Vec::new();
    for file in &all {
        let code = std::fs::read_to_string(file).unwrap_or_default();
        headers.clear();
        impl_headers(&code, &mut headers);
        for header in &headers {
            if let Some(name) = implemented_trait(header) {
                *impl_counts.entry(name).or_default() += 1;
            }
        }
    }

    // Temporary allowances: one implementation today, folding them needs a
    // property-tree type family change (R14 P3 follow-ups).
    const ALLOWED: &[(&str, &str)] = &[
        ("FilterOperations", "type parameter of the PropertyTrees family shared by layerize and compositor_trees"),
        ("EffectTreeFilters", "type parameter of the PropertyTrees family shared by layerize and compositor_trees"),
    ];
    let mut allowed_seen = BTreeSet::new();
    let mut offenders = Vec::new();
    for engine in ["interaction", "compositor"] {
        let mut files = Vec::new();
        all_rust_files(&root().join("crates").join(engine), &mut files);
        for file in files.iter().filter(|f| !is_test_file(f)) {
            let code = std::fs::read_to_string(file).unwrap_or_default();
            let lines: Vec<&str> = code.lines().collect();
            for (index, line) in lines.iter().enumerate() {
                let trimmed = line.trim_start();
                let rest = ["pub trait ", "pub(crate) trait ", "pub(super) trait "]
                    .iter()
                    .find_map(|prefix| trimmed.strip_prefix(prefix));
                let Some(rest) = rest else { continue };
                let name: String = rest.chars().take_while(|c| is_ident_char(*c)).collect();
                if impl_counts.get(&name).copied().unwrap_or(0) > 1 {
                    continue;
                }
                let mut above = index;
                let mut cited = false;
                while above > 0 {
                    let previous = lines[above - 1].trim_start();
                    if !(previous.starts_with("//") || previous.starts_with("#[")) {
                        break;
                    }
                    cited |= previous.contains("Kept:");
                    above -= 1;
                }
                if !cited && ALLOWED.iter().any(|(allowed, _)| *allowed == name) {
                    allowed_seen.insert(name.clone());
                    continue;
                }
                if !cited {
                    let relative = file.strip_prefix(root()).unwrap_or(file).display().to_string();
                    offenders.push(format!("{}:{} {}", relative.replace('\\', "/"), index + 1, name));
                }
            }
        }
    }
    for (allowed, _) in ALLOWED {
        if !allowed_seen.contains(*allowed) {
            offenders.push(format!("stale allowance: {allowed} is now concrete or cited; remove it"));
        }
    }
    assert!(
        offenders.is_empty(),
        "single- or no-implementation traits without a `// Kept:` citation \
         (make them concrete, or cite the Blink/cc interface and its implementer):\n{}",
        offenders.join("\n")
    );
}
