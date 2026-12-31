use std::io;

// cpp: browser/browser.cc:253-288
fn normalize_hierarchical_url(url: String) -> String {
    let Some(scheme) = url.find("://") else {
        return url;
    };
    let authority_end = scheme + 3;
    let Some(separator) = url[authority_end..].find(['/', '?', '#']) else {
        return url;
    };
    let path_start = authority_end + separator;
    if !url[path_start..].starts_with('/') {
        return url;
    }
    let suffix_start = url[path_start..]
        .find(['?', '#'])
        .map(|index| path_start + index)
        .unwrap_or(url.len());
    let path = &url[path_start..suffix_start];
    // URL Standard, path state: every slash terminates a segment, even
    // an empty one. Only dot segments are removed during resolution.
    if !path.contains("/.") {
        return url;
    }
    let mut segments = Vec::new();
    for segment in path[1..].split('/') {
        match segment {
            ".." => {
                segments.pop();
            }
            "." => {}
            _ => segments.push(segment),
        }
    }
    if path.ends_with("/.") || path.ends_with("/..") {
        segments.push("");
    }
    let mut normalized = String::from(&url[..=path_start]);
    normalized.push_str(&segments.join("/"));
    normalized.push_str(&url[suffix_start..]);
    normalized
}

#[allow(non_snake_case)]
pub fn ResolveUrl(base: &str, href: &str) -> io::Result<String> {
    // cpp: browser/browser.cc:290-329
    if href.is_empty() {
        return Ok(base.to_owned());
    }
    let colon = href.find(':');
    let slash = href.find('/');
    if colon.is_some_and(|colon| slash.is_none_or(|slash| colon < slash)) {
        return Ok(normalize_hierarchical_url(href.to_owned()));
    }
    if href.starts_with('#') {
        return Ok(format!(
            "{}{}",
            base.split('#').next().unwrap_or(base),
            href
        ));
    }
    if href.starts_with('?') {
        let end = base.find(['?', '#']).unwrap_or(base.len());
        return Ok(format!("{}{}", &base[..end], href));
    }
    if href.starts_with("//") {
        if let Some(scheme_end) = base.find(':') {
            return Ok(normalize_hierarchical_url(format!(
                "{}{}",
                &base[..scheme_end + 1],
                href
            )));
        }
    }
    if href.starts_with('/') {
        if let Some(authority) = base.find("//") {
            let path = base[authority + 2..]
                .find('/')
                .map(|offset| authority + 2 + offset)
                .unwrap_or(base.len());
            return Ok(normalize_hierarchical_url(format!(
                "{}{}",
                &base[..path],
                href
            )));
        }
    }
    let base_path = base.split(['?', '#']).next().unwrap_or(base);
    let Some(last_slash) = base_path.rfind('/') else {
        return Ok(href.to_owned());
    };
    Ok(normalize_hierarchical_url(format!(
        "{}{}",
        &base_path[..last_slash + 1],
        href
    )))
}

/// URL parsing consumes a scalar-value string (URL Standard USVString input),
/// unlike DOM/markup storage which remains WTF-16. Keep that normalization in
/// the URL owner and return its normalized serialized URL, not a DOM rewrite.
pub fn ResolveURLUTF16(base: &str, href: &[u16]) -> Vec<u16> {
    let scalar = char::decode_utf16(href.iter().copied())
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect::<String>();
    ResolveUrl(base, &scalar)
        .expect("the URL resolver returns its serialized invalid or valid URL")
        .encode_utf16()
        .collect()
}

// cpp: browser/browser.cc:467-474
fn Unquote(text: &str) -> &str {
    let text = text.trim_matches(|character: char| character.is_ascii_whitespace());
    if text.len() >= 2
        && ((text.starts_with('\'') && text.ends_with('\''))
            || (text.starts_with('"') && text.ends_with('"')))
    {
        &text[1..text.len() - 1]
    } else {
        text
    }
}

// cpp: browser/browser.cc:525-573
#[allow(non_snake_case)]
pub fn ResolveCSSURLs(value: &mut String, base_url: &str) -> io::Result<Vec<String>> {
    let (urls, replacement) = RebaseCSSURLs(value, base_url)?;
    if let Some(text) = replacement {
        *value = text;
    }
    Ok(urls)
}

/// Return the replacement only when a resource URL was found. This lets
/// each caller keep the original backing store and its allocator otherwise.
#[allow(non_snake_case)]
pub fn RebaseCSSURLs(value: &str, base_url: &str) -> io::Result<(Vec<String>, Option<String>)> {
    let bytes = value.as_bytes();
    if !bytes.contains(&b'(') {
        return Ok((Vec::new(), None));
    }
    let mut urls = Vec::new();
    // Most declarations have no URL. Search the original bytes and allocate
    // replacement storage only when a nonempty, complete URL is rewritten.
    let mut output = String::new();
    let mut copied = 0;
    let mut cursor = 0;
    while cursor < value.len() {
        let Some(found) = bytes[cursor..]
            .windows(4)
            .position(|token| token.eq_ignore_ascii_case(b"url("))
            .map(|offset| cursor + offset)
        else {
            break;
        };
        if found > 0
            && (bytes[found - 1].is_ascii_alphanumeric() || matches!(bytes[found - 1], b'-' | b'_'))
        {
            cursor = found + 4;
            continue;
        }
        let argument_start = found + 4;
        let mut quote = 0_u8;
        let mut end = argument_start;
        while end < bytes.len() {
            let character = bytes[end];
            if quote != 0 {
                if character == b'\\' && end + 1 < bytes.len() {
                    end += 1;
                } else if character == quote {
                    quote = 0;
                }
            } else if character == b'\'' || character == b'"' {
                quote = character;
            } else if character == b')' {
                break;
            }
            end += 1;
        }
        if end == bytes.len() {
            break;
        }
        let source = Unquote(&value[argument_start..end]);
        if source.is_empty() {
            cursor = end + 1;
            continue;
        }
        let resolved = ResolveUrl(base_url, source)?;
        if urls.is_empty() {
            output.reserve(value.len());
        }
        output.push_str(&value[copied..found]);
        output.push_str("url(\"");
        for character in resolved.chars() {
            if character == '\\' || character == '"' {
                output.push('\\');
            }
            output.push(character);
        }
        output.push_str("\")");
        urls.push(resolved);
        copied = end + 1;
        cursor = end + 1;
    }
    let replacement = (!urls.is_empty()).then(|| {
        output.push_str(&value[copied..]);
        output
    });
    Ok((urls, replacement))
}

#[cfg(test)]
mod tests {
    use super::ResolveUrl;

    #[test]
    fn resolves_web_resource_references() {
        let base = "https://example.test/docs/page.html?view=1#section";
        assert_eq!(
            ResolveUrl(base, "../assets/site.css").unwrap(),
            "https://example.test/assets/site.css"
        );
        assert_eq!(
            ResolveUrl(base, "//cdn.example.test/css/../site.css").unwrap(),
            "https://cdn.example.test/site.css"
        );
        assert_eq!(
            ResolveUrl(base, "../icons//dark/..?next=/../logo#view").unwrap(),
            "https://example.test/icons//?next=/../logo#view"
        );
        assert_eq!(
            ResolveUrl(base, "https://cdn.example.test?key=/a/../b").unwrap(),
            "https://cdn.example.test?key=/a/../b"
        );
        assert_eq!(
            ResolveUrl(base, "/styles/site.css?v=2").unwrap(),
            "https://example.test/styles/site.css?v=2"
        );
        assert_eq!(
            ResolveUrl(base, "?view=2").unwrap(),
            "https://example.test/docs/page.html?view=2"
        );
        assert_eq!(
            ResolveUrl(base, "#next").unwrap(),
            "https://example.test/docs/page.html?view=1#next"
        );
    }

    #[test]
    fn css_url_rewrites_preserve_non_url_text_quotes_and_unicode() {
        use super::ResolveCSSURLs;
        let base = "https://example.test/docs/page.html";
        for text in [
            "color: red",
            "rgba(1,2,3,0.5)",
            "myurl(a.png)",
            "url('')",
            "url('unfinished",
        ] {
            let mut value = text.to_owned();
            assert!(ResolveCSSURLs(&mut value, base).unwrap().is_empty());
            assert_eq!(value, text);
        }
        let mut value = "é前缀 URL('../a.png') rgb(1,2,3) url( b.png ) 尾部".to_owned();
        assert_eq!(
            ResolveCSSURLs(&mut value, base).unwrap(),
            [
                "https://example.test/a.png",
                "https://example.test/docs/b.png"
            ]
        );
        assert_eq!(value, "é前缀 url(\"https://example.test/a.png\") rgb(1,2,3) url(\"https://example.test/docs/b.png\") 尾部");
    }
}
