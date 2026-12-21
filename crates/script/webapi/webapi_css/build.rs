// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/core/css at the pinned revision
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15; css_style_declaration.idl and
// font_face_set.idl are trimmed where marked "Rechrom") into
// $OUT_DIR/webidl.rs and the bootstrap installation of the bound
// interfaces into $OUT_DIR/webidl.js.
//
// `native` members are implemented by this area (`bindings::Dispatch` over
// a `CSSReceiver`); CSSStyleSheet.replace returns its value and the facade
// settles the promise with the realm runtime (ToResolvedPromise), `host`
// FontFaceSet.ready is the Document's ReadyProperty
// (`font_face_set::FontFaceSetDocument`), and `host` FontFaceSet.load,
// FontFace.load and FontFace.loaded are promises the area settles when the
// faces finish loading (`font_face`). Members in neither
// list are not exposed yet (StyleSheet href, media and disabled, whose
// CSSOM state is not projected).
use webidl_codegen::Binding;

fn main() {
    let bound = [
        // DocumentOrShadowRoot::styleSheets (style_sheet_list.cc).
        Binding {
            interface: "StyleSheetList",
            native: &["item", "length"],
            host: &[],
        },
        Binding {
            interface: "CSSStyleDeclaration",
            native: &[
                "cssText", "length", "item", "getPropertyValue", "getPropertyPriority",
                "setProperty", "removeProperty", "parentRule", "cssFloat",
            ],
            host: &[],
        },
        Binding {
            interface: "StyleSheet",
            native: &["type", "ownerNode", "parentStyleSheet", "title"],
            host: &[],
        },
        Binding {
            interface: "CSSStyleSheet",
            native: &[
                "constructor", "ownerRule", "cssRules", "insertRule", "deleteRule",
                "replace", "replaceSync", "rules", "addRule", "removeRule",
            ],
            host: &[],
        },
        Binding {
            interface: "CSSRuleList",
            native: &["item", "length"],
            host: &[],
        },
        Binding {
            interface: "CSSRule",
            native: &["type", "cssText", "parentRule", "parentStyleSheet"],
            host: &[],
        },
        // The CSSRule family over the sheet's StyleSheetContents rule
        // objects (core/css/css_*_rule.cc, `style_sheet::CSSRuleBinding`).
        // `style` is a host member: the facade creates the rule's
        // StyleRuleCSSStyleDeclaration with its named-property interceptor.
        Binding {
            interface: "CSSStyleRule",
            native: &["selectorText", "cssRules", "insertRule", "deleteRule"],
            host: &["style"],
        },
        Binding {
            interface: "CSSGroupingRule",
            native: &["cssRules", "insertRule", "deleteRule"],
            host: &[],
        },
        Binding {
            interface: "CSSConditionRule",
            native: &["conditionText"],
            host: &[],
        },
        Binding {
            interface: "CSSMediaRule",
            native: &["media"],
            host: &[],
        },
        Binding {
            interface: "CSSContainerRule",
            native: &["containerName", "containerQuery"],
            host: &[],
        },
        Binding {
            interface: "CSSImportRule",
            native: &["href", "media", "styleSheet", "layerName", "supportsText"],
            host: &[],
        },
        Binding {
            interface: "CSSFontFaceRule",
            native: &[],
            host: &["style"],
        },
        Binding {
            interface: "CSSKeyframesRule",
            native: &["name", "cssRules", "length", "appendRule", "deleteRule", "findRule"],
            host: &[],
        },
        Binding {
            interface: "CSSKeyframeRule",
            native: &["keyText"],
            host: &["style"],
        },
        Binding {
            interface: "CSSNamespaceRule",
            native: &["namespaceURI", "prefix"],
            host: &[],
        },
        Binding {
            interface: "CSSPageRule",
            native: &["selectorText"],
            host: &["style"],
        },
        Binding {
            interface: "CSSMarginRule",
            native: &["name"],
            host: &["style"],
        },
        Binding {
            interface: "CSSLayerBlockRule",
            native: &["name"],
            host: &[],
        },
        Binding {
            interface: "CSSLayerStatementRule",
            native: &["nameList"],
            host: &[],
        },
        Binding {
            interface: "CSSPropertyRule",
            native: &["name", "syntax", "inherits", "initialValue"],
            host: &[],
        },
        Binding {
            interface: "CSSScopeRule",
            native: &["start", "end"],
            host: &[],
        },
        Binding {
            interface: "CSSNestedDeclarations",
            native: &[],
            host: &["style"],
        },
        // MediaList of a CSSMediaRule / CSSImportRule (media_list.cc).
        Binding {
            interface: "MediaList",
            native: &["mediaText", "toString", "length", "item", "appendMedium", "deleteMedium"],
            host: &[],
        },
        // FontFaceSet's setlike members and check are native over the
        // Document's FontFaceSet (dom font_loading); load and ready settle
        // their promises later, so they are host members the facade
        // prepares with the realm runtime (`font_face_set`).
        Binding {
            interface: "FontFaceSet",
            native: &["status", "check", "iterable", "size", "has", "add", "delete", "clear"],
            host: &["ready", "load"],
        },
        // FontFace (font_face.cc): the constructor, the descriptor
        // attributes and status are native (`font_face`); load() and the
        // loaded promise are host members settled from the face's load.
        Binding {
            interface: "FontFace",
            native: &[
                "constructor", "family", "style", "weight", "stretch", "unicodeRange",
                "variant", "featureSettings", "variationSettings", "display",
                "ascentOverride", "descentOverride", "lineGapOverride", "sizeAdjust",
                "status",
            ],
            host: &["load", "loaded"],
        },
        // The CSS namespace (css.idl, `css_namespace`): its operations
        // cross as `__idlStatic` calls.
        Binding {
            interface: "CSS",
            native: &["supports", "escape"],
            host: &[],
        },
    ];
    // The CSSRule subclasses without members of their own (CSSSupportsRule,
    // CSSStartingStyleRule) and those whose rules Rechrom's parser does not
    // build yet (@counter-style, @font-palette-values, @position-try,
    // @view-transition: uninhabited StyleRule classes) or whose members are
    // not bound (CSSFontFeatureValuesRule's maps): interface objects only,
    // so `rule instanceof CSSSupportsRule`, feature detection and prototype
    // patching see Blink's interface objects, prototype chains, class
    // strings and illegal constructors.
    let interface_objects = [
        "CSSSupportsRule", "CSSStartingStyleRule", "CSSCounterStyleRule",
        "CSSFontFeatureValuesRule", "CSSFontPaletteValuesRule", "CSSPositionTryRule",
        "CSSViewTransitionRule",
    ];
    let mut bindings = bound.to_vec();
    bindings.extend(interface_objects.into_iter().map(|interface| Binding {
        interface,
        native: &[],
        host: &[],
    }));
    webidl_codegen::GenerateBindings(&bindings);
}
