#![allow(non_snake_case)]

//! Resource discovery for DOM nodes which become connected after parsing.
//!
//! DocumentEngine identifies the affected subtree. This service owns the
//! traversal and HTML resource semantics, while Page only routes its effects
//! into the document/rendering lifecycle.

use crate::DocumentResourceFetcher;
use dom::{persistent_document::DOMNodeType, Document, DOM};
use std::{cell::RefCell, io, rc::Rc};

pub type ConnectedScriptPreparer = dyn Fn(&Document, usize) -> io::Result<()>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConnectedResourceEffects {
    pub connected: bool,
    pub style_sheet_changed: bool,
}

pub struct ConnectedResourceDiscovery {
    document: Rc<RefCell<DOM>>,
    resources: RefCell<Option<Rc<DocumentResourceFetcher>>>,
    prepare_script: RefCell<Option<Rc<ConnectedScriptPreparer>>>,
}

impl ConnectedResourceDiscovery {
    pub fn new(document: Rc<RefCell<DOM>>) -> Self {
        Self {
            document,
            resources: RefCell::new(None),
            prepare_script: RefCell::new(None),
        }
    }

    pub fn SetResources(&self, resources: Rc<DocumentResourceFetcher>) {
        *self.resources.borrow_mut() = Some(resources);
    }

    pub fn SetScriptPreparer(&self, prepare: Option<Rc<ConnectedScriptPreparer>>) {
        *self.prepare_script.borrow_mut() = prepare;
    }

    pub fn ProcessRenderBlockingMutations(&self) {
        if let Some(resources) = self.resources.borrow().as_ref() {
            let owner = self.document.borrow();
            resources.ProcessRenderBlockingDocumentMutations(owner.GetDocument());
        }
    }
    pub fn PrepareNode(
        &self,
        node: usize,
        scripts: bool,
        image_request: bool,
    ) -> io::Result<ConnectedResourceEffects> {
        self.ProcessRenderBlockingMutations();
        let link = {
            let owner = self.document.borrow();
            let tree = owner.GetDocument();
            // HTMLStyleElement::InsertedInto (html_style_element.cc:71-81)
            // tests isConnected, including the ShadowRoot -> host edge.
            if !tree.IsConnectedToDocument(node) {
                return Ok(ConnectedResourceEffects::default());
            }
            let element = tree.Node(node);
            element.IsHTMLElement("link").then(|| element.Id())
        };

        let resources = self.resources.borrow().clone();
        let mut style_sheet_changed = false;
        if let Some(resources) = &resources {
            // HTMLLinkElement::InsertedInto -> LinkStyle::Process
            // (link_style.cc:327-357). Start the request at connection, even
            // if script forces a style flush before the next rendering tick.
            if let Some(id) = link {
                resources.QueueStyleSheetForNode(id)?;
            }
            // HTMLImageElement::ParseAttribute / SelectSourceURL
            // (html_image_element.cc:339-342,1076-1081). Fragment parsing
            // supplies initial attributes together at subtree connection.
            // Even a cache hit must attach the content to this element's
            // loader (image_loader.cc:662-669). The loader owns the event.
            if image_request && self.document.borrow().GetDocument().Node(node).IsHTMLElement("img") {
                resources.UpdateResponsiveImageSelection(node);
                resources.UpdateHTMLImageLoader(
                    node,
                    dom::persistent_document::ImageLoaderUpdate::Normal,
                    false,
                )?;
            }

            let style = {
                let owner = self.document.borrow();
                let tree = owner.GetDocument();
                let style = if tree.Node(node).IsStyleElement() {
                    Some(node)
                } else {
                    tree.Node(node)
                        .Parent()
                        .filter(|&parent| tree.Node(parent).IsStyleElement())
                };
                style
                    .filter(|&index| tree.Query().NeedsStyleSheetParsing(tree.Node(index).Id()))
                    .map(|index| {
                        fn AppendText(document: &Document, index: usize, result: &mut String) {
                            if document.Node(index).Type() == DOMNodeType::kText {
                                result.push_str(document.Node(index).Data());
                            }
                            for &child in document.Node(index).Children() {
                                AppendText(document, child, result);
                            }
                        }
                        let mut css = String::new();
                        AppendText(tree, index, &mut css);
                        (tree.Node(index).Id(), css)
                    })
            };
            if let Some((owner_node_id, css)) = style {
                let base = resources.BaseURL();
                let mut sheet = resources.ParseStyleSheet(&css, &base);
                sheet.owner_node_id = owner_node_id;
                style_sheet_changed = resources.AddParsedStyleSheetWithImports(sheet, &base)?;
            }
        }

        if scripts {
            let prepare = self.prepare_script.borrow().clone();
            if let Some(prepare) = prepare {
                let owner = self.document.borrow();
                let tree = owner.GetDocument();
                if tree.Node(node).IsHTMLElement("script") {
                    prepare(tree, node)?;
                }
            }
        }
        Ok(ConnectedResourceEffects {
            connected: true,
            style_sheet_changed,
        })
    }

    pub fn PrepareSubtree(
        &self,
        node: usize,
        scripts: bool,
    ) -> io::Result<ConnectedResourceEffects> {
        let mut effects = self.PrepareNode(node, scripts, true)?;
        if !effects.connected {
            return Ok(effects);
        }
        let children = self
            .document
            .borrow()
            .GetDocument()
            .Node(node)
            .Children()
            .to_vec();
        for child in children {
            let child_effects = self.PrepareSubtree(child, scripts)?;
            effects.style_sheet_changed |= child_effects.style_sheet_changed;
        }
        Ok(effects)
    }
}
