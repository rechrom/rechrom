//! Owner-thread DOM utilities for the Page embedder.
use browser::page::Page;

pub fn find_web_contents(page: &Page, name: &str) -> Option<dom::Element> {
    page.Query().ElementById(name, Some("web-contents"))
}

pub fn find_id(page: &Page, name: &str) -> Option<u64> {
    page.Query().ElementById(name, None).map(dom::Element::Id)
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
