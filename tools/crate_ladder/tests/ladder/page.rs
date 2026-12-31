//! Check the Page's ownership tree independently of the browser build.
use super::root;
use std::fs;
use syn::{Expr, FnArg, ImplItem, Item, Member, Pat, Stmt, Type, Visibility};

/// An assembly slot must receive and keep the caller's instance. A matching
/// parameter alone can hide a discarded argument and a new default.
pub(super) fn check_slots(source: &[Item], owner: &str, args: &[&str]) {
    let ty: Type = syn::parse_str(owner).unwrap();
    let fields = source
        .iter()
        .find_map(|item| match item {
            Item::Struct(s) if s.ident == owner && matches!(s.vis, Visibility::Public(_)) => {
                Some(&s.fields)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing {owner}"));
    let new = source
        .iter()
        .find_map(|item| match item {
            Item::Impl(i) if i.trait_.is_none() && *i.self_ty == ty => {
                i.items.iter().find_map(|member| match member {
                    ImplItem::Fn(f)
                        if f.sig.ident == "new" && matches!(f.vis, Visibility::Public(_)) =>
                    {
                        Some(f)
                    }
                    _ => None,
                })
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing {owner}::new"));
    let [Stmt::Expr(Expr::Struct(init), None)] = new.block.stmts.as_slice() else {
        panic!("{owner}::new must retain the injected instances");
    };
    assert_eq!(new.sig.inputs.len(), args.len(), "{owner}::new");
    for (arg, expected) in new.sig.inputs.iter().zip(args) {
        let FnArg::Typed(p) = arg else {
            panic!("unexpected receiver on {owner}::new")
        };
        let Pat::Ident(id) = p.pat.as_ref() else {
            panic!("expected a named {owner} slot")
        };
        let name = &id.ident;
        assert_eq!(
            *p.ty,
            syn::parse_str::<Type>(expected).unwrap(),
            "{owner}.{name}"
        );
        assert!(
            fields
                .iter()
                .any(|f| f.ident.as_ref() == Some(name) && f.ty == *p.ty),
            "{owner}.{name} must store {expected}"
        );
        assert!(
            init.fields
                .iter()
                .any(|f| f.member == Member::Named(name.clone())
                    && matches!(&f.expr, Expr::Path(v) if v.path.is_ident(name))),
            "{owner}.{name} was replaced"
        );
    }
}

fn items(file: &str) -> Vec<Item> {
    let path = root().join("crates").join(file);
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    syn::parse_file(&text).unwrap().items
}

#[test]
fn page_engine_slots_keep_supplied_instances() {
    check_slots(
        &items("browser/browser/src/page/page_rendering.rs"),
        "PageRendering",
        &[
            "DocumentEngines",
            "Box<dyn PageLoader>",
            "Option<Rc<dyn PagePaint>>",
            "Option<Box<dyn ICompositorEngine>>",
            "Option<InteractionModule>",
        ],
    );
    check_slots(
        &items("browser/browser/src/page/document_engines.rs"),
        "DocumentEngines",
        &[
            "Rc<dyn document::engine::IDocumentEngine>",
            "Option<Rc<dyn PageStyle>>",
            "Option<Rc<dyn PageLayout>>",
            "Box<dyn animation::IAnimationEngine>",
        ],
    );
    check_slots(
        &items("paint/prepaint/invalidation/invalidation/src/engine.rs"),
        "PaintInvalidator",
        &[
            "Box<dyn IObjectInvalidationEngine>",
            "Box<dyn IBoxInvalidationEngine>",
            "Box<dyn ICellInvalidationEngine>",
        ],
    );
    check_slots(
        &items("animation/css/css_animations/src/engine.rs"),
        "CSSAnimationEngine",
        &[
            "Box<dyn ICSSTransitionEngine>",
            "Box<dyn ICompositorAnimationPlanningEngine>",
        ],
    );
    check_slots(
        &items("browser/document/document/src/owner.rs"),
        "DocumentEngine",
        &["Rc<RefCell<DOM>>", "DocumentComponents"],
    );
    check_slots(
        &items("browser/document/document_mutations/src/lib.rs"),
        "DocumentMutationEngine",
        &["Box<dyn IMarkupParserEngine>"],
    );
    check_slots(
        &items("browser/document/animation/document_animation/src/lib.rs"),
        "DocumentAnimationEngine",
        &["Box<dyn ICSSAnimationEventEngine>"],
    );
    check_slots(
        &items("browser/document/scroll/document_scroll/src/lib.rs"),
        "DocumentScrollEngine",
        &["Rc<dyn IScrollEventEngine>"],
    );
    check_slots(
        &items("browser/browser/src/page/interaction_module.rs"),
        "InteractionModule",
        &["Box<dyn interaction::embedder::IInteractionEngine>"],
    );
}

/// Each row names the actual contract and concrete owner under crates/.
/// Loader's own table checks the descendants of IPageLoaderEngine.
#[test]
fn page_engine_modules_follow_the_assembly_tree() {
    let readme = fs::read_to_string(root().join("crates/browser/README.md")).unwrap();
    let mut rows = readme
        .split_once("#### Page engine tree\n")
        .unwrap()
        .1
        .lines()
        .skip_while(|line| !line.starts_with("| `"))
        .take_while(|line| line.starts_with("| `"));
    for (node, expected_owner) in [
        ("PageRendering", "PageRendering"),
        ("├─ DocumentEngines", "DocumentEngines"),
        ("│  ├─ IDocumentEngine", "DocumentEngine"),
        ("│  │  ├─ IDocumentMutationEngine", "DocumentMutationEngine"),
        ("│  │  │  └─ IMarkupParserEngine", "MarkupParserEngine"),
        (
            "│  │  │     ├─ IHTMLFragmentParserEngine",
            "HTMLFragmentParserEngine",
        ),
        ("│  │  │     └─ IDOMParserEngine", "DOMParserEngine"),
        (
            "│  │  │        ├─ IHTMLDocumentParserEngine",
            "HTMLDocumentParserEngine",
        ),
        ("│  │  │        └─ IXMLParserEngine", "XMLParserEngine"),
        (
            "│  │  ├─ IDocumentAnimationEngine",
            "DocumentAnimationEngine",
        ),
        (
            "│  │  │  └─ ICSSAnimationEventEngine",
            "CSSAnimationEventEngine",
        ),
        ("│  │  └─ IDocumentScrollEngine", "DocumentScrollEngine"),
        ("│  │     └─ IScrollEventEngine", "ScrollEventEngine"),
        ("│  ├─ IStyleEngine", "DocumentStyleEngine"),
        ("│  ├─ ILayoutEngine", "LayoutEngine"),
        ("│  └─ IAnimationEngine", "AnimationEngine"),
        ("│     ├─ IAnimationTimelineEngine", "AnimationTimelineEngine"),
        ("│     ├─ ICSSAnimationEngine", "CSSAnimationEngine"),
        ("│     │  ├─ ICSSTransitionEngine", "CSSTransitionEngine"),
        ("│     │  └─ ICompositorAnimationPlanningEngine", "CompositorAnimationPlanningEngine"),
        ("│     └─ IWebAnimationEngine", "WebAnimationEngine"),
        ("├─ IPageLoaderEngine", "BrowserLoader"),
        ("├─ IPaintEngine", "PaintEngine"),
        ("├─ ICompositorEngine", "MainCompositor"),
        ("└─ IInteractionEngine", "InteractionEngine"),
    ] {
        let row = rows.next().expect("missing Page engine");
        let cells: Vec<_> = row.split('`').skip(1).step_by(2).collect();
        let &[label, contract, implementation, owner] = cells.as_slice() else {
            panic!("bad Page engine row {row}")
        };
        assert_eq!(label, node);
        let interface = node.split_whitespace().last().unwrap();
        assert_eq!(owner, expected_owner, "{node}");
        if interface == owner {
            assert_eq!(contract, "—");
        } else {
            assert!(
                items(contract)
                    .iter()
                    .any(|item| matches!(item, Item::Trait(t)
                if t.ident == interface && matches!(t.vis, Visibility::Public(_)))),
                "{interface} in {contract}"
            );
        }
        assert!(
            items(implementation)
                .iter()
                .any(|item| matches!(item, Item::Struct(s)
            if s.ident == owner && matches!(s.vis, Visibility::Public(_)))),
            "{owner} in {implementation}"
        );
    }
    assert!(rows.next().is_none(), "unregistered Page engine");
}

/// Only the mutation package chooses a markup parser. Window clients need
/// the contract alone, and the other document services cannot select siblings.
#[test]
fn document_packages_follow_the_assembly_tree() {
    let family = root().join("crates/browser/document");
    let graph = super::graph();
    let packages = [
        ("document", "browser"),
        ("document_contracts", "document"),
        ("document_mutations", "document"),
        ("animation/document_animation", "document"),
        ("animation/animation_events", "document_animation"),
        ("scroll/document_scroll", "document"),
        ("scroll/scroll_events", "document_scroll"),
    ];
    for (path, parent) in packages {
        let dir = family.join(path);
        let name = dir.file_name().unwrap().to_str().unwrap();
        assert_eq!(super::parse_manifest(&dir).name, name);
        let src = dir.join("src");
        let mut files = Vec::new();
        super::all_rust_files(&src, &mut files);
        assert!(files.contains(&src.join("lib.rs")));
        for file in files {
            assert_eq!(
                file.parent(),
                Some(src.as_path()),
                "nested module in {name}"
            );
        }
        assert_eq!(
            graph[name].contains("html_parser"),
            name == "document_mutations",
            "{name}"
        );
        // FrameDocument owns animation sampling. Its document receives only values.
        assert!(
            !graph[name].contains("animation"),
            "{name} selects the animation engine"
        );
        assert_eq!(
            graph[name].contains("animation_data"),
            matches!(
                name,
                "document" | "document_contracts" | "document_animation" | "animation_events"
            ),
            "animation values in {name}"
        );
        assert!(graph[parent].contains(name), "missing {parent} -> {name}");
        for (caller, deps) in &graph {
            if deps.contains(name) && caller != parent {
                assert!(
                    name == "document_contracts"
                        && matches!(caller.as_str(), "script_runner" | "document_scroll"),
                    "{caller} bypasses {parent} for {name}"
                );
            }
        }
    }
    assert!(graph["script_runner"].contains("document_contracts"));
}
