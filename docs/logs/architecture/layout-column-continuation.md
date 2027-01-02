# Positioned descendants beyond the last column

A 210 px container has two 100 px columns, a 10 px gap and a 60 px
height. With only 20 px of in-flow content, the first column is enough.
An absolutely positioned child at `left: 4px; top: 145px` needs two more
columns. At `8f5cc9261`, the positioning pass called
`RequireFragmentation` before deciding between columns and pages. The
screen host had no such service and reported `UnsupportedLayout`.

## Ownership

The host still selects `LayoutOptions.multicol` and `LayoutOptions.out_of_flow`.
The document retains the selections after the host drops the registry.
The object and algorithm tables share one multicol instance. Its required
`column_content` child keeps the block `Measure` and `Layout` pair for
in-flow content. A continuation uses the previous column's resolved size.

Source references are relative to
[Chromium core/layout](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/).
All Rust paths below are relative to `crates/layout/`.

1. In `positioning/out_of_flow/src/positioning.rs`, the positioning pass finds the
   preceding fragmentainer and branches on the paginated root before
   requesting a service (`out_of_flow_layout_part.cc:2873–2899`).
   Pages retain their page-count feedback.
2. For a column, `layout_base/src/internal/layout_algorithm_set.rs`
   lends the active multicol instance through `RequireMulticol`. This
   also serves the normal block dispatch in
   `layout_base/src/internal/block_node/layout_algo_block_block_node.rs`.
3. `multicol/multicol_layout/src/algorithm.rs` converts the previous
   column's physical size to logical coordinates in the parent writing
   mode. It uses that size for available space and percentage resolution,
   disables balancing and computes the geometry with the previous
   break token (`column_layout_algorithm.cc:499–515`).
4. `FragmentainerPass::Positioned` lends the resulting `BlockLayoutParams`
   to the selected child in `positioning/simplified_oof/src/lib.rs`.
   That algorithm resumes a column spanner break when present and
   returns the complete layout result. The pass checks its success and
   box type before the column engine returns the physical column
   (`column_layout_algorithm.cc:516–519`).
5. Positioning adds the column at the next offset. It uses the same
   child to build a temporary fragment containing the positioned results,
   then merges that fragment into the column
   (`out_of_flow_layout_part.cc:2900–2938`).

Neither engine package imports the other. The callback stays local to
one request. Nested layout may install its own active algorithm table.
The `multicol/` grouping directory and both Cargo packages keep their
locations. The shared contract remains in `layout_base`.

## Host migration

- Implement `IMulticolLayoutEngine::CreateEmptyColumn`. Given the
  container builder and preceding column, call the supplied function
  once with the resolved inputs. Its return type changed from
  `*const PhysicalBoxFragment` to `*const LayoutResult`. The public
  method still returns `*const PhysicalBoxFragment`. A decorator can
  delegate directly to `MulticolLayoutEngine`.
- `IPagedLayoutEngine` owns `EmptyPage` and `IFragmentRepeaterEngine`
  handles repeated roots. The selected positioning child serves both
  [page areas and columns](layout-oof.md).
- A missing multicol instance still raises the same typed failure
  for column layout.

## Execution

The [browser regression](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/multicol.rs)
uses the normal layout pass with an observed multicol engine and no
pagination service. It checks the preceding token, column constraints,
clean reuse, live style mutations and release of the selected engine.

The verification batch passed 26 browser layout package tests, 13
multicol integration tests, the multicol registration example and
11 package and dependency checks. Both the app with browser tests
and `layout` without default features passed `cargo check`.

On a single changing page, headless Chromium 156.0.8078.79 and the
Rechrom iteration build produced the following client rectangles in CSS
pixels. Each rectangle is `(x, y, width, height)`. The viewport was
480 × 300 with device scale 1.

| Change | Positioned child rectangles |
|---|---|
| Initial top 145 | (224, 25, 12, 10) |
| Top 5 | (4, 5, 12, 10) |
| Top 60 | (114, 0, 12, 10) |
| Top 85 | (114, 25, 12, 10) |
| Top 115 | (114, 55, 12, 5) and (224, 0, 12, 5) |
| Top 120 | (224, 0, 12, 10) |
| Top 205 | (334, 25, 12, 10) |
| Container width 170 | (274, 25, 12, 10) |
| Gap 30 | (304, 25, 12, 10) |
| Restore initial styles | (224, 25, 12, 10) |
| Vertical right-to-left, right 145 | (23, 224, 12, 10) |

All three elements agreed on bounding boxes and per-fragment client
rectangles. The initial comparison found 4,500 differing pixels along
the viewport's right edge for vertical writing. Playwright hides
Chromium's scrollbars by default. With that argument removed, both
documents reported a 465 px client width and 320 px scroll height
in the vertical case. All 11 full-viewport pairs from
`Page.captureScreenshot` had zero changed pixels under
`tools/pixel_diff.py`. Each screenshot contained 120 target-colored
pixels.

This fixture exercises single-row screen columns. It leaves printing,
repeated roots, nested fragmentation, spanner layout and wrapped rows
outside the comparison.

## Linked size

Matched standalone Layout hosts at `8f5cc9261` and with this change.
Each module retains the same 13 `ILayoutEngine` methods. The external
registry is link-only. Each other host created and destroyed its engine
twice in Node 24.22.3 at both revisions.

| Host | Earlier raw | Current raw | Raw change | Earlier -Oz | Current -Oz | Earlier Brotli | Current Brotli |
|---|---:|---:|---:|---:|---:|---:|---:|
| External registry | 1,344,245 | 1,344,371 | +126 | 1,056,885 | 1,056,896 | 342,540 | 342,464 |
| Block, Inline, prepaint and positioning | 2,900,060 | 2,901,188 | +1,128 | 2,415,117 | 2,416,072 | 716,507 | 715,938 |
| Same with multicol | 2,911,482 | 2,913,091 | +1,609 | 2,424,440 | 2,425,798 | 718,664 | 719,710 |
| Full defaults with SVG | 5,503,325 | 5,504,991 | +1,666 | 4,553,663 | 4,554,971 | 1,343,362 | 1,343,025 |

The external host drops all three implementation libraries. Without
multicol the positioning host still links the call through the trait
object and the callback that resumes the break token. Its map omits
both `multicol_layout` and `column_content`. Adding those packages in
the current build costs 11,903 raw bytes, 9,726 optimized bytes and
3,772 compressed bytes. The full host grew by 1,308 optimized bytes
and shrank by 337 compressed bytes across revisions.

Measurements are bytes per linked module. Rust 1.98.0 targeted
`wasm32-wasip1-threads` with tail calls, opt-level 1, 16 codegen units,
LTO off and panic abort. Binaryen 125 applied `-Oz --strip-debug
--strip-producers` before Brotli quality 11. These measurements cover
this probe's composition and settings only.
