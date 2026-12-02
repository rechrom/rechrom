pub use style_parser::media_query_parser::*;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::css_numeric_literal_value::CSSNumericLiteralValue;
    use crate::media_queries::media_query_exp::MediaQueryOperator;
    use crate::media_queries::media_query_set::MediaQuerySet;
    use crate::parser::css_parser_token::CSSParserTokenType::*;
    use crate::parser::css_parser_token_stream::CSSParserTokenStream;
    use crate::parser::css_tokenizer::CSSTokenizer;
    use foundation::{String, StringView};
    use std::rc::Rc;

    fn parse(text: &str) -> MediaQuerySet<CSSNumericLiteralValue> {
        ParseMediaQuerySet(text)
    }
    #[test]
    fn media_query_parser_lists_recover_at_top_level_commas() {
        for (input, expected) in [
            ("", ""),
            ("SCREEN, only print", "screen, only print"),
            ("screen and, print", "not all, print"),
            ("screen,", "screen, not all"),
            (",screen", "not all, screen"),
            ("layer, all", "not all, all"),
            ("(unknown: 1, 2), screen", "(unknown: 1, 2), screen"),
            (
                "screen and (width: 1px) or (width: 2px), print",
                "not all, print",
            ),
            ("only (width: 1px), print", "not all, print"),
            ("(width < = 1px), print", "(width < = 1px), print"),
        ] {
            assert_eq!(parse(input).MediaText().Utf8(), expected, "{input}");
        }
    }
    #[test]
    fn media_query_parser_range_bounds_and_unknown_fallback() {
        for (input, expected) in [
            ("(WIDTH<=10px)", "(width <= 10px)"),
            ("(10px < width <= 20px)", "(10px < width <= 20px)"),
            ("(20px >= width > 10px)", "(20px >= width > 10px)"),
            ("(width)", "(width)"),
            (
                "not (prefers-color-scheme:dark)",
                "not (prefers-color-scheme: dark)",
            ),
            ("(10px < width > 20px)", "(10px < width > 20px)"),
        ] {
            assert_eq!(parse(input).MediaText().Utf8(), expected, "{input}");
        }
        let range = parse("(10px < width <= 20px)");
        let mut expressions = Vec::new();
        range.QueryVector()[0].CollectExpressions(&mut expressions);
        assert_eq!(expressions.len(), 1);
        assert_eq!(expressions[0].Bounds().left.op, MediaQueryOperator::kLt);
        assert_eq!(expressions[0].Bounds().right.op, MediaQueryOperator::kLe);
        let mut expressions = Vec::new();
        parse("(10px < width > 20px)").QueryVector()[0].CollectExpressions(&mut expressions);
        assert!(expressions.is_empty()); // general-enclosed retains Unknown, never a false feature.
    }
    #[test]
    fn media_query_parser_custom_definition_boundary_and_set_copy_identity() {
        let mut parser = MediaQueryParser::new(MediaQueryFeatureFlags::default());
        let mut stream =
            CSSParserTokenStream::<CSSTokenizer>::new(StringView::from("screen; print"), 0);
        assert_eq!(
            parser
                .ParseCustomMediaDefinition(&mut stream)
                .MediaText()
                .Utf8(),
            "screen"
        );
        assert_eq!(stream.Peek().GetType(), kSemicolonToken);
        let queries = Rc::new(parse("screen, screen, print"));
        assert!(queries
            .CopyAndAdd(&String::from("SCREEN"), &mut parser)
            .is_none());
        let unchanged = queries
            .CopyAndRemove(&String::from("screen, print"), &mut parser)
            .unwrap();
        assert!(Rc::ptr_eq(&queries, &unchanged));
        assert_eq!(
            queries
                .CopyAndRemove(&String::from("SCREEN"), &mut parser)
                .unwrap()
                .MediaText()
                .Utf8(),
            "print"
        );
        assert!(queries
            .CopyAndRemove(&String::from("speech"), &mut parser)
            .is_none());
    }
}
