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

Both parents use the same constructors for their default assemblies.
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
| ├─ `IPaintPropertyTreeBuilder` | [paint_properties](paint_properties/src/engine.rs) | Updated transform, clip, effect and scroll slots and the child transform context |
| ├─ `ICullRectUpdater` | [culling](culling/src/engine.rs) | Coverage, mapping and the decision to refresh after scrolling |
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

[Paint's scroll admission](../paint/src/paint_engine.rs) queries
`IPrePaintEngine::HasScrolledEnough`. The default walk delegates to its
selected updater, including when no new walk has started. A custom
`ICullRectUpdater` can inherit the default hysteresis or override it.

[The browser snapshot fixture](../../browser/browser/src/page/layout_output_tests/pre_paint.rs)
decorates all six instances. The [caller](../../browser/browser/src/page/layout_output_tests.rs)
checks their use across two documents, table propagation, scroll admission
and the resulting pixels. [The package checks](../../../tools/crate_ladder/tests/ladder.rs)
guard the direct dependency edges.
