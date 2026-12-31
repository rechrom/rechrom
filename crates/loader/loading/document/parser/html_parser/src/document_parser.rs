//! DocumentInit::ComputeDocumentType (document_init.cc:169–173) and
//! Document::CreateParser (document.cc:3653–3685). The assembly owns the
//! selected engines across navigations. Each parser lives for one document.
pub use loader_html_parser::HTMLParserEngine;
pub use loader_parser_base::{
    DocumentParser, IDocumentParserEngine, IHTMLParserEngine, IXMLParserEngine,
    ParserPreloadScanner, ScriptableDocumentParser, SelectedParser, XMLParserFactory,
};
pub use loader_xml_parser::{XMLParserEngine, XML_PARSER};
use std::io;

pub struct DocumentParserEngine {
    html: Box<dyn IHTMLParserEngine>,
    xml: Option<Box<dyn IXMLParserEngine>>,
}

impl DocumentParserEngine {
    pub fn new(html: Box<dyn IHTMLParserEngine>, xml: Box<dyn IXMLParserEngine>) -> Self {
        Self {
            html,
            xml: Some(xml),
        }
    }

    pub fn HTMLOnly(html: Box<dyn IHTMLParserEngine>) -> Self {
        Self { html, xml: None }
    }
}

impl Default for DocumentParserEngine {
    fn default() -> Self {
        if XML_PARSER.is_some() {
            Self::new(Box::new(HTMLParserEngine), Box::new(XMLParserEngine))
        } else {
            Self::HTMLOnly(Box::new(HTMLParserEngine))
        }
    }
}

impl IDocumentParserEngine for DocumentParserEngine {
    fn SelectParser(&self, mime_type: &str) -> io::Result<SelectedParser<'_>> {
        let essence = mime_type.split(';').next().unwrap_or("").trim();
        if essence.eq_ignore_ascii_case("image/svg+xml") {
            return self.xml.as_deref().map(SelectedParser::SVG).ok_or_else(|| {
                io::Error::new(io::ErrorKind::Unsupported, "XML parsing unavailable")
            });
        }
        Ok(SelectedParser::HTML(self.html.as_ref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_assembly_routes_mime_to_the_installed_children() {
        let parser =
            DocumentParserEngine::new(Box::new(HTMLParserEngine), Box::new(XMLParserEngine));
        assert!(matches!(
            parser.SelectParser("text/html; charset=utf-8"),
            Ok(SelectedParser::HTML(_))
        ));
        assert!(matches!(
            parser.SelectParser(" Image/SVG+XML ; charset=utf-8"),
            Ok(SelectedParser::SVG(_))
        ));
        let html = DocumentParserEngine::HTMLOnly(Box::new(HTMLParserEngine));
        assert!(matches!(
            html.SelectParser("image/svg+xml"),
            Err(e) if e.kind() == io::ErrorKind::Unsupported
        ));
    }
}
