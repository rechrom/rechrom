# Chromium source attribution

`LICENSE.chromium` is the complete, unchanged Chromium root LICENSE fetched
from the official Chromium mirror at revision
`78ef49f74feba3d0dde852881feef92bbf86aad7`:

https://raw.githubusercontent.com/chromium/chromium/78ef49f74feba3d0dde852881feef92bbf86aad7/LICENSE

License file SHA-256:
`368cca1106be99d39ecd32a38d8305585d802a475effb66380b91ffc9bcf709b`

The standardized sequence table in
`crates/text/text_break/src/variation_sequence_data.rs` is derived
from that revision's
`third_party/blink/renderer/platform/text/character_variation_sequences.cc`:

https://raw.githubusercontent.com/chromium/chromium/78ef49f74feba3d0dde852881feef92bbf86aad7/third_party/blink/renderer/platform/text/character_variation_sequences.cc

Source file SHA-256:
`e54300375f232819506fb1d07a5ca3b6ea1531c03c917cc207a930fa8af7d02d`

The Rust table was checked against all source pairs after packing each pair
as `(base << 21) | selector`, deduplicating and sorting. Its original 2024
Chromium copyright notice is retained. The same pinned Chromium revision is
the source reference for the fallback iterator and shaping alignment.

This notice records the identified upstream source and preserves its license;
it does not assign a license to the entire Rechrom repository.

The multi-column algorithm in `crates/layout/multicol/multicol_layout`,
the anonymous column algorithm in `crates/layout/multicol/column_content`,
the fixed page algorithms in `crates/layout/paged`,
the repeated fragment service in `crates/layout/fragment_repeater`
and the fragment owner accessors in
`crates/layout/layout_base/src/layout_fragment_package` are translated
from Chromium revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.

- https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/column_layout_algorithm.cc
- https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/paginated_root_layout_algorithm.cc
- https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/page_container_layout_algorithm.cc
- https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/page_border_box_layout_algorithm.cc
- https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/pagination_state.cc
- https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/block_node.cc
- https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/fragment_repeater.cc
- https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/physical_box_fragment.cc
- https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/physical_box_fragment.h

The Chromium BSD license above applies to these translated source portions as
well.

## Nested SVG viewports

The nested SVG viewport producer, SVG-container traversal, viewport length
resolution, viewBox transforms and paint geometry integration in
`crates/layout/svg/layout_algo_svg`, `crates/dom`, `crates/layout/layoutng`,
`crates/layout/layout_assembly`, `crates/layout/layout_core/src/fragment` and `crates/paint`
reference Chromium revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.
`NOTICE.chromium-svg` retains the original copyright and license notices,
with a pinned official URL for each referenced source file.

These Blink SVG sources contain both Chromium BSD-style and GNU Library
General Public License notices; the root BSD license is not a replacement
for the source-file-specific terms. The complete, unchanged license texts
below were fetched from that same official Chromium revision:

- `LICENSE.chromium`: the existing file is byte-identical to the pinned root
  [LICENSE](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/LICENSE)
- [LICENSE-LGPL-2](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/LICENSE-LGPL-2):
  SHA-256 `7555fa34bc131a75ca56d65c40cc1ea8f9515d23e353d4c15d58573a042f7805`
- [LICENSE-LGPL-2.1](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/LICENSE-LGPL-2.1):
  SHA-256 `f2b3bd09663381deb99721109d22b47af1213bb43007a8b56a06c6375c8050ce`
- [LICENSE-APPLE](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/LICENSE-APPLE):
  SHA-256 `0b5d3a7cc325942567373b0ecd757d07c132e0ebd7c97bfc63f7e1a76094edb4`

This attribution preserves identified upstream notices and texts. It does
not relicense the rest of Rechrom or assert completion of every possible
redistribution requirement.

## SVG textPath identity and admission

The textPath DOM classification and native-parent admission adapter follows the
same pinned Chromium revision. `NOTICE.chromium-svg-text-path` preserves
original source-specific copyright and license notices; the existing
Chromium and Blink license texts above remain applicable.

## Fetched mask-image resource lifecycle

The source-aligned terminal resource-state publication, typed mask projection,
Paint effect suppression, and native-slot compositing rules follow Chromium
revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.
`NOTICE.chromium-mask-lifecycle` preserves the original source-specific notices and URLs.
The Chromium/Blink license texts already preserved above remain applicable.

## SVG consecutive moves and empty paths

The SVG geometry producer and Paint validity repair follow Chromium revision
`6c1d401fcca5e1b0030563a90c2f2bba168e0c15` and its DEPS-pinned Skia revision
`cacf77bdba7ba7df8ea7236d7e14b08c658ff368`.
`NOTICE.chromium-svg-empty-contours` preserves source-specific notices;
the Skia BSD license is retained unchanged in `crates/base/skia/LICENSE`.

## DOM template primitives

The native attribute-list bindings and destination-owned import/clone connection
follow Chromium revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.
`NOTICE.chromium-dom-template-primitives` preserves pinned source-specific notices.
The existing Chromium and Blink license texts remain applicable.

## Native HTML slot bindings

`NOTICE.chromium-html-slot-bindings` records pinned Blink IDL, constructor,
assignment and flattening source attribution for the native slot binding slice.

## Native custom-element definitions and reactions

The native registry, definition metadata, element state and scoped reaction
queues, together with their host constructor/callback bindings, follow Chromium
revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.

`NOTICE.chromium-custom-elements` preserves the original source-specific
notices and pinned official URLs. The existing `LICENSE.chromium`,
`LICENSE-LGPL-2` and `LICENSE-LGPL-2.1` texts remain applicable; the Chromium
BSD license does not replace the LGPL notices on the DOM integration sources.

## Ordinary DOM property descriptors

The ordinary DOM-node descriptor and declaring-interface native receiver bridge
follows Chromium revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.
`NOTICE.chromium-dom-property-descriptors` preserves the
original source-specific notices, pinned URLs and source SHA-256 hashes.

The existing `LICENSE.chromium`, `LICENSE-LGPL-2` and `LICENSE-LGPL-2.1` texts
remain applicable. Chromium's root BSD license does not replace the LGPL terms
on the referenced DOM/HTML IDL files. Existing QuickJS license and attribution
remain unchanged; this binding slice reuses its existing language semantics.

## HTML hidden presentation hint

The native production style resolver's HTML hidden-attribute hint follows
Chromium revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.
`NOTICE.chromium-html-hidden` preserves its pinned source attribution.
Existing Chromium/Blink license texts remain applicable; source-specific
LGPL notices are preserved and not replaced by Chromium's root BSD license.

## Composed event paths and dispatch lifetime

The DOM-owned slot-aware event-path snapshot, tree-scope target retargeting,
closed-root path filtering and interaction/WebAPI dispatch lifetime follow
Chromium revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.
`NOTICE.chromium-event-path` preserves the original source-specific copyright
and license headers, pinned official URLs and source SHA-256 hashes.

The existing Chromium and Blink license texts remain applicable. The Chromium
root BSD license does not replace GNU Library GPL notices on the referenced
Event, EventDispatcher and DOM integration sources.

## Root scrollbars and viewport geometry

The root scrollbar ownership, overflow propagation, native client geometry and
viewport invalidation integration follows Chromium revision
`6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.
`NOTICE.chromium-root-scrollbars` preserves the original notices.
Source-specific LGPL and Apple notices remain applicable; the Chromium root
BSD license does not replace those terms.

## Connected shadow image resources

The resource admission and completion-event adapter includes shadow consumers
following Chromium revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.
`NOTICE.chromium-shadow-images` preserves the
pinned official URLs, hashes and original source-specific copyright/license
notices. Existing Chromium, LGPL and Apple terms remain applicable.

## SVG text visual bounds

The SVG parent bounds, native shadow extents and SVG paint-bounds projection follow Chromium revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`. See `NOTICE.chromium-svg-text-bounds` for original source headers, URLs and license attribution.

## Named font alternates

Native feature-value parsing, the shared scoped alias registry, immutable
per-requested-family font resolution, active stylesheet ordering and reshape
invalidation follow Chromium revision
`6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.
`NOTICE.chromium-font-alternates` preserves source-specific notices.
The existing BSD, LGPL and Apple license texts remain applicable.

## Print page selectors and geometry

The page cascade in `crates/style/resolve/resolver`, viewport unit
conversion and list styles in `crates/style/resolve/style_builder`,
marker attachment in `crates/dom/dom`, page geometry and
counter scopes in `crates/layout/paged`, generated text in
`crates/layout/inline/inline_layout` and `crates/layout/layout_base`, and
predefined counter representations in `crates/layout/layout_style` and
`crates/layout/list_markers` follow Chromium revision
`6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.
`NOTICE.chromium-page-styles` records the individual sources and notices.
`NOTICE.chromium-root-scrollbars` covers the shared LayoutView and
LocalFrameView sources for the initial containing block.
`NOTICE.chromium-shadow-images` covers StyleResolverState and its
length conversion invalidation.
The corresponding texts are in `LICENSE-LGPL-2`, `LICENSE-LGPL-2.1`
and `LICENSE.chromium`.

## Generated quotation marks

The anonymous inline quote, page margin nesting, HTML language hints
and locale fallback follow Chromium
`6c1d401fcca5e1b0030563a90c2f2bba168e0c15`. The generated delimiter table
uses its ICU revision `8cc91d9b6ab9991802fd208ee03a69714fd0251c`.
See `NOTICE.chromium-quotes` for source locations, notices and the
Unicode license. The archive and generation command are described in
`crates/text/text_break/generate_quotes.py`.
