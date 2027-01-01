use crate::styled_markup_serializer::*;
use crate::{
    markup_accumulator::MarkupDocument,
    markup_formatter::{self as fmt, SerializationType},
    styled_markup_accumulator::ConvertHtmlTextToInterchangeFormat,
    styled_markup_accumulator::TextOffset,
    CreateMarkupOptions, SerializationError,
};
/// `<div><b>hello</b><i>world</i></div>` in a live HTML Document; `nodes`
/// names div, b, "hello", i, "world" in tree order.
struct Document {
    owner: dom::DOM,
    nodes: [usize; 5],
}
impl Document {
    fn InlineSiblings() -> Self {
        let mut owner = dom::DOM::new();
        let document = owner.GetDocumentMut();
        let mut element =
            |tag: &str| document.CreateElement(dom::DOMNamespace::kHTML, tag.into(), Vec::new());
        let (div, b, i) = (element("div"), element("b"), element("i"));
        let hello = document.CreateText("hello".into());
        let world = document.CreateText("world".into());
        document.AppendChild(div, b);
        document.AppendChild(b, hello);
        document.AppendChild(div, i);
        document.AppendChild(i, world);
        Self {
            owner,
            nodes: [div, b, hello, i, world],
        }
    }
}
impl StyledMarkupDocument for Document {
    type Style = Vec<u16>;
    fn GetDocument(&self) -> &dom::Document {
        self.owner.GetDocument()
    }
    fn Facts(&self, n: usize) -> SerializationNodeFacts {
        SerializationNodeFacts {
            has_layout_object: true,
            is_html_element: MarkupDocument(self.GetDocument()).IsHTMLElement(n),
            selectable: true,
            ..Default::default()
        }
    }
    fn RenderedText(
        &self,
        n: usize,
        start: usize,
        end: usize,
        _: bool,
    ) -> Result<Vec<u16>, SerializationError> {
        Ok(MarkupDocument(self.GetDocument()).Data(n)[start..end].to_vec())
    }
    fn WrappingStyle(&self, _: usize, _: bool) -> Result<Option<Self::Style>, SerializationError> {
        Ok(None)
    }
    fn InlineStyle(
        &self,
        _: usize,
        _: Option<&Self::Style>,
        _: bool,
        _: bool,
        _: bool,
        _: bool,
    ) -> Result<Self::Style, SerializationError> {
        Ok(vec![])
    }
    fn TextWrappingStyle(
        &self,
        s: &Self::Style,
        _: bool,
    ) -> Result<Self::Style, SerializationError> {
        Ok(s.clone())
    }
    fn FullySelectedRootStyle(&self, _: usize) -> Result<Self::Style, SerializationError> {
        Ok(vec![])
    }
    fn StyleText<'a>(&self, s: &'a Self::Style) -> &'a [u16] {
        s
    }
}
fn Range(
    first: usize,
    end_node: usize,
    end_offset: usize,
    past_end: Option<usize>,
) -> MarkupRange<usize> {
    MarkupRange {
        first_node: Some(first),
        past_end,
        start: Some(TextOffset {
            node: first,
            offset: 1,
        }),
        end: Some(TextOffset {
            node: end_node,
            offset: end_offset,
        }),
        highest_node_to_serialize: None,
        fully_selected_root: None,
        interchange_newline_at_start: false,
        interchange_newline_at_end: false,
        first_node_after_start_newline: None,
        only_interchange_newline: false,
    }
}
#[test]
fn PartialRangeRetainsNestedFormattingAndClosesOpenedAncestors() {
    let d = Document::InlineSiblings();
    let markup = CreateMarkup(
        &d,
        Range(d.nodes[2], d.nodes[4], 3, None),
        MarkupTree::DOM,
        CreateMarkupOptions::default(),
    )
    .unwrap();
    assert_eq!(
        String::from_utf16(&markup).unwrap(),
        "<b>ello</b><i>wor</i>"
    );
    let markup = CreateMarkup(
        &d,
        Range(d.nodes[2], d.nodes[2], 4, Some(d.nodes[3])),
        MarkupTree::DOM,
        CreateMarkupOptions::default(),
    )
    .unwrap();
    assert_eq!(String::from_utf16(&markup).unwrap(), "<b>ell</b>");
}
#[test]
fn InterchangePreservesEdgeSpacesButInteriorInlineSpaceCanBreak() {
    let space = [32];
    assert_eq!(
        ConvertHtmlTextToInterchangeFormat(&space, false, false),
        space
    );
    assert_eq!(
        String::from_utf16(&ConvertHtmlTextToInterchangeFormat(&space, true, false)).unwrap(),
        "<span>\u{a0}</span>"
    );
    assert_eq!(
        String::from_utf16(&ConvertHtmlTextToInterchangeFormat(
            &[32, 32, 32],
            false,
            false
        ))
        .unwrap(),
        "<span>\u{a0}</span> <span>\u{a0}</span>"
    );
}
#[test]
fn FormattingPreservesWtf16AndEscapesHtmlAndXmlAttributes() {
    let mut html = Vec::new();
    fmt::AppendAttributeValue(
        &mut html,
        &[60, 62, 38, 34, 160, 9, 10, 13, 0xd800],
        SerializationType::Html,
    );
    let mut expected = "&lt;&gt;&amp;&quot;&nbsp;\t\n\r"
        .encode_utf16()
        .collect::<Vec<_>>();
    expected.push(0xd800);
    assert_eq!(html, expected);
    let mut xml = Vec::new();
    fmt::AppendAttributeValue(
        &mut xml,
        &[60, 62, 38, 34, 160, 9, 10, 13],
        SerializationType::Xml,
    );
    assert_eq!(
        String::from_utf16(&xml).unwrap(),
        "&lt;&gt;&amp;&quot;\u{a0}&#9;&#10;&#13;"
    );
}
