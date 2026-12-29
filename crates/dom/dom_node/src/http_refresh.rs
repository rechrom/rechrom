//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! platform/network/http_parsers.cc:453-460,488-505,538-607;
//! core/html/html_meta_element.cc:583-606,628-642;
//! core/dom/document.cc:5345-5392; core/loader/http_refresh_scheduler.cc:128-146.
use crate::{
    document_parser_lifecycle::ScheduledHttpRefresh, persistent_document::PersistentDocument,
};
use std::time::Duration;
use weborigin::security::SandboxFlags;

fn ParseHTTPRefresh(content: &str, from_header: bool) -> Option<(Duration, &str)> {
    let space =
        |c: char| matches!(c, ' ' | '\t') || (!from_header && matches!(c, '\n' | '\r' | '\x0c'));
    let content = content.trim_start_matches(space);
    let end = content
        .find(|c| matches!(c, ';' | ',') || space(c))
        .unwrap_or(content.len());
    let time = &content[..end];
    // ParseRefreshTime accepts only digits and full stops. A second
    // full stop ends the number, and fractional seconds round down.
    if !time.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let end_number = time.match_indices('.').nth(1).map_or(end, |(i, _)| i);
    let seconds = time[..end_number].parse::<f64>().ok()?.floor();
    let delay = Duration::try_from_secs_f64(seconds).ok()?;
    let mut url = content[end..].trim_start_matches(space);
    if let Some(rest) = url.strip_prefix([';', ',']) {
        url = rest.trim_start_matches(space);
    }
    if url.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("url")) {
        if let Some(rest) = url[3..].trim_start_matches(space).strip_prefix('=') {
            url = rest.trim_start_matches(space);
        }
    }
    if let Some(quote @ ('\'' | '"')) = url.chars().next() {
        url = &url[1..];
        if let Some(end) = url.rfind(quote) {
            url = &url[..end];
        }
    }
    Some((delay, url.trim()))
}

impl PersistentDocument {
    pub(crate) fn ProcessMetaRefresh(&self, node: usize) {
        if !self.IsConnectedToDocument(node) || self.IsInShadowTree(node) {
            return;
        }
        let meta = self.Node(node);
        if meta
            .FindAttribute("http-equiv")
            .is_some_and(|a| a.value.eq_ignore_ascii_case("refresh"))
        {
            if let Some(content) = meta.FindAttribute("content") {
                self.MaybeHandleHttpRefresh(&content.value, false);
            }
        }
    }

    pub fn MaybeHandleHttpRefresh(&self, content: &str, from_header: bool) {
        let Some(window) = self.WindowNavigationApiOwner() else {
            return;
        };
        let Some((delay, target)) = ParseHTTPRefresh(content, from_header) else {
            return;
        };
        if !from_header
            && self
                .SecurityContext()
                .IsSandboxed(SandboxFlags::AUTOMATIC_FEATURES)
        {
            return;
        }
        // An omitted URL refreshes this document even in the presence of a base element.
        let url = if target.is_empty() {
            url::Url::parse(self.DocumentURL()).ok()
        } else {
            self.BaseURL().CompleteURL(target)
        };
        let Some(url) = url.filter(|url| url.scheme() != "javascript") else {
            return;
        };
        self.ScheduleHttpRefresh(
            ScheduledHttpRefresh {
                delay,
                url: url.into(),
                from_header,
                input_timestamp_micros: window.HttpRefreshInputTimeMicros(),
            },
            self.IsActive(),
        );
    }

    pub(crate) fn MaybeStartHttpRefreshTimer(&self) {
        if !self.ShouldStartHttpRefreshTimer() {
            return;
        }
        if let (Some(owner), Some(refresh)) =
            (self.WindowNavigationApiOwner(), self.PendingHttpRefresh())
        {
            self.SetHttpRefreshTask(owner.PostHttpRefreshTask(refresh.delay));
        }
    }
}
