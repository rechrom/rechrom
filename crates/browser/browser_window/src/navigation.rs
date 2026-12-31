use browser::page::Page;
use std::{io, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    CurrentTab,
    NewTab,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavigationRequest {
    pub url: String,
    pub disposition: Disposition,
}

/// Resolve an anchor's default navigation after dispatch and preventDefault.
/// This host policy creates tabs; the DOM and interaction crates never do.
pub fn link_request(page: &Page, target: u64) -> Option<NavigationRequest> {
    let owner = page.Document();
    let document = owner.GetDocument();
    let mut index = document.FindNodeById(target);
    while let Some(i) = index {
        let node = document.Node(i);
        if node.IsHTMLElement("a") {
            let href = &node.FindAttribute("href")?.value;
            if href.starts_with('#') {
                return None;
            }
            let base_node =
                (0..document.NodeCount()).find(|&i| document.Node(i).IsHTMLElement("base"));
            let base_href = base_node.and_then(|i| document.Node(i).FindAttribute("href"));
            let base = base_href
                .and_then(|href| url::Url::parse(&page.URL()).ok()?.join(&href.value).ok())
                .or_else(|| url::Url::parse(&page.URL()).ok())?;
            let resolved = base.join(href).ok()?;
            if !matches!(resolved.scheme(), "http" | "https" | "file") {
                return None;
            }
            let target = node
                .FindAttribute("target")
                .or_else(|| base_node.and_then(|i| document.Node(i).FindAttribute("target")));
            let disposition =
                if target.is_some_and(|target| target.value.eq_ignore_ascii_case("_blank")) {
                    Disposition::NewTab
                } else {
                    Disposition::CurrentTab
                };
            return Some(NavigationRequest {
                url: resolved.into(),
                disposition,
            });
        }
        index = node.Parent();
    }
    None
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

pub fn normalize_address(input: &str) -> io::Result<String> {
    let input = input.trim();
    if input.is_empty() {
        return Err(invalid("address is empty"));
    }
    if input == "about:home" || input == "about:blank" {
        return Ok(input.into());
    }
    if Path::new(input).exists() {
        let path = std::fs::canonicalize(input)?;
        return url::Url::from_file_path(path)
            .map(String::from)
            .map_err(|_| invalid("invalid file path"));
    }
    let address = if input.contains("://") || input.starts_with("data:") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let url = url::Url::parse(&address).map_err(|error| invalid(error.to_string()))?;
    if !matches!(url.scheme(), "http" | "https" | "file" | "data") {
        return Err(invalid("unsupported URL scheme"));
    }
    Ok(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses_keep_queries_and_default_to_https() {
        assert_eq!(
            normalize_address(" baidu.com/s?wd=rust ").unwrap(),
            "https://baidu.com/s?wd=rust"
        );
        assert_eq!(normalize_address("about:blank").unwrap(), "about:blank");
        assert!(normalize_address("javascript://anything").is_err());
    }
}
