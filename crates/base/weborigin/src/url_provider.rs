use foundation::url_provider::IURLProvider;
use url::Url;

pub struct URLProvider;

impl IURLProvider for URLProvider {
    fn Resolve(&self, base: Option<&str>, value: &str) -> Option<String> {
        base.and_then(|base| Url::parse(base).ok())
            .and_then(|base| if value.is_empty() { Some(base) } else { base.join(value).ok() })
            .or_else(|| Url::parse(value).ok())
            .map(Into::into)
    }

    fn StrippedReferrer(&self, value: &str) -> Option<String> {
        let mut url = Url::parse(value).ok()?;
        if !matches!(url.scheme(), "http" | "https") {
            return None;
        }
        let _ = url.set_username("");
        let _ = url.set_password(None);
        url.set_fragment(None);
        Some(url.into())
    }

    fn EqualIgnoringFragment(&self, a: &str, b: &str) -> bool {
        let (Ok(mut a), Ok(mut b)) = (Url::parse(a), Url::parse(b)) else {
            return false;
        };
        a.set_fragment(None);
        b.set_fragment(None);
        a == b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_urls_keep_whatwg_and_referrer_semantics() {
        let base = "https://例子.测试/css/main.css#fragment";
        assert_eq!(URLProvider.Resolve(Some(base), "../x y").as_deref(),
                   Some("https://xn--fsqu00a.xn--0zwm56d/x%20y"));
        assert!(URLProvider.EqualIgnoringFragment(base, "https://xn--fsqu00a.xn--0zwm56d/css/main.css"));
        assert!(!URLProvider.EqualIgnoringFragment("#a", "#b"));
        assert_eq!(URLProvider.StrippedReferrer("https://u:p@EXAMPLE.org/a?q#b").as_deref(), Some("https://example.org/a?q"));
        assert_eq!(URLProvider.StrippedReferrer("data:,x"), None);
    }
}
