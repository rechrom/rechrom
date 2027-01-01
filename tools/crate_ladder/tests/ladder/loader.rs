//! Match the documented assembly to Cargo packages and Rust source items.
use super::{all_rust_files, root, BTreeMap};
use std::fs;
use syn::{FnArg, ImplItem, Item, Type, Visibility};

pub(super) const PACKAGES: &[(&str, &str)] = &[
    ("loader", "loader"),
    ("page", "page"),
    ("page_contracts", "page_contracts"),
    ("frame", "frame"),
    ("frame_contracts", "frame_contracts"),
    ("loading/load_loop", "load_loop"),
    ("loading/loader_contracts", "loader_contracts"),
    ("loading/document/document_loader", "document_loader"),
    ("loading/document/document_state", "document_state"),
    (
        "loading/document/parser/parser_contracts",
        "parser_contracts",
    ),
    ("loading/document/parser/document_parser", "document_parser"),
    ("loading/document/parser/html_parser", "html_parser"),
    ("loading/document/parser/dom_parser", "dom_parser"),
    ("loading/document/parser/html", "html"),
    ("loading/document/parser/html_scanner", "html_scanner"),
    ("loading/document/parser/tokenizer", "tokenizer"),
    ("loading/document/parser/html_tokens", "html_tokens"),
    ("loading/document/parser/html_input", "html_input"),
    ("loading/document/parser/xml_parser", "xml_parser"),
    ("fetch/fetcher", "fetcher"),
    ("fetch/resources", "resources"),
    ("fetch/document_fetch", "document_fetch"),
    ("fetch/resource_load", "resource_load"),
    ("decode/decoder", "decoder"),
    ("decode/bitmap", "bitmap"),
    ("decode/document_images", "document_images"),
    ("decode/decode_contracts", "decode_contracts"),
    ("decode/image_codec", "image_codec"),
    ("decode/avif_decoder", "avif_decoder"),
    ("image_decoders", "image_decoders"),
    ("network/url_loader", "url_loader"),
    ("network/data_url", "data_url"),
    ("network/file_url", "file_url"),
    ("network/cors", "cors"),
    ("network/http_client", "http_client"),
    ("network/http_exchange", "http_exchange"),
    ("network/xhr_contracts", "xhr_contracts"),
    ("network/xhr", "xhr"),
    ("network/transport", "transport"),
    ("network/websocket", "websocket"),
    ("network/native_websocket", "native_websocket"),
    ("network/cookies", "cookies"),
    ("network/filename", "filename"),
];

#[test]
fn loader_packages_match_rust_layout() {
    let root = root().join("crates/loader");
    for &(path, package) in PACKAGES {
        let dir = root.join(path);
        assert_eq!(dir.file_name().unwrap(), package);
        let src = dir.join("src");
        assert!(src.join("lib.rs").is_file(), "{package} needs a crate root");
        let mut files = Vec::new();
        all_rust_files(&src, &mut files);
        for file in files {
            let stem = file.file_stem().unwrap().to_str().unwrap();
            assert!(
                stem.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
                "expected lowercase snake_case in {}",
                file.display()
            );
            // Single-word stems and file counts remain design preferences.
            assert_eq!(
                file.parent(),
                Some(src.as_path()),
                "nested module in {package}"
            );
        }
    }
}

const TREE: &[&str] = &[
    "IPageLoaderEngine",
    "├─ IFrameAttachmentEngine",
    "│  └─ IFrameLoaderEngine",
    "│     └─ ILoaderEngine",
    "│        ├─ IDocumentLoaderEngine",
    "│        │  └─ IDocumentParserEngine",
    "│        │     ├─ IHTMLParserEngine",
    "│        │     └─ IXMLParserEngine",
    "│        └─ LoaderDocumentPipeline",
    "├─ IResourceFetchEngine",
    "├─ IDecodeEngine",
    "│  ├─ IBitmapDecodeEngine",
    "│  │  └─ ImageDecoder",
    "│  ├─ IDocumentImageEngine",
    "│  │  └─ DocumentImageDecoder",
    "│  └─ IWebFontEngine",
    "├─ URLLoader",
    "│  └─ file: URLLoader",
    "└─ XMLHttpRequestTransport",
    "WebSocketTransport",
    "IMarkupParserEngine",
    "├─ IHTMLFragmentParserEngine",
    "└─ IDOMParserEngine",
    "   ├─ IHTMLDocumentParserEngine",
    "   └─ IXMLParserEngine",
];

fn rows<'a>(readme: &'a str, heading: &str) -> impl Iterator<Item = &'a str> {
    readme
        .split_once(heading)
        .unwrap()
        .1
        .lines()
        .take_while(|line| !line.starts_with("## "))
        .filter(|line| line.starts_with("| `"))
}

fn module_file(module: &str) -> std::path::PathBuf {
    let (name, path) = module.split_once("::").unwrap_or((module, "lib"));
    // Only the selected embedding and platform services may live outside Loader.
    let dir = match name {
        "document_image" => "browser/document_image".into(),
        "image_resource" => "base/image_resource".into(),
        "script_runner" => "script/script_runner".into(),
        "web_font" => "text/web_font".into(),
        "web_font_base" => "text/web_font_base".into(),
        _ => {
            let (dir, _) = PACKAGES
                .iter()
                .find(|(_, package)| *package == name)
                .unwrap_or_else(|| panic!("unregistered Loader package {name}"));
            std::path::Path::new("loader").join(dir)
        }
    };
    root()
        .join("crates")
        .join(dir)
        .join("src")
        .join(path.replace("::", "/"))
        .with_extension("rs")
}

fn items(module: &str) -> Vec<Item> {
    let path = module_file(module);
    let source = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    syn::parse_file(&source).unwrap().items
}

fn is_loader_contract(name: &str) -> bool {
    matches!(
        name,
        "URLLoader"
            | "ImageDecoder"
            | "LoaderDocumentPipeline"
            | "WebSocketTransport"
            | "XMLHttpRequestTransport"
    ) || (name.starts_with('I') && name.ends_with("Engine"))
}

// The README supplies module paths. Check each against the actual declarations,
// including new engine traits which have not yet been added to the map.
#[test]
fn loader_assembly_matches_modules() {
    let dir = root().join("crates/loader");
    let readme = fs::read_to_string(dir.join("README.md")).unwrap();
    let tree: Vec<_> = rows(&readme, "## Assembly tree\n")
        .map(|row| row.split('`').nth(1).unwrap())
        .collect();
    assert_eq!(tree, TREE, "Loader constructor tree changed");

    // The dispatcher takes an implementation of the same URLLoader contract.
    // Check the file implementation and selection independently of Page's slot.
    check_binding("URLLoader", "file_url", "file_url::FileURLLoader::new");
    check_binding(
        "URLLoader",
        "transport::dispatcher",
        "transport::dispatcher::DefaultURLLoader::with_files",
    );

    let mut contracts = BTreeMap::new();
    for &(package, _) in PACKAGES {
        let mut files = Vec::new();
        all_rust_files(&dir.join(package).join("src"), &mut files);
        for file in files {
            let source = fs::read_to_string(&file).unwrap();
            if !source.contains("trait") {
                continue;
            }
            for item in syn::parse_file(&source).unwrap().items {
                let Item::Trait(t) = item else { continue };
                let name = t.ident.to_string();
                if matches!(t.vis, Visibility::Public(_)) && is_loader_contract(&name) {
                    assert!(
                        contracts.insert(name.clone(), file.clone()).is_none(),
                        "duplicate {name}"
                    );
                }
            }
        }
    }
    for (name, module) in [
        ("IWebFontEngine", "web_font_base"),
        ("DocumentImageDecoder", "image_resource"),
    ] {
        assert!(
            items(module)
                .iter()
                .any(|item| matches!(item, Item::Trait(t)
            if t.ident == name && matches!(t.vis, Visibility::Public(_)))),
            "{name} contract"
        );
        assert!(contracts.insert(name.into(), module_file(module)).is_none());
    }
    for name in tree
        .iter()
        .filter_map(|line| line.split_whitespace().last())
    {
        assert!(
            contracts.contains_key(name),
            "missing Loader contract {name}"
        );
    }
    for row in rows(&readme, "## Engine modules\n") {
        let fields: Vec<_> = row.split('`').skip(1).step_by(2).collect();
        let &[interface, contract, implementation, entry] = fields.as_slice() else {
            panic!("bad engine row {row}")
        };
        assert!(
            tree.iter()
                .any(|line| line.split_whitespace().last() == Some(interface)),
            "{interface} missing from tree"
        );
        assert_eq!(
            contracts.remove(interface),
            Some(module_file(contract)),
            "{interface} contract"
        );

        assert_ne!(
            contract.split("::").next(),
            implementation.split("::").next(),
            "{interface} needs a separate contract package"
        );
        check_binding(interface, implementation, entry);
    }
    assert!(
        contracts.is_empty(),
        "undocumented Loader engines {contracts:?}"
    );
}

// Parameters are checked in the order accepted by the parent.
fn check_binding(interface: &str, implementation: &str, entry: &str) {
    let (owner, args): (&str, &[&str]) = match interface {
        "XMLHttpRequestTransport" => (
            "HTTPXMLHttpRequestTransport",
            &["&HTTPTransportOptions", "Option<TransferObserver>"],
        ),
        "WebSocketTransport" => (
            "NativeWebSockets",
            &["Arc<dyn HTTPPoolProvider>", "Handle", "HandshakeOptions"],
        ),
        "IPageLoaderEngine" => (
            "BrowserLoader",
            &[
                "Box<dyn IFrameAttachmentEngine>",
                "Box<dyn IResourceFetchEngine>",
                "Box<dyn IDecodeEngine>",
                "Option<Rc<RefCell<dyn URLLoader>>>",
            ],
        ),
        "IFrameAttachmentEngine" => ("FrameAttachmentEngine", &["Rc<dyn IDocumentParserEngine>"]),
        "IFrameLoaderEngine" => (
            "FrameLoader",
            &[
                "Box<dyn ILoaderEngine>",
                "Rc<RefCell<DOM>>",
                "Rc<dyn LocalFrameClient>",
            ],
        ),
        "ILoaderEngine" => (
            "LoaderEngine",
            &["Box<dyn IDocumentLoaderEngine>", "Option<ScriptExecutor>"],
        ),
        "IDocumentLoaderEngine" => (
            "DocumentLoader",
            &[
                "Rc<dyn IResourceFetchEngine>",
                "Rc<dyn IDocumentParserEngine>",
            ],
        ),
        "IDocumentParserEngine" => (
            "DocumentParserEngine",
            &["Box<dyn IHTMLParserEngine>", "Box<dyn IXMLParserEngine>"],
        ),
        "IMarkupParserEngine" => (
            "MarkupParserEngine",
            &[
                "Box<dyn IHTMLFragmentParserEngine>",
                "Box<dyn IDOMParserEngine>",
            ],
        ),
        "IHTMLFragmentParserEngine" => ("HTMLFragmentParserEngine", &[]),
        "IDOMParserEngine" => (
            "DOMParserEngine",
            &[
                "Box<dyn IHTMLDocumentParserEngine>",
                "Option<Box<dyn IXMLParserEngine>>",
            ],
        ),
        "IHTMLDocumentParserEngine" => ("HTMLDocumentParserEngine", &[]),
        "IHTMLParserEngine" => ("HTMLParserEngine", &[]),
        "IXMLParserEngine" => ("XMLParserEngine", &[]),
        "IResourceFetchEngine" => (
            "ResourceFetcher",
            &[
                "Rc<RefCell<dyn URLLoader>>",
                "Rc<dyn IDecodeEngine>",
                "String",
            ],
        ),
        "URLLoader" if implementation == "file_url" => ("FileURLLoader", &["usize"]),
        "URLLoader" if entry.ends_with("::with_files") => (
            "DefaultURLLoader",
            &[
                "DefaultURLLoaderOptions",
                "Box<dyn URLLoader + Send + Sync>",
            ],
        ),
        "URLLoader" => ("DefaultURLLoader", &["DefaultURLLoaderOptions"]),
        "ImageDecoder" => ("SkiaImageDecoder", &[]),
        "IWebFontEngine" => ("WebFontEngine", &[]),
        "DocumentImageDecoder" => (
            "SVGImageDecoder",
            &[
                "&LayoutRegistry",
                "&layout::values::FrameEnvironment",
                "StaticDataFetcher",
                "Option<Arc<dyn image_decoders::ImageProvider>>",
            ],
        ),
        "LoaderDocumentPipeline" => ("DocumentPipeline", &[]),
        "IDecodeEngine" => ("DecodeEngine", &["impl Into<DecodeParts>"]),
        "IBitmapDecodeEngine" => ("BitmapDecodeEngine", &["Option<Rc<RefCell<dyn ImageDecoder>>>"]),
        "IDocumentImageEngine" => (
            "DocumentImageEngine",
            &["Option<Rc<RefCell<dyn DocumentImageDecoder>>>"],
        ),
        _ => panic!("register the constructor for {interface}"),
    };
    let ty: Type = syn::parse_str(owner).unwrap();
    let implemented = items(implementation).iter().any(|item| {
        let Item::Impl(i) = item else { return false };
        *i.self_ty == ty
            && i.trait_.as_ref().is_some_and(|(_, path, _)| {
                path.segments
                    .last()
                    .is_some_and(|seg| seg.ident == interface)
            })
    });
    assert!(
        implemented,
        "{implementation} must implement {interface} for {owner}"
    );

    // The parser host creates the private pipeline enum once per document.
    if interface == "LoaderDocumentPipeline" {
        assert_eq!(
            entry,
            format!("{implementation}::ParserServices::CreateDocumentPipeline")
        );
        let result: syn::ReturnType =
            syn::parse_str("-> io::Result<Box<dyn loader::LoaderDocumentPipeline>>").unwrap();
        let source = items(implementation);
        for service in ["ParserServices", "HTMLParserServices"] {
            let ty: Type = syn::parse_str(service).unwrap();
            assert!(source.iter().any(|item| matches!(item, Item::Impl(i)
                if *i.self_ty == ty && i.items.iter().any(|member| matches!(member,
                    ImplItem::Fn(f) if f.sig.ident == "CreateDocumentPipeline" && f.sig.output == result))
            )), "{service} must create the selected pipeline");
        }
        return;
    }
    let (module, method) = entry
        .rsplit_once(&format!("::{owner}"))
        .expect("constructor owner");
    let source = items(module);
    if matches!(
        interface,
        "IPageLoaderEngine" | "IFrameAttachmentEngine" | "IMarkupParserEngine" | "IDOMParserEngine"
    ) {
        assert_eq!(method, "::new");
        super::page::check_slots(&source, owner, args);
        return;
    }
    assert!(
        source.iter().any(|item| matches!(item, Item::Struct(s)
            if s.ident == owner && matches!(s.vis, Visibility::Public(_))
                && (!args.is_empty() || matches!(s.fields, syn::Fields::Unit)))),
        "{entry} structure"
    );
    if args.is_empty() {
        assert!(method.is_empty(), "{entry} must be a unit struct");
        return;
    }
    let method = method.strip_prefix("::").expect("constructor method");
    let params: Vec<Type> = args
        .iter()
        .map(|arg| syn::parse_str(arg).unwrap())
        .collect();
    assert!(
        source.iter().any(|item| {
            let Item::Impl(i) = item else { return false };
            i.trait_.is_none()
                && *i.self_ty == ty
                && i.items.iter().any(|member| {
                    let ImplItem::Fn(f) = member else {
                        return false;
                    };
                    matches!(f.vis, Visibility::Public(_))
                        && f.sig.ident == method
                        && f.sig.inputs.len() == params.len()
                        && f.sig.inputs.iter().zip(&params).all(
                            |(arg, param)| matches!(arg, FnArg::Typed(p) if p.ty.as_ref() == param),
                        )
                })
        }),
        "{entry} must take {args:?}"
    );
}
