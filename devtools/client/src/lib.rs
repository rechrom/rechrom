//! Self-contained DevTools frontend. The host mounts this document and
//! connects its message bridge to a CDP channel.
pub fn document() -> String {
    format!(
        include_str!("index.html"),
        css = include_str!("devtools.css"),
        js = include_str!("devtools.js"),
    )
}
