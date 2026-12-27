//! Owner-thread DOM utilities for the Page embedder.
use browser::page::Page;
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use std::io;
// Use the same connected TreeScope index as Document.getElementById.
// Replacing a panel can leave disconnected nodes with the same id in the arena.
fn find_element(page: &Page, name: &str) -> Option<dom::Element> {
    let owner = page.Document();
    let document = owner.GetDocument();
    let index = document.FindElementByIdInTreeScope(document.Root(), name)?;
    document.ElementHandle(index)
}

pub fn find_web_contents(page: &Page, name: &str) -> Option<dom::Element> {
    let element = find_element(page, name)?;
    let owner = page.Document();
    let document = owner.GetDocument();
    document
        .Node(element.Index(document)?)
        .IsHTMLElement("web-contents")
        .then_some(element)
}

pub fn find_id(page: &Page, name: &str) -> Option<u64> {
    find_element(page, name).map(dom::Element::Id)
}

pub(crate) fn chrome_hover_chain(page: &Page, target: Option<u64>) -> Vec<u64> {
    let owner = page.Document();
    let doc = owner.GetDocument();
    let mut index = target.and_then(|id| doc.FindNodeById(id));
    let mut chain = Vec::new();
    while let Some(i) = index {
        let node = doc.Node(i);
        if let Some(id) = node.FindAttribute("id") {
            if id.value.starts_with("tab-")
                || id.value.starts_with("close-")
                || matches!(
                    id.value.as_str(),
                    "omnibox"
                        | "back"
                        | "forward"
                        | "reload"
                        | "site"
                        | "menu"
                        | "clear"
                        | "cancel"
                        | "tabsearch"
                        | "newtab"
                )
            {
                chain.push(node.Id());
            }
        }
        index = node.Parent();
    }
    chain
}
pub(crate) fn set_control_highlight(
    page: &mut Page,
    id: u64,
    hovered: bool,
    pressed: bool,
) -> io::Result<()> {
    let value = {
        let owner = page.Document();
        let doc = owner.GetDocument();
        let Some(i) = doc.FindNodeById(id) else {
            return Ok(());
        };
        let mut classes = doc.Node(i).FindAttribute("class").map_or(Vec::new(), |a| {
            a.value
                .split_whitespace()
                .filter(|class| !matches!(*class, "hovered" | "pressed"))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        });
        if hovered {
            classes.push("hovered".into());
        }
        if pressed {
            classes.push("pressed".into());
        }
        classes.join(" ")
    };
    page.ApplyDOMMutation(DOMMutation {
        mutation_type: DOMMutationType::kSetAttribute,
        target_node_id: id,
        name: "class".into(),
        value,
        ..Default::default()
    })
}
/// The nearest actionable ancestor owns a chrome hit. The title, icon,
/// throbber and SVG paths are parts of a Tab, while its close button is
/// a distinct control (chrome/browser/ui/views/tabs/tab.cc:694-741).
pub(crate) fn control_id(page: &Page, target: u64) -> Option<String> {
    let owner = page.Document();
    let document = owner.GetDocument();
    let mut index = document.FindNodeById(target);
    while let Some(i) = index {
        let node = document.Node(i);
        if let Some(id) = node.FindAttribute("id") {
            // LocationBarView forwards its surrounding padding to the
            // omnibox (location_bar_view.cc:1630-1642). The site button
            // takes precedence because it is encountered first.
            if id.value == "omnibox" {
                return Some("address".into());
            }
            if node.IsHTMLElement("button")
                || node.IsHTMLElement("input")
                || id.value.starts_with("tab-")
            {
                return Some(id.value.clone());
            }
        }
        // Hit testing can return the input's internal editor or its text.
        index = document.ParentOrShadowHostElement(i);
    }
    None
}
