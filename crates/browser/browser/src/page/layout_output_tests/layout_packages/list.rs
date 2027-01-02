//! An inside disc used to omit its logical margins. Exercise the supplied
//! symbol width, the real ::marker box and the post-layout editing query.
use layout::lifecycle::PaintInputScope as _;
use super::*;
use foundation::AtomicString;
use layout::registry::{
    BoxFragmentBuilder, IListLayoutEngine, ListLayoutEngine, OutsideMarkerPlacement,
    PhysicalFragment, StyleChangeContext, StyleDifference,
};
use std::sync::atomic::Ordering::Relaxed;

#[derive(Default)]
struct Markers {
    created: AtomicUsize,
    styles: AtomicUsize,
    inputs: AtomicUsize,
    attached_or_removed: AtomicUsize,
    texts: AtomicUsize,
    generated: std::sync::Mutex<Vec<String>>,
    updates: AtomicUsize,
    symbols: AtomicUsize,
    outside: AtomicUsize,
    placements: std::sync::Mutex<Vec<bool>>,
    shift: AtomicUsize,
    ordinals: AtomicUsize,
}

impl ILayoutObjectFactory for Markers {
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        style: &ComputedStyle,
    ) -> *mut LayoutObject {
        self.created.fetch_add(1, Relaxed);
        ListLayoutEngine.Create(creation, style)
    }
}

impl IListLayoutEngine for Markers {
    fn PerformanceOwner(&self) -> &'static str {
        ListLayoutEngine.PerformanceOwner()
    }
    fn ItemInsertedOrRemoved(&self, item: &LayoutObject) {
        self.attached_or_removed.fetch_add(1, Relaxed);
        ListLayoutEngine.ItemInsertedOrRemoved(item);
    }
    fn UpdateFromElement(&self, node: layout::registry::LiveNode<'_>) {
        self.inputs.fetch_add(1, Relaxed);
        ListLayoutEngine.UpdateFromElement(node);
    }
    fn ListItemCounter(
        &self,
        node: layout::registry::LiveNode<'_>,
    ) -> Option<layout_style::style::counter_directives::CounterDirectives> {
        let mut directive = ListLayoutEngine.ListItemCounter(node)?;
        if node.IsHTMLElement("ol") {
            directive.SetResetValue(directive.ResetValueInt64().unwrap() + 40);
        }
        Some(directive)
    }
    fn StyleDidChange(
        &self,
        item: &mut LayoutObject,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &StyleChangeContext,
    ) {
        self.styles.fetch_add(1, Relaxed);
        ListLayoutEngine.StyleDidChange(item, difference, old_style, new_style, context);
    }
    fn SubtreeDidChange(&self, object: &mut LayoutObject) {
        ListLayoutEngine.SubtreeDidChange(object);
    }
    fn MarkerText(&self, node: layout::registry::LiveNode<'_>, style: &ComputedStyle) -> String {
        self.texts.fetch_add(1, Relaxed);
        let text = ListLayoutEngine.MarkerText(node, style);
        self.generated.lock().unwrap().push(text.clone());
        text
    }
    fn UpdateMarkerText(&self, object: &mut LayoutObject) {
        self.updates.fetch_add(1, Relaxed);
        ListLayoutEngine.UpdateMarkerText(object);
    }
    fn MarkerOccupiesWholeLine(&self, marker: &LayoutObject) -> bool {
        ListLayoutEngine.MarkerOccupiesWholeLine(marker)
    }
    fn SymbolMarkerText(&self, item: &LayoutObject) -> *const LayoutObject {
        ListLayoutEngine.SymbolMarkerText(item)
    }
    fn SymbolWidth(&self, _: &ComputedStyle, _: &AtomicString) -> LayoutUnit {
        self.symbols.fetch_add(1, Relaxed);
        LayoutUnit::from_signed(13)
    }
    fn RelativeSymbolMarkerRect(
        &self,
        style: &ComputedStyle,
        list_style: &AtomicString,
        width: LayoutUnit,
    ) -> foundation::PhysicalRect {
        ListLayoutEngine.RelativeSymbolMarkerRect(style, list_style, width)
    }
    fn OutsideMarkerInlineOffset(&self, marker: &LayoutObject, width: LayoutUnit) -> LayoutUnit {
        self.outside.fetch_add(1, Relaxed);
        ListLayoutEngine.OutsideMarkerInlineOffset(marker, width)
    }
    fn OutsideMarkerBaseline(
        &self,
        direction: foundation::WritingDirectionMode,
        content: &PhysicalFragment,
    ) -> Option<LayoutUnit> {
        ListLayoutEngine.OutsideMarkerBaseline(direction, content)
            .map(|value| value + LayoutUnit::from_signed(self.shift.load(Relaxed) as i32))
    }
    fn PositionOutsideMarker(
        &self,
        marker: &LayoutObject,
        result: &LayoutResult,
        builder: &mut BoxFragmentBuilder,
        placement: OutsideMarkerPlacement<'_>,
    ) {
        let aligned = matches!(placement, OutsideMarkerPlacement::Aligned { .. });
        self.placements.lock().unwrap().push(aligned);
        ListLayoutEngine.PositionOutsideMarker(marker, result, builder, placement);
    }
    fn ListItemValue(&self, item: &LayoutObject) -> Option<i32> {
        self.ordinals.fetch_add(1, Relaxed);
        ListLayoutEngine.ListItemValue(item).map(|value| value + 40)
    }
}

fn ordinal(page: &Page, name: &str) -> Option<i32> {
    let _lease = page.LeaseLayoutDocument().unwrap();
    let engine = page.TryGetLayoutEngine().unwrap();
    let query = engine.Query();
    let output = query.Output().unwrap();
    let item = output.Node(id(&page.state, name)).unwrap();
    item.EditingListItemValue()
}

#[test]
fn supplied_list_service_owns_marker_spacing_and_editing_ordinals() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let list = Arc::new(Markers::default());
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            list: Some(list.clone()),
            ..Default::default()
        });
        let mut rendering = styled_engines();
        rendering.initial.SetTestLayout(crate::layout_instances(registry, Default::default()));
        let mut host = constraints();
        host.fonts = vec![layout::values::FontFace {
            family: "ListFixture".into(),
            bytes: include_bytes!("../../../../../../../assets/fonts/Roboto-Regular.ttf")
                .as_slice()
                .into(),
            ..Default::default()
        }]
        .into();
        let mut page = context.assemble_page(host, None, None, rendering).unwrap();
        let counts = || {
            [
                list.created.load(Relaxed),
                list.attached_or_removed.load(Relaxed),
                list.texts.load(Relaxed),
                list.updates.load(Relaxed),
                list.symbols.load(Relaxed),
                list.outside.load(Relaxed),
            ]
        };
        for (attrs, item, initial, next) in
            [("start=8", "last", 9, 10), ("reversed", "first", 2, 3)]
        {
            let before = counts();
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><style>ol{{list-style:disc outside;font:16px/24px ListFixture}}
                span{{display:inline-block;width:24px;height:12px}}</style>
                <ol {attrs}><li id="first"><span></span></li><li id="middle" style="display:none"><span></span></li><li id="last" style="list-style-position:inside"><span id="child"></span></li></ol>"#
            )).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let x = |name| geometry(&page.state, id(&page.state, name))[0].x;
            // Inline start -1px, injected symbol 13px, inline end 1em.
            assert_eq!(x("child") - x("last"), 28.);
            let clean = counts();
            assert!(
                before
                    .into_iter()
                    .zip(clean)
                    .all(|(old, current)| current > old),
                "{before:?} -> {clean:?}"
            );
            let reads = list.ordinals.load(Relaxed);
            assert_eq!(ordinal(&page, item), Some(initial + 40));
            assert_eq!(ordinal(&page, "child"), None);
            assert_eq!(list.ordinals.load(Relaxed), reads + 1);
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(counts(), clean);
            for (display, expected) in [("list-item", next), ("none", initial)] {
                let events = list.attached_or_removed.load(Relaxed);
                page.ApplyDOMMutation(DOMMutation {
                    mutation_type: DOMMutationType::kSetAttribute,
                    target_node_id: id(&page.state, "middle"),
                    name: "style".into(),
                    value: format!("display:{display}").into(),
                    ..Default::default()
                })
                .unwrap();
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                assert!(
                    list.attached_or_removed.load(Relaxed) > events,
                    "{attrs} {display}"
                );
                assert_eq!(
                    ordinal(&page, item),
                    Some(expected + 40),
                    "{attrs} {display}"
                );
            }
            assert_eq!(Arc::strong_count(&list), 2);
        }
        drop(page);
        assert_eq!(Arc::strong_count(&list), 1);
    });
}

#[test]
fn list_markers_use_predefined_counter_representations_with_suffixes() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let list = Arc::new(Markers::default());
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            list: Some(list.clone()),
            ..Default::default()
        });
        let mut rendering = styled_engines();
        rendering.initial.SetTestLayout(crate::layout_instances(registry.clone(), Default::default()));
        let mut page = context
            .assemble_page(constraints(), None, None, rendering)
            .unwrap();
        for (style, start, expected) in [
            ("lower-alpha", 27, "aa. "),
            ("upper-latin", 27, "AA. "),
            ("upper-roman", 49, "XLIX. "),
            ("lower-roman", 4000, "4000. "),
            ("decimal-leading-zero", 4, "04. "),
            ("hiragana", 2, "い、"),
            ("circle", 7, "◦ "),
        ] {
            list.generated.lock().unwrap().clear();
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><ol start="{start}" style="list-style-type:{style}"><li>item</li></ol>"#
            )).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let texts = list.generated.lock().unwrap();
            assert!(
                texts.iter().any(|text| text == expected),
                "{style} {texts:?}"
            );
        }
        // A value change can retain the middle item. The last marker
        // still has to see the new ordinal through the selected service.
        for display in ["list-item", "inline list-item"] {
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><style>li{{display:{display};list-style-position:inside}}</style>
                <ol start="99"><li>a</li><li id="middle">b</li><li>c</li></ol>"#
            )).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            list.generated.lock().unwrap().clear();
            let inputs = list.inputs.load(Relaxed);
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "middle"),
                name: "value".into(),
                value: "8".into(),
                ..Default::default()
            }).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert!(list.inputs.load(Relaxed) > inputs);
            let texts = list.generated.lock().unwrap();
            for expected in ["8. ", "9. "] {
                assert!(texts.iter().any(|text| text == expected), "{display} {texts:?}");
            }
        }
        assert!(list.styles.load(Relaxed) > 0);
    });
}

fn generated_counter_text(page: &Page) -> String {
    use layout::result::FragmentCursor;
    let doc = page.MainDocument();
    let layout = doc.Layout().borrow();
    layout.WithPaintInput(|result| {
        let mut walk = vec![result.FragmentCursor()];
        let mut text = String::new();
        while let Some(cursor) = walk.pop() {
            if let FragmentCursor::Inline { item, items, .. } = cursor {
                if item.IsText() {
                    assert!(unsafe { &*item.GetLayoutObject() }.IsCounter());
                    text.push_str(&item.Text(items).ToString().Utf8());
                }
            }
            let next = walk.len();
            walk.extend(cursor.Children());
            walk[next..].reverse();
        }
        text
    }).unwrap()
}

#[test]
fn generated_list_counters_use_the_selected_service_after_start_changes() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            list: Some(Arc::new(Markers::default())),
            ..Default::default()
        });
        let mut rendering = styled_engines();
        rendering.initial.SetTestLayout(crate::layout_instances(registry.clone(), Default::default()));
        let mut page = context
            .assemble_page(constraints(), None, None, rendering)
            .unwrap();
        page.ParseDocumentSource(
            "<!doctype html><style>li{list-style:none}li::before{content:counter(list-item)}</style>\
             <ol id=list start=7><li></li><li></li></ol>",
        ).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(generated_counter_text(&page), "4748");
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id(&page.state, "list"),
            name: "start".into(),
            value: "12".into(),
            ..Default::default()
        })
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        // HTML attributes invalidate default markers. Generated content
        // consumes the new list start at the next counter update.
        assert_eq!(generated_counter_text(&page), "4748");
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id(&page.state, "list"),
            name: "style".into(),
            value: "counter-reset:chapter 8".into(),
            ..Default::default()
        })
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(generated_counter_text(&page), "5253");
    });
}

#[test]
fn generated_counters_follow_siblings_containment_and_the_active_style_map() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = context
            .assemble_page(constraints(), None, None, layout_engines())
            .unwrap();
        page.ParseDocumentSource(r#"<!doctype html><style>
            body{margin:0;counter-reset:n 2}
            .x{counter-increment:n}
            .x::before{content:counters(n,".",Tag)}
            .x::after{content:counter(n)}
            #mid{display:none}
            #nest{counter-reset:n 9}
            </style><style id=defs>@counter-style Tag{system:extends upper-alpha;prefix:'[';suffix:']'}</style>
            <div id=first class=x></div><div id=mid class=x></div><section id=nest><div class=x></div></section><div class=x></div>"#).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(generated_counter_text(&page), "C3C.J10D4");
        // Only a counter update consumes new definitions. A sheet edit by
        // itself leaves the resident text intact (style_engine.cc:773-784).
        for (target, value, expected) in [
            ("first", "counter-increment:n 6", "H8H.J10I9"),
            ("mid", "display:block;counter-set:n 25", "H8Y25Y.J10Z26"),
            ("nest", "contain:style", "H8Y25Y.I.A1Z26"),
            ("mid", "display:none", "H8H.I.A1I9"),
            (
                "defs",
                "@counter-style Tag{system:extends lower-roman}",
                "H8H.I.A1I9",
            ),
            ("first", "counter-increment:n 4", "vi6vi.ix.i1vii7"),
            ("defs", "", "vi6vi.ix.i1vii7"),
            ("first", "counter-increment:n 2", "444.9.1155"),
        ] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: if target == "defs" {
                    DOMMutationType::kSetTextContent
                } else {
                    DOMMutationType::kSetAttribute
                },
                target_node_id: id(&page.state, target),
                name: "style".into(),
                value: value.into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(generated_counter_text(&page), expected, "{target} {value}");
        }
    });
}

#[test]
fn generated_counters_start_in_the_declaring_tree_after_collection() {
    use dom::persistent_document::{DOMNamespace, DOMShadowRootMode};
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = context
            .assemble_page(constraints(), None, None, layout_engines())
            .unwrap();
        page.ParseDocumentSource(r#"<!doctype html>
            <style>
              @counter-style Key {system:cyclic;symbols:A B}
              body {counter-reset:x 1}
              x-host::part(label)::before {content:counter(x,Key)}
            </style>
            <body id=body><x-host id=host><div></div></x-host>
            <div id=label part=label></div>"#).unwrap();
        {
            let host = id(&page.state, "host");
            let label = id(&page.state, "label");
            let main = page.MainDocument();
            let mut owner = main.document.borrow_mut();
            let document = owner.GetDocumentMut();
            let shadow = document.AttachShadowRoot(
                document.FindNodeById(host).unwrap(), DOMShadowRootMode::kOpen,
            );
            let style = document.CreateElementDefault(DOMNamespace::kHTML, "style".into());
            let rules = document.CreateText(
                "@counter-style Key {system:cyclic;symbols:X Y}
                 slot::slotted(div)::after {content:counters(x,'.',Key)}".into(),
            );
            document.AppendChild(style, rules);
            document.AppendChild(shadow, style);
            document.AppendChild(shadow, document.FindNodeById(label).unwrap());
            let slot = document.CreateElementDefault(DOMNamespace::kHTML, "slot".into());
            document.AppendChild(shadow, slot);
        }
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(generated_counter_text(&page), "AX");
        foundation::CollectLayoutHeapForTesting();
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id(&page.state, "body"),
            name: "style".into(),
            value: "counter-reset:x 2".into(),
            ..Default::default()
        }).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(generated_counter_text(&page), "BY");
    });
}

fn marker_page(context: &crate::BrowserContext, list: &Arc<Markers>) -> Page {
    let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
        list: Some(list.clone()),
        ..Default::default()
    });
    let mut rendering = styled_engines();
    rendering
        .initial
        .SetTestLayout(crate::layout_instances(registry, Default::default()));
    Page::new(PageConfig::new(context, 320., 200., rendering)).unwrap()
}

fn outside_marker_tops(page: &Page) -> Vec<i32> {
    let doc = page.MainDocument();
    let layout = doc.Layout().borrow();
    layout
        .WithPaintInput(|result| {
            let mut walk = vec![(result.FragmentCursor(), LayoutUnit::default())];
            let mut tops = Vec::new();
            while let Some((cursor, origin)) = walk.pop() {
                let top = origin + cursor.Offset().top;
                if unsafe { cursor.GetLayoutObject().as_ref() }
                    .is_some_and(LayoutObject::IsLayoutOutsideListMarker)
                {
                    tops.push(top.RawValue());
                } else {
                    walk.extend(cursor.Children().map(|child| (child, top)));
                }
            }
            tops
        })
        .unwrap()
}

#[test]
fn multicol_list_item_uses_the_selected_marker_once_across_columns_and_spanners() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let list = Arc::new(Markers::default());
        let mut page = marker_page(&context, &list);
        for (content, aligned) in [
            ("<div><span></span></div>", true),
            ("<div style='column-span:all;margin-top:9px'><span></span></div>", true),
            ("<div style='height:5px'></div><div style='break-before:column'><span></span></div>", false),
            ("", false),
        ] {
            let mut tops = Vec::new();
            for shift in [0, 3] {
                list.shift.store(shift, Relaxed);
                list.placements.lock().unwrap().clear();
                page.ParseDocumentSource(&format!(
                    "<!doctype html><style>body{{margin:0}}li{{margin-left:50px;width:210px;column-count:2;column-gap:10px;font:16px/24px sans-serif;list-style:disc outside}}span{{display:inline-block;width:20px;height:13px}}</style><li id=item>{content}</li>"
                )).unwrap();
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                assert_eq!(*list.placements.lock().unwrap(), [aligned], "{content}");
                let markers = outside_marker_tops(&page);
                assert_eq!(markers.len(), 1, "{content}");
                tops.push(markers[0]);
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                assert_eq!(*list.placements.lock().unwrap(), [aligned], "{content}");
            }
            let expected = if aligned { LayoutUnit::from_signed(3).RawValue() } else { 0 };
            assert_eq!(tops[1] - tops[0], expected, "{content}");
        }
        drop(page);
        assert_eq!(Arc::strong_count(&list), 1);
    });
}

#[test]
fn rtl_disc_remains_one_symbol_after_shaping_and_column_continuation() {
    use layout::result::FragmentCursor;

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let list = Arc::new(Markers::default());
        let mut page = marker_page(&context, &list);
        for columns in ["", "column-count:2;column-gap:10px;"] {
            page.ParseDocumentSource(&format!(
                "<!doctype html><style>body{{margin:0;columns:2;column-gap:0;height:90px;column-fill:auto}}
                li{{direction:rtl;list-style:disc outside;width:210px;font:16px/24px sans-serif;{columns}}}
                span{{display:inline-block;width:20px;height:13px}}</style><li id=item>{}</li>",
                "<div><span></span></div>".repeat(12)
            )).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(outside_marker_tops(&page), [0]);
            let doc = page.MainDocument();
            let layout = doc.Layout().borrow();
            let runs = layout
                .WithPaintInput(|result| {
                    let mut walk = vec![result.FragmentCursor()];
                    let mut runs = Vec::new();
                    while let Some(cursor) = walk.pop() {
                        if let FragmentCursor::Inline { item, items, .. } = cursor {
                            if item.IsText() {
                                runs.push((
                                    item.Text(items).ToString().Utf8(),
                                    cursor.Size().width,
                                ));
                            }
                        }
                        walk.extend(cursor.Children());
                    }
                    runs
                })
                .unwrap();
            // This service requests a 13px glyph. The suffix shares its run.
            assert_eq!(runs, [("• ".to_string(), LayoutUnit::from_signed(13))]);
        }
    });
}
