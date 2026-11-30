// Generate the WebIDL bindings of idl/*.idl (copied verbatim from Chromium
// third_party/blink/renderer/core/dom at the pinned revision
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) into $OUT_DIR/webidl.rs and
// the bootstrap installation of the bound interfaces into
// $OUT_DIR/webidl.js.
//
// `native` members are implemented by this area (`<Name>Impl` in
// `bindings`); `host` members are installed by the generated bootstrap but
// still answered by the facade's dispatch (collections, selector queries,
// pointer capture, focus, the Range wrapper). Members in neither list keep
// their hand-written bootstrap script or are not exposed yet.
use webidl_codegen::Binding;

const PARENT_NODE_HOST: &[&str] = &["children", "querySelector", "querySelectorAll"];

fn main() {
    webidl_codegen::GenerateBindings(&[
        Binding {
            interface: "Node",
            native: &[
                "nodeType", "nodeName", "isConnected", "ownerDocument", "parentNode",
                "parentElement", "hasChildNodes", "firstChild", "lastChild", "previousSibling",
                "nextSibling", "getRootNode", "nodeValue", "textContent", "cloneNode",
                "isEqualNode", "isSameNode", "compareDocumentPosition", "contains",
                "insertBefore", "appendChild", "replaceChild", "removeChild", "normalize",
            ],
            host: &["childNodes"],
        },
        Binding {
            interface: "Element",
            native: &[
                "namespaceURI", "prefix", "localName", "tagName", "id", "className",
                "hasAttributes", "getAttributeNames", "getAttribute", "getAttributeNS",
                "setAttribute", "setAttributeNS", "removeAttribute", "removeAttributeNS",
                "toggleAttribute", "hasAttribute", "hasAttributeNS", "innerHTML", "outerHTML",
                "firstElementChild", "lastElementChild", "childElementCount", "remove",
                "previousElementSibling", "nextElementSibling", "prepend", "append",
                "replaceChildren", "before", "after", "replaceWith",
            ],
            host: &[
                "children", "querySelector", "querySelectorAll", "closest", "matches",
                "getElementsByTagName", "getElementsByClassName", "setPointerCapture",
                "releasePointerCapture", "hasPointerCapture", "scrollTop", "scrollLeft",
                "scrollWidth", "scrollHeight", "clientTop", "clientLeft", "clientWidth",
                "clientHeight",
            ],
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
            native: &["constructor", "wholeText"],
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
            native: &["target"],
            host: &[],
        },
        Binding {
            interface: "DocumentFragment",
            native: &[
                "constructor", "getElementById", "firstElementChild", "lastElementChild",
                "childElementCount", "prepend", "append", "replaceChildren",
            ],
            host: PARENT_NODE_HOST,
        },
        Binding {
            interface: "Document",
            native: &[
                "readyState", "defaultView", "documentElement", "scrollingElement", "head",
                "body", "createElement", "createElementNS", "createDocumentFragment",
                "createTextNode", "createComment", "importNode", "getElementById",
                "firstElementChild", "lastElementChild", "childElementCount", "prepend",
                "append", "replaceChildren",
            ],
            host: &[
                "children", "querySelector", "querySelectorAll", "getElementsByTagName",
                "getElementsByClassName", "hasFocus", "currentScript", "createRange",
                "images", "embeds", "plugins", "links", "forms", "scripts", "anchors",
                "getElementsByName", "write", "writeln", "queryCommandEnabled",
                "queryCommandIndeterm", "queryCommandState", "queryCommandSupported",
                "queryCommandValue",
            ],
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
                "cloneContents", "insertNode", "detach", "isPointInRange", "comparePoint",
                "intersectsNode", "toString",
            ],
            host: &["constructor", "cloneRange"],
        },
        // Wave B2, prepared (`observers`, core/intersection_observer and
        // core/resize_observer over the native value roots).
        // window_webidl.js still replaces the IntersectionObserver(Entry)
        // and ResizeObserver(Entry) classes; ResizeObserverSize becomes a
        // new global. DOMRectReadOnly is a bootstrap script class, so the
        // rect attributes are host members. dom_exception.idl is
        // deliberately not bound (see its header).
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
            native: &["time", "isIntersecting", "isVisible", "intersectionRatio", "target"],
            host: &["rootBounds", "boundingClientRect", "intersectionRect"],
        },
        Binding {
            interface: "ResizeObserver",
            native: &["constructor", "observe", "unobserve", "disconnect"],
            host: &[],
        },
        Binding {
            interface: "ResizeObserverEntry",
            native: &["target", "contentBoxSize", "borderBoxSize", "devicePixelContentBoxSize"],
            host: &["contentRect"],
        },
        Binding {
            interface: "ResizeObserverSize",
            native: &["inlineSize", "blockSize"],
            host: &[],
        },
    ]);
}
