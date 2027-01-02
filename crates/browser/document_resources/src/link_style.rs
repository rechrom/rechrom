//! One HTMLLinkElement attachment, shared by parser and live DOM discovery.
//! LinkStyle::Process, OwnerRemoved (core/html/link_style.cc:327-338,401-409).
use dom::load_event_delay_count::LoadEventDelayLease;
use dom::persistent_document::DOMNode;
use dom::Document;
use std::rc::Rc;

/// Media is attachment metadata, not a new fetch. The same link may change
/// media even from its own load listener, without replacing its CSSStyleSheet.
pub fn LinkStyleSignature(node: &DOMNode) -> String {
    let attr = |name| node.FindAttribute(name).map_or("", |a| a.value.as_str());
    format!(
        "{}\0{}\0{}\0{}\0{}",
        attr("href"),
        attr("rel"),
        attr("type"),
        node.FindAttribute("disabled").is_some(),
        attr("title"),
    )
}

pub fn IsCurrentLinkStyle(document: &Document, id: u64, signature: &Rc<str>) -> bool {
    // Disconnecting invalidates even an identical subsequent request.
    document.StyleState().link_style_requests.get(&id)
        .is_some_and(|request| Rc::ptr_eq(request, signature))
        && document.FindNodeById(id).is_some_and(|i| {
            let node = document.Node(i);
            document.IsConnectedToDocument(i)
                && node.IsHTMLElement("link")
                && LinkStyleSignature(node) == signature.as_ref()
        })
}

/// HTMLLinkElement::ScheduleEvent (html_link_element.cc:443-465). Take the
/// delay from the actual Document, including while it is lent to the parser.
/// Dispatch, cancellation and window teardown all release the same lease.
pub struct LinkStyleEvent {
    pub id: u64,
    pub loaded: bool,
    pub(crate) signature: Rc<str>,
    _delay: LoadEventDelayLease,
}
impl LinkStyleEvent {
    pub fn new(document: &Document, id: u64, signature: Rc<str>, loaded: bool) -> Self {
        Self {
            id,
            loaded,
            signature,
            _delay: document.LoadEventDelayCounterForDocument(document.RootHandle()).Acquire(),
        }
    }

    pub fn IsCurrent(&self, document: &Document) -> bool {
        IsCurrentLinkStyle(document, self.id, &self.signature)
    }
}
