//! Apply embedder updates on the owning Page's document sequence.
use super::{
    chrome::{controls::Controls, omnibox, web_contents},
    page::{Command, EventSink},
    page_presentation::Document,
    views::Panel,
};
use browser::page::{Page, PageHostInput};
use browser_renderer::TaskRunner;
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use interaction::input_events::{FocusEvent, InputEvent};
use std::{
    collections::{BTreeSet, VecDeque},
    io,
    sync::Arc,
};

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

#[derive(Clone)]
pub(crate) enum Patch {
    /// The preceding patches retired a subtree in a long-lived document.
    SubtreeRetired,
    InstallHost(crate::mount::Action),
    Panel(Arc<Panel>),
    WebContents {
        target: web_contents::Target,
        binding: Option<(Document, viz::adapter::SurfaceId)>,
    },
    MountedSurface {
        element: &'static str,
        page_id: crate::PageId,
        surface: Option<viz::adapter::SurfaceId>,
    },
    Embed {
        id: String,
        surface: Option<viz::adapter::SurfaceId>,
    },
    Image {
        id: String,
        source: String,
        bitmap: image_resource::ImmutableImageBitmap,
    },
    Attribute {
        id: String,
        name: String,
        value: Option<String>,
    },
    AppendHtml {
        id: String,
        value: String,
    },
    AppendChild {
        id: String,
        child: String,
    },
    Html {
        id: String,
        value: String,
    },
    Text {
        id: String,
        value: String,
    },
    Omnibox(omnibox::Update),
    Focus {
        id: String,
    },
}

/// The parser may expose later targets first. Only a contiguous prefix of
/// completed updates can be acknowledged by a browser root frame.
#[derive(Default)]
pub(super) struct Patches {
    pending: VecDeque<(Option<u64>, Patch)>,
    completed: BTreeSet<u64>,
    ready: u64,
    applied: u64,
    retired: Option<u64>,
}

impl Patches {
    pub fn extend(&mut self, batch: Vec<(Option<u64>, Patch)>) {
        self.pending.extend(batch);
    }

    /// Try each outstanding patch once per task. Even a no-op must schedule
    /// a frame if it advances the revision Display is waiting for.
    pub fn flush(
        &mut self,
        page: &mut Page,
        mut controls: Option<&mut Controls>,
        events: &EventSink,
        mount: Option<&TaskRunner<Command>>,
    ) -> io::Result<bool> {
        let previous = self.ready;
        let mut visual = false;
        for _ in 0..self.pending.len() {
            let (revision, patch) = self.pending.pop_front().unwrap();
            if !patch.apply(page, controls.as_deref_mut(), events, mount)? {
                self.pending.push_back((revision, patch));
                continue;
            }
            let Some(revision) = revision else {
                visual = true;
                continue;
            };
            if matches!(patch, Patch::SubtreeRetired) {
                self.retired = self.retired.max(Some(revision));
            }
            if revision != self.ready + 1 {
                self.completed.insert(revision);
                continue;
            }
            self.ready = revision;
            while self.completed.remove(&(self.ready + 1)) {
                self.ready += 1;
            }
        }
        if let Some(controls) = controls {
            controls.dispatch_pending();
        }
        Ok(visual || self.ready != previous)
    }

    pub fn finish_frame(&mut self, committed: bool) -> (u64, bool) {
        let changed = self.applied != self.ready;
        self.applied = self.ready;
        // This document can drop the retired layout roots only after commit.
        if committed && self.retired.is_some_and(|r| r <= self.applied) {
            self.retired = None;
            foundation::RequestLayoutHeapCollection();
        }
        (self.applied, changed)
    }
}

impl Patch {
    /// A missing target defers the patch until parsing or first layout catches up.
    fn apply(
        &self,
        page: &mut Page,
        mut controls: Option<&mut Controls>,
        events: &EventSink,
        mount: Option<&TaskRunner<Command>>,
    ) -> io::Result<bool> {
        let mutation = |mutation_type, target_node_id, value: &str| DOMMutation {
            mutation_type,
            target_node_id,
            value: value.into(),
            ..Default::default()
        };
        let change = match self {
            Self::SubtreeRetired => return Ok(true),
            Self::InstallHost(host) => {
                // Only the mounting request supplies this capability.
                let wake = mount.ok_or_else(|| io::Error::other("mounted host requires scripting"))?;
                // Never register against the initial empty document.
                if !page.HasCommittedDocument() {
                    return Ok(false);
                }
                let host = host.clone();
                let wake = wake.clone();
                let document = page.Query().DocumentVersion().0;
                page.Apply(PageHostInput::RegisterNativeScript("rechrom-host", move |window| {
                    let port = window
                        .document()
                        .get_element_by_id("rechrom-message")
                        .ok_or_else(|| io::Error::other("missing mounted page message port"))?;
                    let input = port.clone();
                    port.add_event_listener("rechrom-message", move |_| {
                        if let Some(message) = input.value() {
                            host(&message);
                        }
                    })?;
                    wake.send(Command::MountedHostReady(document))
                        .map_err(|_| io::Error::other("mounted document stopped"))
                }))?;
                return Ok(true);
            }
            Self::WebContents { target, binding } => {
                let controls = controls.ok_or(io::ErrorKind::PermissionDenied)?;
                return controls.bind(page, *target, *binding, events);
            }
            Self::Panel(model) => {
                let Some(changes) = controls.as_ref().and_then(|c| c.panel_changed(model.clone())) else {
                    return Ok(false);
                };
                // Panel changes belong to this one root revision.
                for change in changes {
                    if !change.apply(page, controls.as_deref_mut(), events, mount)? {
                        return Err(io::Error::other("missing browser panel element"));
                    }
                }
                return Ok(true);
            }
            Self::MountedSurface { element, page_id, surface } => {
                // Ignore a late publication after the trusted root rebound the slot.
                if let Some(node) = controls.and_then(|_| find_web_contents(page, element)) {
                    if web_contents::WebContentsElement::page_id(page, node) == Some(*page_id) {
                        page.Apply(PageHostInput::EmbeddedSurface(node, *surface))?;
                    }
                }
                return Ok(true);
            }
            Self::Embed { id, surface } => {
                let Some(node) = find_web_contents(page, id) else { return Ok(false) };
                page.Apply(PageHostInput::EmbeddedSurface(node, *surface))?;
                return Ok(true);
            }
            Self::Image { id, source, bitmap } => {
                if find_id(page, id).is_none() {
                    return Ok(false);
                }
                page.Apply(PageHostInput::EmbeddedImage(source, bitmap))?;
                return Ok(true);
            }
            Self::Omnibox(update) => {
                let controls = controls.ok_or(io::ErrorKind::PermissionDenied)?;
                return controls.omnibox.update(page, update);
            }
            Self::Focus { id } => {
                let Some(target_node_id) = find_id(page, id).filter(|_| page.CurrentFrame().is_some()) else {
                    return Ok(false);
                };
                page.Dispatch(&InputEvent::Focus(FocusEvent { target_node_id, ..Default::default() }))?;
                return Ok(true);
            }
            Self::Attribute { id, name, value } => {
                let Some(target_node_id) = find_id(page, id) else { return Ok(false) };
                if page.Query().Node(target_node_id, |node| node.Attribute(name) == value.as_deref()) == Some(true) {
                    return Ok(true);
                }
                let mut edit = match value {
                    Some(value) => mutation(DOMMutationType::kSetAttribute, target_node_id, value),
                    None => mutation(DOMMutationType::kRemoveAttribute, target_node_id, ""),
                };
                edit.name = name.clone();
                edit
            }
            Self::AppendChild { id, child } => {
                let Some(target_node_id) = find_id(page, id) else { return Ok(false) };
                let Some(child_node_id) = find_id(page, child) else { return Ok(false) };
                DOMMutation {
                    child_node_id,
                    ..mutation(DOMMutationType::kAppendChild, target_node_id, "")
                }
            }
            Self::AppendHtml { id, value } => {
                let Some(target_node_id) = find_id(page, id) else { return Ok(false) };
                DOMMutation {
                    source_node_id: target_node_id,
                    ..mutation(DOMMutationType::kInsertAdjacentHTML, target_node_id, value)
                }
            }
            Self::Html { id, value } => {
                let Some(target_node_id) = find_id(page, id) else { return Ok(false) };
                mutation(DOMMutationType::kSetInnerHTML, target_node_id, value)
            }
            Self::Text { id, value } => {
                let Some(target) = find_id(page, id) else { return Ok(false) };
                // Reuse a plain label's text node instead of replacing its child.
                mutation(DOMMutationType::kSetTextContent, page.Query().TextMutationTarget(target), value)
            }
        };
        page.Apply(PageHostInput::DocumentMutation(change))?;
        Ok(true)
    }
}
