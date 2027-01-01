# Page names and stitched content rectangles

The [fixed page root](layout-paged-layout.md) already compared page names at
break opportunities. Two gaps prevented a reader from using the result.
The anonymous wrappers lost the name while building their fragments, and
a retained style update could reuse the previous sequence after a change
to the element's CSS `page` value.

## Path through Layout

| Owner | Responsibility |
|---|---|
| Style | Supplies the element's existing computed `Page()` atom. The initial `auto` value has a null atom. |
| Layout tree | Compares the two atoms for a changed style before admitting geometry reuse. A difference needs layout when the attached document is paginated. Both in-place restyling and managed object updates use this comparison. |
| `paged_layout` | The host-selected root still calls its own page area algorithm. Each anonymous border box and page container now builds its own space with child break propagation enabled. `BoxFragmentBuilder` forwards the first in-flow name. |
| `out_of_flow` | A simplified area created by the positioning algorithm takes its name from the previous area. The same paged root wraps the extra area. |
| `layout_base` | The output query borrows the live view. Its paginated root owns the page links. Replacing the document or rebuilding the tree leaves no separate page index to invalidate. |

`Query().Output()` after layout exposes the following zero-based queries.

- `PageCount()` returns zero for screen layout and one for a blank print document.
- `NamedPageAtIndex(i)` returns the propagated name, or a null atom for an
  unnamed page or an absent index. Use the count to distinguish them.
- `StitchedPageContentRect(i)` returns the content rectangle in document
  coordinates before viewport scrolling. It returns `None` for an absent
  page. The first area and the preceding break token determine the offset.
  This uses the same helper as child location updates. In vertical right-to-left
  flow later pages extend left of the first page. Page-local painting still
  starts at each sheet's origin.

These are reads on the shared tree. The selected parent and child retain
their `Measure` and `Layout` contracts. The old unresolved named-page
provider is gone.

## Source correspondence

Chromium `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`, under
`third_party/blink/renderer/core`.

- `layout/fragmentation_utils.cc:156-185,372-375` chooses a page name and
  requests a forced break when names differ.
- `css/css_properties.json5:5189-5201` defines the page atom. A page-only
  change can leave the generated invalidation flags empty. A retained print
  session needs the additional geometry check above.
- `layout/pagination_utils.cc:83-92`, `layout/paginated_root_layout_algorithm.cc:270-275`
  and `layout/page_container_layout_algorithm.cc:290-295` set up the wrapper spaces.
- `layout/simplified_oof_layout_algorithm.cc:19-26` propagates the previous
  area name when positioning adds a page.
- `layout/layout_view.cc:784-801` and `layout/pagination_utils.cc:338-368,397-454`
  read the container, name and stitched area from the current fragment tree.

## Remaining style boundary

The page area still has the dimensions supplied by the host. The CSS
`page` property selects breaks and names. Author `@page` rules do not yet
resize those areas. In Chromium, `css/page_rule_collector.cc:63-124,137-182`
matches the selector against the page name, index and document direction.
`css/resolver/style_resolver.cc:2182-2270` resolves the style.
`layout/paginated_root_layout_algorithm.cc:59-80` retries the same incoming
break token when the first layout discovers another name. That retry will
matter once page geometry can vary. Page margins and margin-box counters
also remain open.

## Verification

The [browser tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/paged.rs)
exercise real document updates through both layout and paint. The initial
regression retained three pages after `chapter` changed to `Cover`. The
corrected sequence below also matches a Chromium 156 print run with
selector-specific background colors used to identify the reference pages.

| Change to the third block | Page names in order | Last block's local top |
|---|---|---|
| `chapter` | Cover, chapter, unnamed | 0 px |
| `Cover` | Cover, unnamed | 0 px |
| `auto` | Cover, unnamed | 12 px |
| `cover` | Cover, cover, unnamed | 0 px |
| `chapter` again | Cover, chapter, unnamed | 0 px |

At 120 by 60 CSS pixels, 145 px of content in a named ancestor fills three
`chapter` areas before `appendix` starts. An absolutely positioned child at
130 px uses the third area at local y = 10 px. All three areas, including
the empty middle one, keep the in-flow name `report`. In vertical writing
with a 60 px page width, consecutive areas start at 0, −60 and −120 px
for right-to-left progression, or 0, 60 and 120 px for left-to-right
progression. The tests also check out-of-bounds reads, heap collection,
document replacement and reuse after returning to screen layout.
