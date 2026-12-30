//! Replay the engine's observations through the same agents as native CDP.
use super::{call, document};
use crate::{performance::ShiftSource, runtime::ConsoleArgument, Inspector, NetworkAgent};
use browser_inspection::wire::{Metric, Primitive, Probe, Request, Resource};
use std::{sync::Arc, time::Instant};

fn argument(p: Primitive) -> ConsoleArgument<Primitive> {
    match p {
        Primitive::Preview(length, entries) => ConsoleArgument::Preview { length, entries },
        p => ConsoleArgument::Value(document::remote(p)),
    }
}
pub(super) fn apply(i: &Arc<Inspector>, probe: Probe, at: Instant) {
    let time = |age| at.checked_sub(age).unwrap_or(at);
    match probe {
        Probe::Commit => document::commit(i),
        Probe::Frame(f) => i.frame_committed(f),
        Probe::Removed(id) => i.frame_removed(id),
        Probe::DomReady => i.dom_content_loaded(),
        Probe::Loaded => i.load_event_fired(),
        Probe::Location(url) => i.within_document(&url),
        Probe::Console(name, args, location) => i.console(
            &name,
            args,
            location.as_ref().map(|(s, l, c)| (s.as_str(), *l, *c)),
            argument,
        ),
        Probe::Log(s, t, url) => i.report_log(&s, &t, &url),
        Probe::Error(m, url, l, c, stack) => i.report_exception(&m, &url, l, c, &stack),
        Probe::PageError(json) => {
            if let Ok(error) = serde_json::from_str(&json) {
                i.report_page_error(error)
            }
        }
        Probe::File(f, m, n) => {
            i.report_file_chooser_opened(&f, m, n);
        }
        Probe::Color(id, f, node, color, options) => {
            let reply = Arc::new(move |value, end| {
                let _ = call::<()>(Request::Color(id, value, end));
            });
            i.report_color_chooser_opened(id, &f, node, color, &options, reply);
        }
        Probe::Mutation(h, change) => document::mutation(i, h, change),
        Probe::Metric(kind, name, start, metric) => document::metric(|observer| {
            let Some(entry) = observer.entry(&kind, &name, start) else {
                return;
            };
            match metric {
                Metric::Paint(r, l, z, url, id, n) => entry.largest_paint(r, l, z, &url, &id, n),
                Metric::Shift(v, r, t, s) => entry.layout_shift(
                    v,
                    r,
                    t,
                    s.into_iter().map(|(node, previous, current)| ShiftSource {
                        node,
                        previous,
                        current,
                    }),
                ),
                Metric::Event(id, d, p, e) => entry.event_timing(id, d, p, e),
            }
        }),
        Probe::Resource(id, kind, event) => {
            let a = NetworkAgent {
                inspector: i,
                id: &id,
                kind: &kind,
            };
            match event {
                Resource::Sent(f, u, m, r, h, b, e) => a.sent_at(f, &u, &m, &r, &h, &b, e, at),
                Resource::Redirect(u, s, to, m, r, t) => {
                    a.redirect(&u, s, &to, &m, &r, t.map(time))
                }
                Resource::Response(u, s, m, h, start, end, p) => {
                    a.response(&u, s, &m, &h, start.map(time), end.map(time), &p)
                }
                Resource::Received(bytes, size, t) => a.received_data(&bytes, size, t.map(time)),
                Resource::Finished(n, t) => a.finished(n, t.map(time)),
                Resource::Failed(e, c) => a.failed(&e, c),
            }
        }
    }
}
