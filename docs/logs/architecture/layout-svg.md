# LayoutEngine and SVG assembly

The [Layout package map](../../../crates/layout/README.md#svg-assembly)
describes the shipped ownership tree. The browser previously passed a
registration callback with write access to every slot. The SVG package
constructed both text algorithms and retained a path function pointer.
The browser now passes the assembled SVG object engine. Only that engine
needs to know which three services it owns.

## Execution

The [Page substitution test](../../../crates/browser/browser/src/page/layout_output_tests/layout_svg.rs)
changes the first character's x coordinate by 13 CSS pixels. The text
engine observes the same character allocation and checks the physical
item offset. The Page reads the resulting object bounds. This covers the
single-character path, multi-character chunk mapping, an unchanged frame,
an x mutation and document replacement. The shape object retains the
exact native path returned by the supplied closure. Dropping the Page
releases all three services.

The default path also runs through the existing SVG text path geometry
and identity tests. The [snapshot test](../../../crates/browser/browser/src/page/layout_output_tests.rs)
exercises the smaller Block, Inline and publication configuration across
documents. These are native execution checks.

## Isolated Wasm link probes

The baseline is `24610ea05`. Each probe exports `create` and `destroy`
for a boxed `dyn ILayoutEngine` constructed through `LayoutEngine::new`.
The link maps retain all 14 object-safe methods in every configuration.
`for_document` requires `Self: Sized` and runs in the native Page test.
All 12 modules have the same 56 exports including shared runtime symbols.
The native tests exercise layout. The Wasm execution check only creates
and destroys two successive owners in each self-contained configuration
on both revisions under Node 24 WASI.

Rust 1.98.0, `wasm32-wasip1-threads`, opt-level 1, LTO off, 16 codegen
units, panic abort and tail calls enabled. The link strips symbols and
compresses relocations. The optimized column uses Binaryen 125
`wasm-opt --all-features -Oz --strip-debug --strip-producers`.
Brotli quality 11 compresses that optimized module. Values are bytes.

| Composition | Revision | Raw | Optimized | Brotli |
|---|---|---:|---:|---:|
| Caller supplies the registry | Before | 1,330,539 | 1,043,405 | 338,762 |
| Caller supplies the registry | After | 1,330,405 | 1,043,361 | 338,779 |
| Block, Inline and publication | Before | 2,787,705 | 2,319,023 | 685,821 |
| Block, Inline and publication | After | 2,788,902 | 2,319,408 | 686,081 |
| Browser defaults without SVG | Before | 3,695,103 | 3,034,835 | 916,060 |
| Browser defaults without SVG | After | 3,696,373 | 3,035,082 | 916,252 |
| Browser defaults | Before | 5,450,845 | 4,509,028 | 1,333,037 |
| Browser defaults | After | 5,450,186 | 4,507,902 | 1,332,120 |

The following configurations keep the default SVG object engine. The
caller supplies the indicated children through the production constructor.
Their implementations are outside the link. Geometry coverage and path
measurement remain installed in every row.

| External SVG children | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| None | 5,450,186 | 4,507,902 | 1,332,120 |
| Attributes | 5,443,215 | 4,502,792 | 1,330,564 |
| Text layout | 5,416,235 | 4,478,202 | 1,322,866 |
| Both text engines | 5,408,652 | 4,472,485 | 1,321,070 |
| Both text engines and shape paths | 5,102,911 | 4,219,298 | 1,242,606 |

The maps lose `SvgTextLayoutAttributesBuilder` and `SvgTextLayoutAlgorithm`
independently. The text layout substitution also drops `PathPositionMapper`.
The shape substitution removes `CreateSvgShapePath`. The default raw module
shrinks by 659 bytes across revisions. Externally supplied text engines
reduce the new raw link by 41,534 bytes before counting the replacements.
The minimal snapshot link grows by 1,197 raw bytes. These probes include
shared dependencies and exclude the rest of the browser.
