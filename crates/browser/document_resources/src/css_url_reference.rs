//! CSSOM half of the stylesheet URL rebasing in `loader::document_loader::ResolveCSSURLs`.
//! It names `cssom`, so it sits with the document-side stylesheet clients.
use loader::document_loader::{RebaseCSSURLs, ResolveCSSURLs};
use memory_allocator::AllocatedString;
use std::io;

/// Resolves stylesheet URLs in both the authoritative declaration source and
/// the already typed/projected CSSOM view. Parsing belongs to `style`; the
/// loader only rebases resource references and must not invoke a second CSS
/// declaration parser or depend back on the style engine.
pub fn ResolveCSSStyleSheetURLs(
    sheet: &mut cssom::CSSStyleSheet,
    base_url: &str,
) -> io::Result<()> {
    // Resolve once before sharing the resource. Taking &mut rules on a
    // subsequent commit would unnecessarily detach the entire projection.
    if sheet.URLsResolvedFor(base_url) {
        return Ok(());
    }
    fn resolve_block(
        text: &mut String,
        declarations: &mut [cssom::CSSDeclaration],
        base_url: &str,
    ) -> io::Result<()> {
        ResolveCSSURLs(text, base_url)?;
        for declaration in declarations {
            ResolveCSSURLs(&mut declaration.value, base_url)?;
        }
        Ok(())
    }

    // Typed URL values use CSSParserContext. Only legacy CSSOM consumers
    // need the serialized, rebased declaration strings. ResolveUrl returns
    // the serialized URL even for invalid input (see ResolveURLUTF16).
    let base = base_url.to_owned();
    sheet.TransformRuleProjection(move |rules| {
        let resolve_text = |text: &mut AllocatedString| {
            if let (_, Some(replacement)) = RebaseCSSURLs(text, &base)
                .expect("the URL resolver serializes valid and invalid URLs")
            {
                *text = AllocatedString::new_in(replacement, text.allocator());
            }
        };
        for rule in rules {
            resolve_text(&mut rule.declaration_text);
            for declaration in &mut rule.declarations {
                resolve_text(&mut declaration.value);
            }
        }
    });
    for rule in sheet.font_faces.iter_mut() {
        resolve_block(&mut rule.declaration_text, &mut rule.declarations, base_url)?;
    }
    for keyframes in &mut sheet.keyframes {
        for frame in &mut keyframes.keyframes {
            resolve_block(
                &mut frame.declaration_text,
                &mut frame.declarations,
                base_url,
            )?;
        }
    }
    sheet.DidResolveURLs(base_url);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::ResolveCSSStyleSheetURLs;

    #[test]
    fn stylesheet_url_rewrites_keep_source_and_cssom_views_in_sync() {
        // Resource-layer storage fixture: this test verifies URL rebasing, while
        // Style owns acceptance and page semantics of the rewritten source.
        let mut sheet = style::ParseCSS(
            std::rc::Rc::new(weborigin::URLProvider),
            ".x{--image:url(../image.png)}@font-face{font-family:x;src:url(font.woff2)}@keyframes move{from{--image:url(a.png)}}",
        );
        ResolveCSSStyleSheetURLs(&mut sheet, "https://example.test/css/site.css").unwrap();
        assert!(sheet.rules[0]
            .declaration_text
            .contains("https://example.test/image.png"));
        assert!(sheet.rules[0].declarations[0]
            .value
            .contains("https://example.test/image.png"));
        assert!(sheet.font_faces[0]
            .declaration_text
            .contains("https://example.test/css/font.woff2"));
        assert!(sheet.keyframes[0].keyframes[0]
            .declaration_text
            .contains("https://example.test/css/a.png"));
    }
}
