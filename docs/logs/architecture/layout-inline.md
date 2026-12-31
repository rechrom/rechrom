# Inline object ownership and formatting

For the subsequent split of the formatter, see [Line layout beneath inline formatting](layout-line.md).

Baseline `935967113` constructed a fixed Inline implementation in
`layout_algo_inline::registration::Register`. Replacing it required
editing two public registry fields after registration. A standalone
caller removed either field or installed the object factory from a
second registration. All three inconsistent registries constructed a
LayoutEngine successfully.

## Host contract

The host can now supply the whole branch or just its formatting algorithm.
Both paths keep measurement and layout on the same instance. The
[Layout README](../../../crates/layout/README.md) includes an example.

| Responsibility | Owner below `crates/layout/` | Lifetime and interface |
|---|---|---|
| Select Inline | [layout/src/lib.rs](../../../crates/layout/layout/src/lib.rs) | `LayoutOptions.inline` takes an optional `Arc<dyn IInlineLayoutEngine>` |
| Share object and algorithm views | [layout_base/src/layout_registry.rs](../../../crates/layout/layout_base/src/layout_registry.rs) | Layout validates the pair before use and retains the same allocation after the caller drops the registry |
| Own the formatter | [inline/inline_layout/src/lib.rs](../../../crates/layout/inline/inline_layout/src/lib.rs) | `InlineLayoutEngine::new` takes one `Box<InlineAlgorithm>` and checks its performance owner |
| Create and update objects | [objects.rs](../../../crates/layout/inline/inline_layout/src/objects.rs) and [combine.rs](../../../crates/layout/inline/inline_layout/src/combine.rs) | The parent creates inline boxes, text and breaks and handles selection and combined text |
| Measure and lay out lines | [inline/inline_formatting/src/engine.rs](https://github.com/rechrom/rechrom/blob/10ec1e3825f3369105c2f7ed8748a58fb847580f/crates/layout/inline/inline_formatting/src/engine.rs) | `InlineFormattingEngine` borrows node state, constraints and continuation data for the call |
| Lend the container | [block/block_flow/src/inline.rs](../../../crates/layout/block/block_flow/src/inline.rs) | `IInlineContainer` exposes the builder and `LayoutLines` only during paragraph layout |

The Cargo path is `layout → inline_layout → inline_formatting`.
`inline/` groups the packages. The parent exports its default child
to the facade. Both use the shared
[algorithm contracts](../../../crates/layout/layout_base/src/internal/layout_algorithm_set.rs).
Block enters through the active Layout pass. Editing outside a pass
looks up the engine on the owning LayoutView.

### Migration

- Supply `inline` in exhaustive `LayoutOptions` literals. With the
  `inline_layout` feature, the default is `Some(Arc::new(InlineLayoutEngine::default()))`.
  Without the feature, the default is `None`. Hosts can always supply
  their own engine. The feature still bundles default positioning.
- Manual callers pass their instance to `RegisterInline(&mut registry, inline)`.
  A missing pair is valid. A half-installed or mismatched pair now fails
  at construction. A page that needs an absent engine gets the typed
  `UnsupportedLayout` error on demand.
- Trace consumers should select the parent for inclusive dispatch or
  the child for formatting. The intervals nest.

## Call path and source alignment

The corresponding Chromium files at
`6c1d401fcca5e1b0030563a90c2f2bba168e0c15` are under
`third_party/blink/renderer/core/layout/`.

1. `layout_object.cc:362–404,697–780` covers display-based creation
   and text-combine insertion. The document retains the objects.
2. `inline/inline_node.cc:637,1932–1942,2339` covers preparation, layout
   and intrinsic sizing. The child calls `InlineNodeComputeMinMaxSizes`
   from `Measure` and `InlineNodeLayout` from `Layout` in
   [node.rs](https://github.com/rechrom/rechrom/blob/10ec1e3825f3369105c2f7ed8748a58fb847580f/crates/layout/inline/inline_formatting/src/node.rs).
   Those paths return `MinMaxSizesResult` and a layout result respectively.
3. `block_layout_algorithm.cc:681–800` controls text-fit and simple or
   optimal line contexts. The Rust formatter owns the concrete
   [stack context](https://github.com/rechrom/rechrom/blob/10ec1e3825f3369105c2f7ed8748a58fb847580f/crates/layout/inline/inline_formatting/src/context.rs).
   It calls back into Block with the shared prefix, including parallel
   break tokens. Block gets the next line through the selected algorithm.
   Keeping preparation, line reuse and context construction on that
   formatter ensures the concrete context is understood by its consumer.
4. `inline/inline_node.cc:1106` covers offset mapping. The
   [editing lookup](../../../crates/layout/layout_base/src/internal/inline_node/layout_algo_inline_inline_node_interface.rs)
   uses the document instance even after a different Page runs layout.

## Replacement through the real caller

The [Page tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/inline.rs)
use the two public constructors independently. The parent probe adds
4 CSS px to the maximum intrinsic width. The formatter probe adds 7.
Each observes measurements, paragraph calls and line layouts.

| Atomic child | Parent override | Formatter override |
|---|---:|---:|
| First document, 41 px | 45 | 48 |
| First document, changed to 51 px | 55 | 58 |
| Replacement document, 63 px | 67 | 70 |
| Replacement document, changed to 73 px | 77 | 80 |

The child retains its specified width. A clean paint update leaves the
three counters unchanged. Changing the child width triggers measurement
and layout. Only the whole-branch probe sees object creation. An editing
test lays out two live pages, then requests each mapping and verifies
that only its owning probe observes the query. Dropping the pages
releases both probes.

The independent native caller linked the same supplied engine against
both the default facade and one built with `--no-default-features`.
It installed the engine through options and by hand, compared both
stored addresses and verified the reference count after dropping
the registry and the LayoutEngine. Both builds rejected the three
inconsistent combinations that had passed at the baseline.

A separate Page probe set `inline: None`. A block-only page loaded
two documents and handled clean frames. Text, a span, a forced break
and a max-content text box each raised `UnsupportedLayout` with
`inline layout module is not installed`. All five cases succeeded
with the supplied default implementation.

## Vertical text regression

An extra test with `text-combine-upright: all` on the digits 42 exposed
an existing font overwrite. In Chromium, `layout_text_combine.cc:30–41`
creates the anonymous wrapper and `core/css/resolver/style_adjuster.cc:433–473`
switches the combined text to horizontal writing. The horizontal font
is required by `layout_text_combine.cc:66–70` during width computation.

A probe observed a horizontal font after insertion and a vertical font
on the same horizontal object at paragraph preparation. The first
font-binding walk already resolves that wrapper separately. The
[second walk](../../../crates/layout/layout_base/src/internal/boundary/layout_boundary/layout_invalidation_prepare_tree.rs)
was copying the attached ancestor's vertical font over it. The fix
keeps the wrapper's resolved font. The new Page test checks orientation
at the formatting entry point for vertical-rl and vertical-lr. Horizontal
writing and vertical text with combining disabled do not enter that path.

## Browser comparison

Both revisions used Chromium 156.0.8078.79 at 320 × 200 CSS px with
DPR 1. In each revision a single headless Rechrom iteration process
handled two documents with four atomic inline boxes and a forced
line break. The starting widths were 48 and 70 px. Each run widened
a child, constrained the parent, changed the second child's height,
disabled wrapping, restored automatic width and moved the last child.

The 14 frames matched Chromium at all 70 measured rectangles and
every pixel. Images also matched between Rechrom revisions.

| Layout trace | Calls |
|---|---:|
| `layout_algo_inline.Layout` | 39 |
| `layout_algo_inline.Measure` | 9 |
| `inline_formatting.GetOffsetMapping` | 1742 |
| `inline_formatting.Layout` | 39 |
| `inline_formatting.LayoutParagraph` | 17 |
| `inline_formatting.Measure` | 9 |
| `inline_formatting.ReuseLines` | 4 |
| `inline_layout.Layout` | 39 |
| `inline_layout.Measure` | 9 |

The reuse count records entries to the reuse check. It does not
establish that every previous line was reused. Offset lookups include
queries from the browser and painting.

The comparison used `/json/list` discovery and one Page WebSocket.
`Page.navigate` took a local URL. `Runtime.evaluate` applied the
style changes and read rectangles as JSON strings.
`Page.captureScreenshot` returned base64 PNGs. After the layout trace
ended the client waited for `Tracing.tracingComplete` and looked up
the recording ID with `Performance.snapshot`. The comparison did not
exercise the local channel, multiple targets or general event ordering.

### Additional vertical writing fixture

A third document after tracing used 20 px DejaVu Sans, 24 px line
height and the digits 42 in both vertical directions. All four DOM
rectangles matched Chromium before and after. Both Rechrom images
were pixel-identical to each other, with 565 differing pixels from
Chromium in the inclusive rectangle (9, 10) to (93, 24). The dark
glyphs started around x=34 and x=74, versus x=10 and x=50 in Chromium.

The fix addresses font ownership and the debug assertion. The
24 px displacement remains open. Compare fragment-local text origins,
the [text paint export](../../../crates/layout/layout_base/src/internal/boundary/layout_boundary/layout_fragment_text_paint_export.rs)
and the [PrePaint transform](../../../crates/paint/prepaint/paint_properties/src/geometry.rs)
on this fixture before changing any offset calculation.

## Focused validation

The browser library check and the iteration application build succeeded.
91 selected tests passed. The existing C++ table reference test remains
ignored because its untracked reference files are absent.

| Cargo selection | Passed |
|---|---:|
| Browser Page layout, table and package ownership | 58 |
| Inline packages including the constructor doctest | 1 |
| Layout source and dependency boundaries | 3 |
| Layout performance contracts | 3 |
| Crate ladder and Layout boundaries | 5 |
| Multicol integration | 13 |
| DevTools package attribution | 1 |
| Algorithm entry and registry | 7 |

In a temporary copy the ladder rejected five injected edges. These
were the facade reaching directly into formatting, the formatter
importing its parent, the two directions between Block flow and
the Inline branch, and the Inline parent importing SVG. The separate
hosts, dependency mutations, CDP and Wasm runs are outside the count.

## Linked Layout hosts

Both checkouts used Rust 1.98.0 for `wasm32-wasip1-threads` with tail
calls, opt-level 1, panic abort, 16 codegen units and LTO off. Binaryen
125 ran `wasm-opt --all-features -Oz --strip-debug --strip-producers`.
Brotli quality 11 compressed the optimized module. All sizes are bytes.

| Host | Stripped | Optimized | Brotli |
|---|---:|---:|---:|
| Earlier base | 1,336,571 | 1,049,283 | 339,654 |
| Current base | 1,334,717 | 1,048,266 | 340,551 |
| Earlier minimal | 2,791,317 | 2,321,994 | 687,470 |
| Current minimal | 2,790,842 | 2,324,215 | 686,896 |
| Earlier full | 5,455,824 | 4,511,958 | 1,335,699 |
| Current full | 5,455,630 | 4,514,914 | 1,335,370 |
| Full with external Inline | 4,876,721 | 4,030,082 | 1,209,435 |
| Full with external formatter | 4,889,601 | 4,038,596 | 1,210,817 |
| Full with Inline disabled | 4,876,699 | 4,030,060 | 1,208,512 |

| Comparison | Stripped delta | Optimized delta | Brotli delta |
|---|---:|---:|---:|
| Base versus earlier base | -1,854 | -1,017 | +897 |
| Minimal versus earlier minimal | -475 | +2,221 | -574 |
| Full versus earlier full | -194 | +2,956 | -329 |
| External Inline versus current full | -578,909 | -484,832 | -125,935 |
| External formatter versus current full | -566,029 | -476,318 | -124,553 |
| Inline disabled versus current full | -578,931 | -484,854 | -126,858 |

The base accepts a caller-supplied registry. Minimal selects Block,
Inline and publication. Full includes the bundled packages, geometry
and SVG. All nine maps retained 14 `ILayoutEngine` entries. Node 24
created and destroyed each minimal and full host and the disabled
configuration twice. The bases and two external replacements are
link-only comparisons. They exclude any code supplied by the caller.

The current full map has 44 function records from `inline_layout` and
898 from `inline_formatting`. Supplying the formatter leaves 42 from
the parent and zero from the formatter. The default object operations
remain reachable. Supplying the parent or disabling Inline removes
both archives' functions. All still contain the shared formatting
interface. The small changes in default size depend on optimization
and compression. No native Release or shipped browser benchmark was run.

## Remaining work

The main rectangle fixture uses atomic boxes and a forced line break. It
does not establish text shaping, complex scripts, text-fit, line-clamp
or selection pixel parity. The build still reports translated unused
code, including the two pre-existing unused imports in `node.rs` and
`line_break_candidate.rs`.

MathML and Grid Lanes still have separate factory and algorithm
slots outside `LayoutOptions`. The
[object factory](../../../crates/layout/layout_base/src/internal/boundary/layout_boundary/layout_invalidation_layout_object_factory.rs)
and [BlockNode dispatch](../../../crates/layout/layout_base/src/internal/block_node/layout_algo_block_block_node.rs)
read those slots independently. Also check absence and mixed registration
for these optional families next. Neither has a bundled algorithm
implementation here. The separate fragmentation service handles
repeated roots and out-of-flow continuations.
