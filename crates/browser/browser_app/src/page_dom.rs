//! Owner-thread DOM utilities for the Page embedder.
use browser::page::Page;
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use std::io;
pub fn find_id(page: &Page, name: &str) -> Option<u64> {
    let owner = page.Document();
    let document = owner.GetDocument();
    let mut pending = vec![document.Root()];
    while let Some(index) = pending.pop() {
        let node = document.Node(index);
        if node
            .FindAttribute("id")
            .is_some_and(|attribute| attribute.value == name)
        {
            return Some(node.Id());
        }
        pending.extend(node.Children().iter().rev().copied());
    }
    // InnerHTML leaves detached arena nodes alive; only the connected tree is
    // the current chrome. An old tab label may have the same element id.
    None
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
