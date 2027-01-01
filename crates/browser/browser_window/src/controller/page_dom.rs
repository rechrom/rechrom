//! Owner-thread DOM utilities for the Page embedder.
use browser::page::Page;
use browser::page::PageHostInput;
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use std::io;

pub fn find_web_contents(page: &Page, name: &str) -> Option<dom::Element> {
    page.Query().ElementById(name, Some("web-contents"))
}

pub fn find_id(page: &Page, name: &str) -> Option<u64> {
    page.Query().ElementById(name, None).map(dom::Element::Id)
}

pub(crate) fn chrome_hover_chain(page: &Page, target: Option<u64>) -> Vec<u64> {
    let mut chain = Vec::new();
    if let Some(target) = target {
        page.Query().FindAncestor(target, false, |node| {
            if node.IsHTMLElement("button")
                || node
                    .Attribute("id")
                    .is_some_and(|id| id == "omnibox" || id.starts_with("tab-"))
            {
                chain.push(node.Id());
            }
            None::<()>
        });
    }
    chain
}

pub(crate) fn set_control_highlight(
    page: &mut Page,
    id: u64,
    hovered: bool,
    pressed: bool,
) -> io::Result<()> {
    let Some(value) = page.Query().Node(id, |node| {
        let mut classes = node
            .Attribute("class")
            .unwrap_or_default()
            .split_whitespace()
            .filter(|class| !matches!(*class, "hovered" | "pressed"))
            .collect::<Vec<_>>();
        if hovered {
            classes.push("hovered");
        }
        if pressed {
            classes.push("pressed");
        }
        classes.join(" ")
    }) else {
        return Ok(());
    };
    page.Apply(PageHostInput::DocumentMutation(DOMMutation {
        mutation_type: DOMMutationType::kSetAttribute,
        target_node_id: id,
        name: "class".into(),
        value,
        ..Default::default()
    }))
}
/// The nearest actionable ancestor owns a chrome hit. The title, icon,
/// throbber and SVG paths are parts of a Tab, while its close button is
/// a distinct control (chrome/browser/ui/views/tabs/tab.cc:694-741).
pub(crate) fn control_id(page: &Page, target: u64) -> Option<String> {
    page.Query().FindAncestor(target, true, |node| {
        let id = node.Attribute("id")?;
        // LocationBarView forwards its surrounding padding to the omnibox.
        // The site button takes precedence because it is encountered first.
        if id == "omnibox" {
            return Some("address".into());
        }
        (node.IsHTMLElement("button") || node.IsHTMLElement("input") || id.starts_with("tab-"))
            .then(|| id.to_owned())
    })
}
