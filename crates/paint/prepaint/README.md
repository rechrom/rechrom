# PrePaint

Paint supplies one `IPrePaintEngine` to `PaintEngine::new`. The default
`PrePaintEngine` is [PrePaintTreeWalk](prepaint/src/walk.rs). It owns the
document's Layout leases and live property store, determines visit order
and commits the results. [A fragment visit](prepaint/src/visit.rs) lends
the current slots to the property builder and maps the resulting cull
rectangles with the selected updater.

## Select the engines

Import the public types from `paint::registry::pre_paint`. For example, an
embedder that supplies its own cell policy can keep the default object and
box policies.

```rust
use paint::registry::pre_paint::{
    BoxPaintInvalidator, CullRectUpdater, ICellInvalidationEngine,
    ObjectPaintInvalidator, PaintInvalidator, PaintPropertyTreeBuilder, PrePaintEngine,
};

fn with_cell_policy(cells: Box<dyn ICellInvalidationEngine>) -> PrePaintEngine {
    let invalidator = PaintInvalidator::new(
        Box::new(ObjectPaintInvalidator),
        Box::new(BoxPaintInvalidator::default()),
        cells,
    );
    PrePaintEngine::new(
        Default::default(),
        Box::new(PaintPropertyTreeBuilder),
        Box::new(invalidator),
        Box::new(CullRectUpdater),
    )
}
```

Page and standalone Paint select the standard walk with
`PrePaintEngine::default_in(owner)`. It calls `PrePaintEngine::new` with the
default builder, invalidator and updater. `PaintInvalidator::default` in turn
uses `PaintInvalidator::new` to supply its three policies.
`ResetForDocument` runs on the six selected children before the walk drops
the old leases. An engine releases references into the previous document
during reset. Its instance stays in its parent's slot.

## Follow the calls

`prepaint/` in the Paint directory and its `invalidation/` subdirectory
group packages. Each package linked below has its own Cargo manifest and
a flat `src/`. Indentation follows the constructor that receives the instance.

| Engine | Package and implementation | What the caller receives |
| --- | --- | --- |
| `IPrePaintEngine` | [prepaint](prepaint/src/walk.rs) | Walked occurrences, retained state and property nodes |
| ├─ `IPaintPropertyTreeBuilder` | [paint_properties](paint_properties/src/engine.rs) | Property slots, child transform context, fixed backgrounds and flex/grid item classification |
| ├─ `ICullRectUpdater` | [culling](culling/src/engine.rs) | Expansion, mapping, layer cull writes, dirty flags and scroll admission |
| └─ `IPaintInvalidator` | [invalidation](invalidation/invalidation/src/engine.rs) | Ordered invalidation, pending clients and table propagation |
| 　 ├─ `IObjectInvalidationEngine` | [object_invalidation](invalidation/object_invalidation/src/engine.rs) | Object reason and changes to display item clients |
| 　 ├─ `IBoxInvalidationEngine` | [box_invalidation](invalidation/box_invalidation/src/engine.rs) | Geometry comparisons, view background state and a refined reason |
| 　 └─ `ICellInvalidationEngine` | [cell_invalidation](invalidation/cell_invalidation/src/engine.rs) | Cell geometry changes and each ancestor's invalidate and propagate flags |

The walk, builder and updater share [prepaint_data](prepaint_data/src/lib.rs).
The invalidator, object and box implementations share
[invalidation_data](invalidation/invalidation_data/src/lib.rs). The cell
implementation reads the layout fragment and offsets directly. It can
request a client change without importing the object implementation.

For a cell, the invalidator compares the old geometry before the box saves
its new geometry. It computes the object reason before saving visibility,
lets the box refine the reason and then updates the object clients. It saves
box geometry last. On the way back up, a change visits the row and section
and stops at the table. The parent routes ancestor client changes through
the supplied object engine. Blocks use the same box calculation. The
selection and drag caret inputs remain with their existing document owners.

Both rebuilt and retained visits ask the selected property builder whether a
fixed background scrolls with its containing block and whether children are
flex or grid items. The walk reports property changes to the selected
updater, lends it [the two layer cull slots](prepaint_data/src/cull.rs) and
calls `FinishUpdate` after traversal. The walk retains the source lease and
schedules repaints.

[Paint's scroll admission](../paint/src/paint_engine.rs) queries
`IPrePaintEngine::HasScrolledEnough`. The default walk delegates to its
selected updater, including when no new walk has started. A custom
`ICullRectUpdater` can inherit the default hysteresis or override it. Its
`ExpansionRatio` applies to ordinary mapping, direct transforms and default
scroll admission. [Special paint](prepaint/src/special.rs) maps with zero
expansion through the same updater. The scope saves the original rectangles
before each override and restores them on drop.

[Paginated painting](../../layout/README.md) uses zero expansion too.
[PageProperties](prepaint/src/pagination.rs) supplies the selected page's
stitched cull rectangle as the walk enters each page area. This lets the
same updater map the window into local layer space during the existing
visit. The page decoration branch keeps its infinite cull. See the
[cross-page examples](../../../docs/logs/architecture/layout-paged-layout.md#culling-the-continuous-flow).

## Resolve a fragment’s transforms

[ResolveFragmentTransforms](paint_properties/src/geometry.rs) reads the live
LayoutObject and emits each transform with its property role.
The [property builder](paint_properties/src/engine.rs) consumes those pairs
in order. It inserts the canvas transform after the paint offset and sticky
translations, before the authored transforms. An identity sticky node must
stay in this sequence whenever the box has sticky constraints.

[DOM client rects](prepaint/src/client_rects.rs) use the same calculation.
They supply the delta from the flat origin to the local property space and
append matrices to their ancestor stack. The query builds no property nodes.
PrePaint supplies zero delta and keeps the residual offset for descendants.
For example, a local offset of 0.25 and a sticky displacement of 0.5 produce
a translation of 1 and a residual of −0.25. The compositor receives the
original 0.25. See Blink’s `paint_property_tree_builder.cc` lines 579–584,
738–803, 917–940 and 4143–4157.

[Browser tests](../../browser/browser/src/page/layout_output_tests/pre_paint/geometry.rs)
read these slots through the parent's physical child links, which carry
the offset in the container. They also check SVG overflow and mask bounds.
The SVG snapping tests in the geometry module take the viewport and size
directly so they can exercise the optional inline scaling setting.

## Update properties between walks

[PrePaint](prepaint/src/properties.rs) owns the live property store. Paint
reads the viewport clip and the compositor update generation and cause.
Caret, link highlight and frame view changes request a compositor update
through `SetPaintArtifactCompositorNeedsUpdate`.

For [a scroll update](../paint/src/scroll_paint_update.rs), Paint gets
`ScrollTranslationInputs` for the existing slots and fills in Layout's
current scroll and sticky values. PrePaint validates the whole batch before
writing any node. A rejected batch leaves the nodes unchanged. On success
the same nodes are updated in place. Sticky changes invalidate the mapping
for the next walk. If Paint subsequently rejects coverage, the ordinary
walk sees the updated nodes. Both scroll paths use this contract.

Layout decides whether the local Scroll and ScrollTranslation are present
using the box's live scrollable area. The [builder](paint_properties/src/engine.rs)
takes both from a single `ViewScrollContainer()` read. Between walks a
changed position can update an existing pair. Adding or removing a pair
requires a walk.

[The fragment visit](prepaint/src/visit.rs) compares the transform, clip
and effect identities of the local border box before overwriting them.
A positioned descendant can inherit a new scroll translation even while
its own slots and cull rect stay unchanged. The walk reports the same
property change as a slot addition or removal so that the painting layer
records its chunks with the new nodes. An in-place value update preserves
identity. The [scroll lifecycle regression](../../browser/browser/tests/scroll_frame_lifecycle.rs)
covers entering and leaving this state, and editing an inset clip on the
same box.

## Verify the selection

[The browser snapshot fixture](../../browser/browser/src/page/layout_output_tests/pre_paint.rs)
[replaces one slot at a time](../../browser/browser/src/page/layout_output_tests/pre_paint/independent.rs),
including the entire walk, through the public Paint API. Each selection
stays in place across two documents and is released with the Page.
[The replacement walk](../../browser/browser/src/page/layout_output_tests/pre_paint/walk.rs)
checks rejection of the first scroll batch and acceptance of the next one.
A compositor scroll then advances the property generation while preserving
the recording without another walk.

The [same caller](../../browser/browser/src/page/layout_output_tests.rs)
also decorates all six children together. It checks table propagation, scroll admission,
a custom expansion ratio, drag-image cull restoration and the resulting
pixels. It then scrolls the second document. The builder must classify
more nodes than it rebuilds because the walk also needs a child context
from retained parents. [The package checks](../../../tools/crate_ladder/tests/ladder.rs)
guard the direct dependency edges.
