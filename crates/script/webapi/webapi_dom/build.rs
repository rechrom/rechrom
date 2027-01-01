// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/core/dom, core/xml and core/editing at the
// pinned revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15; verbatim unless
// the file's header names its adaptation) into $OUT_DIR/webidl.rs and
// the bootstrap installation of the bound interfaces into
// $OUT_DIR/webidl.js.
//
// `native` members are implemented by this area (`<Name>Impl` in
// `bindings`); `host` members are installed by the generated bootstrap but
// still answered by the facade's dispatch (collections, selector queries,
// the Range wrapper). Native members that reach outside the area do so
// through `node_binding::NodeBindingHost` or a deferred `DOMOperation`.
// Members in neither list keep their hand-written bootstrap script or are not exposed yet.
use webidl_codegen::Binding;

fn main() {
    let mut bindings = vec![
        Binding {
            interface: "Node",
            native: &[
                "nodeType", "nodeName", "isConnected", "ownerDocument", "parentNode",
                "parentElement", "hasChildNodes", "firstChild", "lastChild", "previousSibling",
                "nextSibling", "getRootNode", "nodeValue", "textContent", "cloneNode",
                "isEqualNode", "isSameNode", "compareDocumentPosition", "contains",
                "insertBefore", "appendChild", "replaceChild", "removeChild", "normalize",
                // The cached ChildNodeList through `NodeBindingHost`.
                "childNodes",
                // Node::baseURI (node.cc): the Document's base URL.
                "baseURI",
            ],
            host: &[],
        },
        Binding {
            interface: "Element",
            native: &[
                "namespaceURI", "prefix", "localName", "tagName", "id", "className",
                "slot", "assignedSlot",
                "hasAttributes", "getAttributeNames", "getAttribute", "getAttributeNS",
                "setAttribute", "setAttributeNS", "removeAttribute", "removeAttributeNS",
                "toggleAttribute", "hasAttribute", "hasAttributeNS", "innerHTML", "outerHTML",
                "firstElementChild", "lastElementChild", "childElementCount", "remove",
                "previousElementSibling", "nextElementSibling", "prepend", "append",
                "replaceChildren", "before", "after", "replaceWith",
                // Element::insertAdjacentElement / insertAdjacentText /
                // insertAdjacentHTML (element.cc:9817-10090).
                "insertAdjacentElement", "insertAdjacentText", "insertAdjacentHTML",
                // Pointer capture: the request is run by the facade through
                // the Page's door (`doors::PointerCaptureOperation`).
                "setPointerCapture", "releasePointerCapture", "hasPointerCapture",
                // Selector queries and live element collections through
                // `NodeBindingHost` (the CSS area's SelectorQuery, the
                // facade's collection table).
                "querySelector", "querySelectorAll", "closest", "matches",
                "getElementsByTagName", "getElementsByTagNameNS", "getElementsByClassName",
                // Element::getAttributeNode / getAttributeNodeNS /
                // setAttributeNode / setAttributeNodeNS / removeAttributeNode
                // over the facade's Attr nodes (`named_node_map::AttrNodes`)
                // through `NodeBindingHost::AttrNode`.
                "getAttributeNode", "getAttributeNodeNS", "setAttributeNode",
                "setAttributeNodeNS", "removeAttributeNode",
                // The cached children HTMLCollection and the class
                // DOMTokenList through `NodeBindingHost`.
                "children", "classList",
                // Element::part (element.cc:12845-12853): the [SameObject]
                // DOMTokenList over `part`, through `NodeBindingHost`.
                "part",
                // getClientRects / getBoundingClientRect: a
                // `node_binding::NodeRequest` (the Page's geometry door).
                "getClientRects", "getBoundingClientRect",
                // aria_attributes.idl (AriaAttributes): the reflected ARIA
                // attributes (element.cc FastGetAttribute / setAttribute).
                "ariaAtomic", "ariaAutoComplete", "ariaBusy", "ariaBrailleLabel", "ariaBrailleRoleDescription",
                "ariaChecked", "ariaColCount", "ariaColIndex", "ariaColIndexText", "ariaColSpan",
                "ariaCurrent", "ariaDescription", "ariaDisabled", "ariaExpanded", "ariaHasPopup",
                "ariaHidden", "ariaInvalid", "ariaKeyShortcuts", "ariaLabel", "ariaLevel",
                "ariaLive", "ariaModal", "ariaMultiLine", "ariaMultiSelectable", "ariaOrientation",
                "ariaPlaceholder", "ariaPosInSet", "ariaPressed", "ariaReadOnly", "ariaRelevant",
                "ariaRequired", "ariaRoleDescription", "ariaRowCount", "ariaRowIndex", "ariaRowIndexText",
                "ariaRowSpan", "ariaSelected", "ariaSetSize", "ariaSort", "ariaValueMax",
                "ariaValueMin", "ariaValueNow", "ariaValueText",
                // aria_relationship_attributes.idl (AriaRelationshipAttributes):
                // element reflection (element.cc:1378-1772, GetElementAttribute /
                // GetElementArrayAttribute over the dom owner's explicitly set
                // attr-elements).
                "ariaActionsElements", "ariaActiveDescendantElement", "ariaControlsElements",
                "ariaDescribedByElements", "ariaDetailsElements", "ariaErrorMessageElements",
                "ariaFlowToElements", "ariaLabelledByElements",
            ],
            host: &[
                "scrollTop", "scrollLeft",
                "scrollWidth", "scrollHeight", "clientTop", "clientLeft", "clientWidth",
                "clientHeight",
                // Element.scroll / scrollTo / scrollBy (Promise<ScrollResult>):
                // the facade runs `geometry::ScrollElementBox` (or the
                // viewport's scroll for the scrolling element) with the
                // realm runtime's promise.
                "scroll", "scrollTo", "scrollBy",
                // Element.scrollIntoView (Promise<ScrollResult>) and
                // scrollIntoViewIfNeeded: the facade runs
                // `geometry_wrappers::PrepareScrollIntoView` over the
                // Page's scroll-into-view door (Layout's
                // ScrollRectToVisible).
                "scrollIntoView", "scrollIntoViewIfNeeded",
                // Element.checkVisibility (element.cc:13411-13498): the
                // facade updates style through the Page's style door,
                // then the DOM area reads the element's style chain.
                "checkVisibility",
                // element_fullscreen.idl (Promise<undefined>): the facade
                // runs the DOM owner's fullscreen stack and settles the
                // promise with the change event in a Window task.
                "requestFullscreen",
            ],
        },
        // `dom_token_list`: a wrapper of the Window's store over the
        // element's attribute.
        Binding {
            interface: "DOMTokenList",
            native: &[
                "length", "item", "contains", "add", "remove", "toggle", "replace", "supports",
                "value", "toString", "iterable",
            ],
            host: &[],
        },
        // core/geometry (`geometry`): wrappers of the Window's store.
        Binding {
            interface: "DOMRectReadOnly",
            native: &[
                "constructor", "fromRect", "x", "y", "width", "height", "top", "right",
                "bottom", "left", "toJSON",
            ],
            host: &[],
        },
        Binding {
            interface: "DOMRect",
            native: &["constructor", "fromRect", "x", "y", "width", "height"],
            host: &[],
        },
        Binding {
            interface: "DOMRectList",
            native: &["length", "item"],
            host: &[],
        },
        Binding {
            interface: "CharacterData",
            native: &[
                "data", "length", "substringData", "appendData", "insertData", "deleteData",
                "replaceData", "remove", "previousElementSibling", "nextElementSibling",
                "before", "after", "replaceWith",
            ],
            host: &[],
        },
        Binding {
            interface: "Text",
            // splitText: a `kSplitText` DOM mutation (text.cc:118-163).
            native: &["constructor", "wholeText", "splitText", "assignedSlot"],
            host: &[],
        },
        Binding {
            interface: "CDATASection",
            native: &[],
            host: &[],
        },
        Binding {
            interface: "Comment",
            native: &["constructor"],
            host: &[],
        },
        Binding {
            interface: "ProcessingInstruction",
            native: &["target", "sheet"],
            host: &[],
        },
        // document_type.idl: the doctype node's name and identifiers
        // (DocumentType::name / publicId / systemId) and ChildNode.
        Binding {
            interface: "DocumentType",
            native: &["name", "publicId", "systemId", "remove", "before", "after", "replaceWith"],
            host: &[],
        },
        Binding {
            interface: "DocumentFragment",
            native: &[
                "constructor", "getElementById", "firstElementChild", "lastElementChild",
                "childElementCount", "prepend", "append", "replaceChildren", "querySelector",
                "querySelectorAll", "children",
            ],
            host: &[],
        },
        Binding {
            interface: "Document",
            native: &[
                "hidden", "visibilityState", "webkitHidden", "webkitVisibilityState",
                "readyState", "defaultView", "documentElement", "doctype", "scrollingElement", "head",
                "body", "createElement", "createElementNS", "createDocumentFragment",
                "createTextNode", "createComment", "importNode", "adoptNode", "getElementById",
                "firstElementChild", "lastElementChild", "childElementCount", "prepend",
                "append", "replaceChildren",
                // Document::createAttribute / createAttributeNS
                // (document.cc:7844-7879): a new Attr in the Window's Attr
                // nodes through `NodeBindingHost::AttrNode`.
                "createAttribute", "createAttributeNS",
                // The FocusController state, selector queries and live
                // element collections through `NodeBindingHost`.
                "hasFocus", "querySelector", "querySelectorAll", "getElementsByTagName",
                "getElementsByTagNameNS", "getElementsByClassName", "getElementsByName",
                // The cached live collections, the focused element, the
                // executing script, the DOMImplementation and the
                // DOMSelection through `NodeBindingHost`; createRange,
                // the traversals and write / writeln / open / close as a
                // `node_binding::NodeRequest` the facade runs with the
                // document borrow released (open(url, name, features) is
                // LocalDOMWindow::open, answered natively).
                "children", "images", "embeds", "plugins", "links", "forms", "scripts",
                "anchors", "all", "activeElement", "currentScript", "implementation", "getSelection",
                "createRange", "createTreeWalker", "createNodeIterator", "write", "writeln",
                "createEvent", "open", "close",
                // DocumentFullscreen's attributes over the Document's
                // fullscreen element stack (document_fullscreen.idl,
                // DocumentOrShadowRoot.fullscreenElement).
                "fullscreenElement", "fullscreenEnabled", "fullscreen",
                // Document::title / setTitle over the Document's title
                // element; the setter runs as a `node_binding::NodeRequest`
                // because it may create and insert that element first.
                "title",
                // Document::referrer: the DocumentLoader's referrer.
                "referrer",
                // Document::contentType (document.cc:2048-2060).
                "contentType",
                "characterSet",
                "charset",
                "inputEncoding",
            ],
            host: &[
                // document.idl:37-38,94-97. The current Window supplies
                // their state. [LegacyUnforgeable] puts location on each
                // Document instance, [PutForwards=href] uses Location.href.
                "URL", "documentURI", "location", "domain", "cookie",
                "queryCommandEnabled",
                "queryCommandIndeterm", "queryCommandState", "queryCommandSupported",
                "queryCommandValue",
                // document_fullscreen.idl (Promise<undefined>; see
                // Element.requestFullscreen).
                "exitFullscreen",
                // Document::execCommand: the Page's editor command door
                // after the value's Trusted Types check.
                "execCommand",
            ],
        },
        // NodeList and HTMLCollection (node_list.idl, html_collection.idl):
        // native over the members of the facade's live collection table
        // (length and the indexed and named getters); NodeList's value
        // iterator and HTMLCollection's @@iterator are %Array.prototype%'s.
        Binding {
            interface: "NodeList",
            // `collection_binding` over the members the facade's live
            // collection table computes; the indexed property
            // interceptor calls the `getter` operation (item).
            native: &["item", "length"],
            host: &["iterable"],
        },
        Binding {
            interface: "HTMLCollection",
            native: &["length", "item", "namedItem"],
            host: &[],
        },
        Binding {
            // The legacy caller and named getter share the live collection
            // table (html_all_collection.cc:44-79).
            interface: "HTMLAllCollection",
            native: &[],
            host: &["length", "item", "namedItem"],
        },
        Binding {
            interface: "MathMLElement",
            native: &[],
            host: &["focus", "blur", "style", "dataset"],
        },
        // dom_string_map.idl: the interface object and prototype of the
        // datasets; their named properties are the facade's interceptor
        // callbacks over `dataset` (DatasetDOMStringMap).
        Binding {
            interface: "DOMStringMap",
            native: &[],
            host: &[],
        },
        Binding {
            interface: "AbstractRange",
            native: &["startOffset", "endOffset", "collapsed"],
            host: &[],
        },
        Binding {
            interface: "NodeRange",
            native: &["startContainer", "endContainer"],
            host: &[],
        },
        Binding {
            interface: "Range",
            native: &[
                "commonAncestorContainer", "setStart", "setEnd", "setStartBefore",
                "setStartAfter", "setEndBefore", "setEndAfter", "collapse", "selectNode",
                "selectNodeContents", "compareBoundaryPoints", "deleteContents",
                "extractContents", "cloneContents", "insertNode", "detach", "isPointInRange", "comparePoint",
                "intersectsNode", "toString",
            ],
            // getClientRects / getBoundingClientRect: the facade runs the
            // GetBorderAndTextQuads walk (`range::BorderAndTextQuadSources`)
            // over the Page's range geometry door (`doors::ReadRangeGeometry`).
            host: &["constructor", "cloneRange", "getClientRects", "getBoundingClientRect"],
        },
    ];
    // Wave B2: traversal, mutation observers, DOM parsing, Selection,
    // StaticRange and ShadowRoot.
    {
        for binding in &mut bindings {
            match binding.interface {
                // element.idl attachShadow / shadowRoot (OpenShadowRoot).
                "Element" => binding.native = Extend(binding.native, &["attachShadow", "shadowRoot"]),
                _ => {}
            }
        }
        bindings.extend([
            Binding {
                interface: "TreeWalker",
                native: &[
                    "root", "whatToShow", "filter", "currentNode", "parentNode", "firstChild",
                    "lastChild", "previousSibling", "nextSibling", "previousNode", "nextNode",
                ],
                host: &[],
            },
            Binding {
                interface: "NodeIterator",
                native: &[
                    "root", "referenceNode", "pointerBeforeReferenceNode", "whatToShow",
                    "filter", "nextNode", "previousNode", "detach",
                ],
                host: &[],
            },
            Binding {
                interface: "MutationObserver",
                native: &["constructor", "observe", "disconnect", "takeRecords"],
                host: &[],
            },
            Binding {
                interface: "MutationRecord",
                native: &[
                    "type", "target", "addedNodes", "removedNodes", "previousSibling",
                    "nextSibling", "attributeName", "attributeNamespace", "oldValue",
                ],
                host: &[],
            },
            Binding {
                interface: "XMLSerializer",
                native: &["constructor", "serializeToString"],
                host: &[],
            },
            // DOMParser::parseFromString records the new Document's
            // `kParseFromString` mutation, which the Page applies with its
            // HTML / XML parser service (dom_parser.cc:34-61).
            Binding {
                interface: "DOMParser",
                native: &["constructor", "parseFromString"],
                host: &[],
            },
            Binding {
                interface: "DOMImplementation",
                native: &["createDocumentType", "createDocument", "createHTMLDocument", "hasFeature"],
                host: &[],
            },
            // getComposedRanges (GetComposedRangesOptions is not in idl/)
            // and modify (FrameSelection::Modify) stay unbound.
            Binding {
                interface: "Selection",
                native: &[
                    "anchorNode", "anchorOffset", "focusNode", "focusOffset", "isCollapsed",
                    "rangeCount", "type", "getRangeAt", "addRange", "removeRange",
                    "removeAllRanges", "empty", "collapse", "setPosition", "collapseToStart",
                    "collapseToEnd", "extend", "setBaseAndExtent", "selectAllChildren",
                    "deleteFromDocument", "containsNode", "toString", "direction", "baseNode",
                    "baseOffset", "extentNode", "extentOffset",
                ],
                host: &[],
            },
            Binding {
                interface: "StaticRange",
                native: &["constructor"],
                host: &[],
            },
            // caret_position.idl (`caret_position`): offsetNode / offset
            // read the position's node through EnclosingTextControl;
            // getClientRect runs the Page's range geometry door.
            Binding {
                interface: "CaretPosition",
                native: &["offsetNode", "offset"],
                host: &["getClientRect"],
            },
            // getHTML, setHTMLUnsafe and the streaming / positional HTML
            // setters stay unbound.
            Binding {
                interface: "ShadowRoot",
                native: &[
                    "mode", "host", "innerHTML", "delegatesFocus", "slotAssignment",
                    "serializable", "clonable", "referenceTarget", "activeElement",
                ],
                host: &[],
            },
            // Wave B2 group 6 (`observers`, core/intersection_observer and
            // core/resize_observer over the native value roots): wrappers
            // of the Window's store, the rect attributes DOMRectReadOnly
            // wrappers of `geometry`.
            Binding {
                interface: "IntersectionObserver",
                native: &[
                    "constructor", "root", "rootMargin", "scrollMargin", "thresholds", "delay",
                    "trackVisibility", "observe", "unobserve", "disconnect", "takeRecords",
                ],
                host: &[],
            },
            Binding {
                interface: "IntersectionObserverEntry",
                native: &[
                    "time", "rootBounds", "boundingClientRect", "intersectionRect",
                    "isIntersecting", "isVisible", "intersectionRatio", "target",
                ],
                host: &[],
            },
            Binding {
                interface: "ResizeObserver",
                native: &["constructor", "observe", "unobserve", "disconnect"],
                host: &[],
            },
            Binding {
                interface: "ResizeObserverEntry",
                native: &[
                    "target", "contentRect", "contentBoxSize", "borderBoxSize",
                    "devicePixelContentBoxSize",
                ],
                host: &[],
            },
            Binding {
                interface: "ResizeObserverSize",
                native: &["inlineSize", "blockSize"],
                host: &[],
            },
            // Wave B2 group 4 (`dom_exception`): the realm's DOMException
            // over the facade's native DOMException record.
            Binding {
                interface: "DOMException",
                native: &["constructor", "code", "name", "message"],
                host: &[],
            },
        ]);
    }
    // Group 9: Element.attributes (NamedNodeMap / Attr, `named_node_map`),
    // Range.createContextualFragment (the facade records the DOM area's
    // fragment-parsing mutations) and
    // DocumentOrShadowRoot.styleSheets / adoptedStyleSheets (the CSS area's
    // objects, host members the facade answers).
    {
        for binding in &mut bindings {
            match binding.interface {
                "Element" => binding.host = Extend(binding.host, &["attributes"]),
                // DocumentOrShadowRoot.elementFromPoint / elementsFromPoint
                // (TreeScope::ElementFromPoint / ElementsFromPoint): the
                // Page's hit-test door, retargeted by the DOM area.
                "Document" => {
                    binding.host = Extend(
                        binding.host,
                        &[
                            "styleSheets", "adoptedStyleSheets", "elementFromPoint",
                            "elementsFromPoint",
                            // Document::caretRangeFromPoint: the Page's
                            // hit-test position, a new Range of the DOM area.
                            "caretRangeFromPoint",
                            // Document::caretPositionFromPoint: the same
                            // hit-test position, a new CaretPosition.
                            "caretPositionFromPoint",
                        ],
                    )
                }
                "ShadowRoot" => {
                    binding.host = Extend(
                        binding.host,
                        &["styleSheets", "adoptedStyleSheets", "elementFromPoint", "elementsFromPoint"],
                    )
                }
                "Range" => binding.host = Extend(binding.host, &["createContextualFragment"]),
                _ => {}
            }
        }
        bindings.extend([
            Binding {
                interface: "NamedNodeMap",
                native: &[
                    "length", "item", "getNamedItem", "getNamedItemNS", "setNamedItem",
                    "setNamedItemNS", "removeNamedItem", "removeNamedItemNS",
                ],
                host: &[],
            },
            Binding {
                interface: "Attr",
                native: &[
                    "namespaceURI", "prefix", "localName", "name", "value", "ownerElement",
                    "specified",
                ],
                host: &[],
            },
        ]);
    }
    let mut svg = vec![
        Binding {
            interface: "SVGElement",
            native: &["className"],
            host: &["focus", "blur", "style", "dataset"],
        },
        // getTotalLength / getPointAtLength: Path::length and
        // Path::PointAtLength through `NodeBindingHost` (the facade's port
        // over the paint_skia value root, which an area may not name).
        Binding {
            interface: "SVGGeometryElement",
            native: &["getTotalLength", "getPointAtLength"],
            host: &[],
        },
    ];
    // core/svg (`svg_element`, `svg_types`): every SVG element interface
    // SVGElementFactory creates (svg_tag_names.json5) with its abstract
    // bases, so each SVG element's wrapper takes its own prototype chain;
    // the animated properties already backed by the element's attributes
    // (SVGURIReference.href, SVGAElement.target, SVGFitToViewBox.viewBox,
    // the geometry SVGAnimatedLengths) and the SVG basic types they return
    // (wrappers of the Window's store).
    {
        const SVG_ELEMENT_MEMBERS: &[(&str, &[&str])] = &[
            ("SVGAElement", &["target", "href"]),
            (
                "SVGSVGElement",
                &["x", "y", "width", "height", "viewBox", "createSVGPoint", "createSVGRect"],
            ),
            ("SVGRectElement", &["x", "y", "width", "height", "rx", "ry"]),
            ("SVGCircleElement", &["cx", "cy", "r"]),
            ("SVGEllipseElement", &["cx", "cy", "rx", "ry"]),
            ("SVGLineElement", &["x1", "y1", "x2", "y2"]),
            ("SVGImageElement", &["x", "y", "width", "height", "href"]),
            ("SVGUseElement", &["x", "y", "width", "height", "href"]),
            ("SVGForeignObjectElement", &["x", "y", "width", "height"]),
            ("SVGGradientElement", &["href"]),
            ("SVGPatternElement", &["href", "viewBox"]),
            ("SVGFilterElement", &["href"]),
            ("SVGFEImageElement", &["href"]),
            ("SVGTextPathElement", &["href"]),
            ("SVGMPathElement", &["href"]),
            ("SVGScriptElement", &["href"]),
            ("SVGSymbolElement", &["viewBox"]),
            ("SVGMarkerElement", &["viewBox"]),
            ("SVGViewElement", &["viewBox"]),
            ("SVGGraphicsElement", &[]),
            ("SVGAnimationElement", &[]),
            ("SVGComponentTransferFunctionElement", &[]),
            ("SVGTextContentElement", &[]),
            ("SVGTextPositioningElement", &[]),
            ("SVGAnimateElement", &[]),
            ("SVGAnimateMotionElement", &[]),
            ("SVGAnimateTransformElement", &[]),
            ("SVGSetElement", &[]),
            ("SVGClipPathElement", &[]),
            ("SVGDefsElement", &[]),
            ("SVGDescElement", &[]),
            ("SVGFEBlendElement", &[]),
            ("SVGFEColorMatrixElement", &[]),
            ("SVGFEComponentTransferElement", &[]),
            ("SVGFECompositeElement", &[]),
            ("SVGFEConvolveMatrixElement", &[]),
            ("SVGFEDiffuseLightingElement", &[]),
            ("SVGFEDisplacementMapElement", &[]),
            ("SVGFEDistantLightElement", &[]),
            ("SVGFEDropShadowElement", &[]),
            ("SVGFEFloodElement", &[]),
            ("SVGFEFuncAElement", &[]),
            ("SVGFEFuncBElement", &[]),
            ("SVGFEFuncGElement", &[]),
            ("SVGFEFuncRElement", &[]),
            ("SVGFEGaussianBlurElement", &[]),
            ("SVGFEMergeElement", &[]),
            ("SVGFEMergeNodeElement", &[]),
            ("SVGFEMorphologyElement", &[]),
            ("SVGFEOffsetElement", &[]),
            ("SVGFEPointLightElement", &[]),
            ("SVGFESpecularLightingElement", &[]),
            ("SVGFESpotLightElement", &[]),
            ("SVGFETileElement", &[]),
            ("SVGFETurbulenceElement", &[]),
            ("SVGGElement", &[]),
            ("SVGLinearGradientElement", &[]),
            ("SVGMaskElement", &[]),
            ("SVGMetadataElement", &[]),
            ("SVGPathElement", &[]),
            ("SVGPolygonElement", &[]),
            ("SVGPolylineElement", &[]),
            ("SVGRadialGradientElement", &[]),
            ("SVGStopElement", &[]),
            ("SVGStyleElement", &[]),
            ("SVGSwitchElement", &[]),
            ("SVGTextElement", &[]),
            ("SVGTitleElement", &[]),
            ("SVGTSpanElement", &[]),
            // svg_unit_types.idl: its constants only.
            ("SVGUnitTypes", &[]),
            // The SVG basic types (`svg_types`).
            ("SVGAnimatedString", &["baseVal", "animVal"]),
            ("SVGAnimatedLength", &["baseVal", "animVal"]),
            ("SVGAnimatedRect", &["baseVal", "animVal"]),
            (
                "SVGLength",
                &[
                    "unitType", "value", "valueInSpecifiedUnits", "valueAsString",
                    "newValueSpecifiedUnits", "convertToSpecifiedUnits",
                ],
            ),
            ("SVGRect", &["x", "y", "width", "height"]),
            ("SVGPoint", &["x", "y"]),
            // The other SVG DOM basic types (core/svg): interface objects and
            // constants only, no element member returns them yet.
            ("SVGAngle", &[]),
            ("SVGAnimatedAngle", &[]),
            ("SVGAnimatedBoolean", &[]),
            ("SVGAnimatedEnumeration", &[]),
            ("SVGAnimatedInteger", &[]),
            ("SVGAnimatedLengthList", &[]),
            ("SVGAnimatedNumber", &[]),
            ("SVGAnimatedNumberList", &[]),
            ("SVGAnimatedPreserveAspectRatio", &[]),
            ("SVGAnimatedTransformList", &[]),
            ("SVGLengthList", &[]),
            ("SVGMatrix", &[]),
            ("SVGNumber", &[]),
            ("SVGNumberList", &[]),
            ("SVGPointList", &[]),
            ("SVGPreserveAspectRatio", &[]),
            ("SVGStringList", &[]),
            ("SVGTransform", &[]),
            ("SVGTransformList", &[]),
        ];
        svg.extend(SVG_ELEMENT_MEMBERS.iter().map(|&(interface, native)| Binding {
            interface,
            native,
            host: &[],
        }));
    }
    // core/html/html_document.idl and core/dom/xml_document.idl: the wrapper
    // interfaces of an HTML and an XML / SVG Document (`bindings::
    // WrapperInterfaceName`); every member is Document's.
    bindings.extend(["HTMLDocument", "XMLDocument"].map(|interface| Binding {
        interface,
        native: &[],
        host: &[],
    }));
    let geometry = &[
        // core/geometry DOMMatrixReadOnly / DOMMatrix and DOMPointReadOnly /
        // DOMPoint (`dom_matrix`, `dom_point`): wrappers of the Window's
        // store over a gfx::Transform and its is2D flag.
        Binding {
            interface: "DOMMatrixReadOnly",
            native: &[
                "constructor", "fromMatrix", "fromFloat32Array", "fromFloat64Array", "a", "b",
                "c", "d", "e", "f", "m11", "m12", "m13", "m14", "m21", "m22", "m23", "m24",
                "m31", "m32", "m33", "m34", "m41", "m42", "m43", "m44", "is2D", "isIdentity",
                "translate", "scale", "scaleNonUniform", "scale3d", "rotate",
                "rotateFromVector", "rotateAxisAngle", "skewX", "skewY", "multiply", "flipX",
                "flipY", "inverse", "transformPoint", "toFloat32Array", "toFloat64Array",
                "toString", "toJSON",
            ],
            host: &[],
        },
        Binding {
            interface: "DOMMatrix",
            native: &[
                "constructor", "fromMatrix", "fromFloat32Array", "fromFloat64Array", "a", "b",
                "c", "d", "e", "f", "m11", "m12", "m13", "m14", "m21", "m22", "m23", "m24",
                "m31", "m32", "m33", "m34", "m41", "m42", "m43", "m44", "multiplySelf",
                "preMultiplySelf", "translateSelf", "scaleSelf", "scale3dSelf", "rotateSelf",
                "rotateFromVectorSelf", "rotateAxisAngleSelf", "skewXSelf", "skewYSelf",
                "invertSelf", "setMatrixValue",
            ],
            host: &[],
        },
        Binding {
            interface: "DOMPointReadOnly",
            native: &["constructor", "fromPoint", "x", "y", "z", "w", "matrixTransform", "toJSON"],
            host: &[],
        },
        Binding {
            interface: "DOMPoint",
            native: &["constructor", "fromPoint", "x", "y", "z", "w"],
            host: &[],
        },
        // dom_quad.idl (`dom_quad`): a geometry wrapper of the Window's
        // store over four DOMPoints (fromQuad is commented out).
        Binding {
            interface: "DOMQuad",
            native: &["constructor", "fromRect", "p1", "p2", "p3", "p4", "getBounds", "toJSON"],
            host: &[],
        },
    ];
    // DocumentXPathEvaluator forwards these members to XPathEvaluator.
    let xpath = &[
        Binding {
            interface: "XPathEvaluator",
            native: &["constructor", "createExpression", "createNSResolver", "evaluate"],
            host: &[],
        },
        Binding {
            interface: "XPathExpression",
            native: &["evaluate"],
            host: &[],
        },
        Binding {
            interface: "XPathResult",
            native: &[
                "resultType", "numberValue", "stringValue", "booleanValue", "singleNodeValue",
                "invalidIteratorState", "snapshotLength", "iterateNext", "snapshotItem",
            ],
            host: &[],
        },
    ];
    let document_xpath = &[Binding {
        interface: "Document",
        native: &[],
        host: &["createExpression", "createNSResolver", "evaluate"],
    }];
    // animatable.idl and document_animation.idl extend core prototypes.
    let animations = &[
        Binding { interface: "Element", native: &[], host: &["animate", "getAnimations"] },
        Binding { interface: "Document", native: &[], host: &["timeline", "getAnimations"] },
    ];
    webidl_codegen::GenerateBindingsWithPartials(
        &bindings,
        &[("SVG", &svg), ("DOM_GEOMETRY", geometry), ("XPATH", xpath)],
        &[("XPATH_DOCUMENT", document_xpath), ("WEB_ANIMATIONS", animations)],
    );
}

/// `list` followed by `extra`, for a build-script-lifetime binding list.
#[allow(non_snake_case)]
fn Extend(list: &'static [&'static str], extra: &[&'static str]) -> &'static [&'static str] {
    Box::leak([list, extra].concat().into_boxed_slice())
}
