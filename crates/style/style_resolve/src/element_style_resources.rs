//! Source: /Users/zhenghuaiyu/chromium/src/third_party/blink/renderer/core/css/resolver/
//! Chromium commit: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! The generic ElementStyleResources<B: ElementStyleResourcesBackend> had no
//! implementation and was removed; only the mask-source branch shared with the
//! production resolver (document_style_engine::resolve) remains.
#![allow(non_snake_case)]

// cpp: element_style_resources.cc:374-390. One local/fetched mask decision
// shared by the translated resource owner and the production typed bridge.
pub fn LoadMaskSourceBranch<T>(
    is_local: bool,
    local: impl FnOnce() -> T,
    external: impl FnOnce() -> T,
) -> T {
    if is_local {
        local()
    } else {
        external()
    }
}
