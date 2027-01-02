//! Check the Page's ownership tree independently of the browser build.
use super::{all_rust_files, normalize, parse_manifest, root};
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
    let mut statements = new.block.stmts.as_slice();
    if owner == "DocumentEngines" {
        // The frame receives the actual instances, not their constructors.
        for split in [
            "let (style, new_style, style_inputs) = match style {
                Some((engine, create, inputs)) => (Some(engine), Some(create), Some(inputs)),
                None => (None, None, None),
            };",
            "let (layout, new_layout) = layout.unzip();",
        ] {
            assert_eq!(statements.first(), Some(&syn::parse_str::<Stmt>(split).unwrap()));
            statements = &statements[1..];
        }
    }
    let [Stmt::Expr(Expr::Struct(init), None)] = statements else {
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
        if owner == "DocumentEngines" && (name == "layout" || name == "style") {
            let engine = if name == "style" { "IStyleEngine" } else { "ILayoutEngine" };
            let ty = syn::parse_str::<Type>(&format!("Option<Rc<RefCell<dyn {engine}>>>")).unwrap();
            assert!(fields.iter().any(|f| f.ident.as_ref() == Some(name) && f.ty == ty));
            assert!(init.fields.iter().any(|f| f.member == Member::Named(name.clone())
                && f.expr == syn::parse_str::<Expr>(&name.to_string()).unwrap()));
            continue;
        }
        // Frame and active readers share the same animation timeline.
        // Check both the exact field type and the value passed into RefCell.
        if owner == "DocumentEngines" && name == "animation" {
            let field_ty = syn::parse_str::<Type>(&format!("Rc<RefCell<{expected}>>")).unwrap();
            assert!(fields.iter().any(|f| f.ident.as_ref() == Some(name) && f.ty == field_ty));
            let wrapped = syn::parse_str::<Expr>("Rc::new(RefCell::new(animation))").unwrap();
            assert!(init.fields.iter().any(|f| f.member == Member::Named(name.clone())
                && f.expr == wrapped));
            continue;
        }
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
        &items("browser/browser_app/src/lib.rs"),
        "BrowserApp",
        &["BrowserSession", "BrowserRenderer"],
    );
    check_slots(
        &items("browser/browser_renderer/src/lib.rs"),
        "BrowserRenderer",
        &["PageThreadScheduler", "CompositorThread", "Arc<dyn Executor>"],
    );
    check_slots(
        &items("browser/browser/src/page/page_rendering.rs"),
        "PageRendering",
        &[
            "DocumentEngines",
            "Rc<dyn IDocumentParserEngine>",
            "Box<dyn IResourceFetchEngine>",
            "Box<dyn IDecodeEngine>",
            "Option<Rc<RefCell<dyn URLLoader>>>",
            "Option<Box<dyn XMLHttpRequestTransport>>",
            "Option<Rc<dyn PagePaint>>",
            "Option<Box<dyn ICompositorEngine>>",
            "Option<InteractionModule>",
            "Option<crate::DocumentEventEngine>",
        ],
    );
    check_slots(
        &items("browser/browser/src/page/document_engines.rs"),
        "DocumentEngines",
        &[
            "Rc<dyn document::engine::IDocumentEngine>",
            "Option<StyleInstances>",
            "Option<LayoutInstances>",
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
/// Loader's own table checks the loading subtrees.
#[test]
fn page_engine_modules_follow_the_assembly_tree() {
    let crates = normalize(&root()).join("crates");
    let browser = crates.join("browser/browser");
    let assembly = parse_manifest(&browser);
    let app = crates.join("browser/browser_app");
    let profile = crates.join("browser/browser_profile");
    let window = crates.join("browser/browser_window");
    let renderer = crates.join("browser/browser_renderer");
    let contents = crates.join("browser/web_contents");
    assert!(parse_manifest(&app).deps.contains(&profile));
    assert!(!assembly.deps.contains(&profile));
    assert!(!parse_manifest(&window).deps.contains(&profile));
    assert!(!parse_manifest(&profile).deps.contains(&browser));
    assert!(!parse_manifest(&profile).deps.contains(&app));
    assert!(!parse_manifest(&profile).deps.contains(&window));
    assert!(!assembly.deps.contains(&contents));
    assert!(!assembly.deps.contains(&window));
    assert!(!assembly.deps.contains(&renderer));
    for (package, children) in [
        (&app, [&window, &renderer]),
        (&window, [&renderer, &contents]),
    ] {
        let manifest = parse_manifest(package);
        for child in children {
            assert!(
                manifest.deps.contains(child),
                "{} must use {}",
                manifest.name,
                child.display()
            );
        }
    }
    for package in [&renderer, &contents] {
        let manifest = parse_manifest(package);
        assert!(!manifest.deps.contains(&app));
        assert!(!manifest.deps.contains(&window));
        assert!(!manifest.deps.contains(&browser));
        assert!(!manifest.deps.contains(&profile));
    }
    for package in [&app, &profile, &renderer, &contents] {
        let src = package.join("src");
        let mut files = Vec::new();
        all_rust_files(&src, &mut files);
        for file in files {
            assert_eq!(file.parent(), Some(src.as_path()), "{}", file.display());
        }
    }
    for (family, name, dependencies) in [
        (
            "browser",
            "document_engines",
            ["browser/document/document", "style/style", "layout/layout", "animation/animation"],
        ),
        (
            "compositor",
            "main_compositor",
            [
                "layerize/layerize",
                "graphics/raster/raster",
                "paint/paint",
                "renderer/software/software_renderer",
            ],
        ),
    ] {
        let group = crates.join(family).join(name);
        let manifest = parse_manifest(&group);
        assert_eq!(manifest.name, name);
        assert!(
            assembly.deps.contains(&group),
            "browser must assemble {name}"
        );
        for dep in dependencies {
            assert!(
                manifest.deps.contains(&crates.join(dep)),
                "{name} missing {dep}"
            );
        }
        assert!(!manifest.deps.contains(&browser));
        assert!(!manifest
            .deps
            .contains(&crates.join("compositor/compositor")));
        let src = group.join("src");
        let mut files = Vec::new();
        all_rust_files(&src, &mut files);
        for file in files {
            assert_eq!(file.parent(), Some(src.as_path()), "{}", file.display());
            let stem = file.file_stem().unwrap().to_str().unwrap();
            assert!(stem
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'));
        }
    }
    let readme = fs::read_to_string(crates.join("browser/README.md")).unwrap();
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
        ("├─ IDocumentParserEngine", "DocumentParserEngine"),
        ("├─ IResourceFetchEngine", "ResourceFetcher"),
        ("├─ IDecodeEngine", "DecodeEngine"),
        ("├─ IPaintEngine", "PaintEngine"),
        ("├─ ICompositorEngine", "MainCompositor"),
        ("├─ IInteractionEngine", "InteractionEngine"),
        ("└─ DocumentEventEngine", "DocumentEventEngine"),
        ("   └─ IEventDispatchEngine", "EventDispatchEngine"),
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

/// Only the window adapts platform events to its private command queue.
#[test]
fn browser_window_keeps_controller_protocol_private() {
    let root = items("browser/browser_window/src/lib.rs");
    assert!(root.iter().any(|item| matches!(item, Item::Mod(module)
        if module.ident == "controller" && matches!(module.vis, Visibility::Inherited))));
    for item in root {
        match item {
            Item::Mod(module) if matches!(module.vis, Visibility::Public(_)) => {
                assert_ne!(module.ident, "host");
                assert_ne!(module.ident, "engine");
            }
            Item::Use(export) if matches!(export.vis, Visibility::Public(_)) => {
                check_window_export(&export.tree);
            }
            _ => {}
        }
    }
}

fn check_window_export(tree: &syn::UseTree) {
    use syn::UseTree;
    let name = match tree {
        UseTree::Path(path) => return check_window_export(&path.tree),
        UseTree::Group(group) => return group.items.iter().for_each(check_window_export),
        UseTree::Glob(_) => panic!("name the public window exports explicitly"),
        UseTree::Name(name) => &name.ident,
        UseTree::Rename(rename) => &rename.ident,
    };
    for private in [
        "Command",
        "Output",
        "FrameMailbox",
        "OrderedBeginFrameSource",
        "ResizeRequest",
        "DisplayTarget",
        "Connection",
        "Surface",
    ] {
        assert_ne!(name, private, "the window owns its controller protocol");
    }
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
        // DocumentEngines owns animation sampling. Its document receives only values.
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
                // Page also creates standalone documents in parse_html.
                // The resident document is assembled by DocumentEngines.
                if name == "document" && caller == "document_engines" {
                    continue;
                }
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

/// LocalFrame owns each installed engine. A temporary document snapshot
/// may cross script dispatch, but the frame never stores it as a unit.
#[test]
fn page_engine_slots_are_resident_on_local_frame() {
    let source = items("browser/browser/src/page/local_frame.rs");
    let fields = source.iter().find_map(|item| match item {
        Item::Struct(frame) if frame.ident == "LocalFrame" => Some(&frame.fields),
        _ => None,
    }).expect("LocalFrame");
    for (name, ty) in [
        ("document", "RefCell<Option<Rc<dyn document::engine::IDocumentEngine>>>"),
        ("style", "RefCell<Option<Rc<RefCell<dyn IStyleEngine>>>>"),
        ("layout", "RefCell<Option<Rc<RefCell<dyn ILayoutEngine>>>>"),
        ("animation", "RefCell<Option<Rc<RefCell<Box<dyn animation::IAnimationEngine>>>>>"),
        ("loader", "std::cell::OnceCell<Rc<dyn loader::IFrameLoaderEngine>>"),
    ] {
        let expected = syn::parse_str::<Type>(ty).unwrap();
        assert!(fields.iter().any(|f| f.ident.as_ref().is_some_and(|id| id == name)
            && f.ty == expected), "LocalFrame.{name} should hold {ty}");
    }
}

#[test]
fn page_engine_style_lifecycle_has_two_methods() {
    let source = items("style/style/src/engine/lifecycle.rs");
    let contract = source.iter().find_map(|item| match item {
        Item::Trait(t) if t.ident == "IStyleEngine" => Some(t),
        _ => None,
    }).expect("IStyleEngine");
    let mut methods: Vec<_> = contract.items.iter().filter_map(|item| match item {
        syn::TraitItem::Fn(f) => Some(f.sig.ident.to_string()),
        _ => None,
    }).collect();
    methods.sort();
    assert_eq!(methods, ["Query", "RecalcStyle"]);
}
