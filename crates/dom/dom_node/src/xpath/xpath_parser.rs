//! Blink core/xml/xpath_parser.cc (the hand-written tokenizer, ExpandQName,
//! ParseStatement) and xpath_grammar.y. Blink runs the grammar as a bison
//! LALR(1) parser; this is a recursive-descent parser of the same grammar
//! that builds the same tree with the same actions:
//!
//! ```text
//! Expr                 := OrExpr
//! OrExpr               := AndExpr (kOr AndExpr)*
//! AndExpr              := EqualityExpr (kAnd EqualityExpr)*
//! EqualityExpr         := RelationalExpr (kEqOp RelationalExpr)*
//! RelationalExpr       := AdditiveExpr (kRelOp AdditiveExpr)*
//! AdditiveExpr         := MultiplicativeExpr ((kPlus | kMinus) MultiplicativeExpr)*
//! MultiplicativeExpr   := UnaryExpr (kMulOp UnaryExpr)*
//! UnaryExpr            := UnionExpr | kMinus UnaryExpr
//! UnionExpr            := PathExpr ('|' PathExpr)*
//! PathExpr             := LocationPath | FilterExpr
//!                       | FilterExpr '/' RelativeLocationPath
//!                       | FilterExpr DescendantOrSelf RelativeLocationPath
//! LocationPath         := RelativeLocationPath | AbsoluteLocationPath
//! AbsoluteLocationPath := '/' | '/' RelativeLocationPath
//!                       | DescendantOrSelf RelativeLocationPath
//! RelativeLocationPath := Step (('/' | DescendantOrSelf) Step)*
//! Step                 := (AxisSpecifier)? (NodeTest | kNameTest) PredicateList?
//!                       | AbbreviatedStep
//! FilterExpr           := PrimaryExpr PredicateList?
//! PrimaryExpr          := kVariableReference | '(' Expr ')' | kLiteral | kNumber
//!                       | FunctionCall
//! ```
//!
//! The tokenizer depends only on the previous token, so the token stream is
//! the one bison's yylex calls produce; a namespace prefix is resolved when
//! its Step is complete, as the grammar's Step action runs ExpandQName.

use foundation::number_conversion::double_conversion::ChromiumDoubleConversion;
use foundation::number_conversion::dtoa::StringToDoubleUtf16;

use super::xpath_expression_node::{Expression, ExpressionKind};
use super::xpath_functions::CreateFunction;
use super::xpath_path::{NewFilter, NewPath, LocationPath};
use super::xpath_predicate::{
    EqTestOpcode, LogicalOpcode, NewEqTestOp, NewLogicalOp, NewNegative, NewNumber, NewNumericOp,
    NewStringExpression, NewUnion, NumericOpcode, Predicate,
};
use super::xpath_step::{Axis, NodeTest, NodeTestKind, Step};
use super::xpath_util::{IsXMLSpace, StripWhiteSpace, XPathException, XPathExceptionCode};

/// The namespace resolver (V8XPathNSResolver::lookupNamespaceURI): the URI
/// of `prefix`, or `None` (null, or the callback threw).
pub type NamespaceResolver<'r> = &'r mut dyn FnMut(&str) -> Option<String>;

/// xpath_grammar_generated.h's token kinds with their semantic values
/// (xpath_parser.h Token).
#[derive(Clone, Debug, PartialEq)]
enum Token {
    /// End of input (token 0).
    End,
    /// The one-character tokens `( ) [ ] @ , | / .`.
    Char(u8),
    AxisName(Axis),
    NodeType(String),
    PI(String),
    FunctionName(String),
    Literal(String),
    VariableReference(String),
    Number(String),
    NameTest(String),
    DotDot,
    SlashSlash,
    MulOp(NumericOpcode),
    EqOp(EqTestOpcode),
    RelOp(EqTestOpcode),
    Plus,
    Minus,
    And,
    Or,
    XPathError,
}

// cpp: xpath_parser.cc XMLCat.
#[derive(PartialEq, Eq)]
enum XMLCat {
    kNameStart,
    kNameCont,
    kNotPartOfName,
}

// cpp: xpath_parser.cc CharCat.
fn CharCat(a_char: u16) -> XMLCat {
    use foundation::unicode::*;
    // might need to add some special cases from the XML spec.
    if a_char == b'_' as u16 {
        return XMLCat::kNameStart;
    }
    if a_char == b'.' as u16 || a_char == b'-' as u16 {
        return XMLCat::kNameCont;
    }
    let category = Category(a_char as i32);
    if category
        & (kLetter_Uppercase | kLetter_Lowercase | kLetter_Other | kLetter_Titlecase | kNumber_Letter)
        != 0
    {
        return XMLCat::kNameStart;
    }
    if category
        & (kMark_NonSpacing
            | kMark_SpacingCombining
            | kMark_Enclosing
            | kLetter_Modifier
            | kNumber_DecimalDigit)
        != 0
    {
        return XMLCat::kNameCont;
    }
    XMLCat::kNotPartOfName
}

// cpp: xpath_parser.cc IsAxisName.
fn AxisNamed(name: &str) -> Option<Axis> {
    Some(match name {
        "ancestor" => Axis::kAncestorAxis,
        "ancestor-or-self" => Axis::kAncestorOrSelfAxis,
        "attribute" => Axis::kAttributeAxis,
        "child" => Axis::kChildAxis,
        "descendant" => Axis::kDescendantAxis,
        "descendant-or-self" => Axis::kDescendantOrSelfAxis,
        "following" => Axis::kFollowingAxis,
        "following-sibling" => Axis::kFollowingSiblingAxis,
        "namespace" => Axis::kNamespaceAxis,
        "parent" => Axis::kParentAxis,
        "preceding" => Axis::kPrecedingAxis,
        "preceding-sibling" => Axis::kPrecedingSiblingAxis,
        "self" => Axis::kSelfAxis,
        _ => return None,
    })
}

// cpp: xpath_parser.cc IsNodeTypeName.
fn IsNodeTypeName(name: &str) -> bool {
    matches!(name, "comment" | "text" | "processing-instruction" | "node")
}

/// The tokenizer state of xpath::Parser.
struct Lexer {
    data: Vec<u16>,
    next_pos: usize,
    /// The previous token, `None` before the first (type 0).
    last_token: Option<Token>,
}

impl Lexer {
    // cpp: xpath_parser.cc Parser::IsBinaryOperatorContext: whether the
    // current token can be a binary operator given the previous token
    // (disambiguates `*`, div, and, or, mod; http://www.w3.org/TR/xpath
    // #exprlex).
    fn IsBinaryOperatorContext(&self) -> bool {
        match &self.last_token {
            None => false,
            Some(token) => !matches!(
                token,
                Token::Char(b'@' | b'(' | b'[' | b',' | b'/' | b'|')
                    | Token::AxisName(_)
                    | Token::And
                    | Token::Or
                    | Token::MulOp(_)
                    | Token::SlashSlash
                    | Token::Plus
                    | Token::Minus
                    | Token::EqOp(_)
                    | Token::RelOp(_)
            ),
        }
    }

    // https://www.w3.org/TR/1999/REC-xpath-19991116/#NT-ExprWhitespace
    fn SkipWS(&mut self) {
        while self.next_pos < self.data.len() && IsXMLSpace(self.data[self.next_pos]) {
            self.next_pos += 1;
        }
    }

    fn MakeTokenAndAdvance(&mut self, token: Token, advance: usize) -> Token {
        self.next_pos += advance;
        token
    }

    // Returns next char if it's there and interesting, 0 otherwise.
    fn PeekAheadHelper(&self) -> u8 {
        if self.next_pos + 1 >= self.data.len() {
            return 0;
        }
        let next = self.data[self.next_pos + 1];
        if next >= 0xff {
            return 0;
        }
        next as u8
    }

    fn PeekCurHelper(&self) -> u8 {
        if self.next_pos >= self.data.len() {
            return 0;
        }
        let next = self.data[self.next_pos];
        if next >= 0xff {
            return 0;
        }
        next as u8
    }

    fn Substring(&self, start: usize, end: usize) -> String {
        String::from_utf16_lossy(&self.data[start..end])
    }

    fn LexString(&mut self) -> Token {
        let delimiter = self.data[self.next_pos];
        let start_pos = self.next_pos + 1;
        self.next_pos = start_pos;
        while self.next_pos < self.data.len() {
            if self.data[self.next_pos] == delimiter {
                let value = self.Substring(start_pos, self.next_pos);
                self.next_pos += 1; // Consume the char.
                return Token::Literal(value);
            }
            self.next_pos += 1;
        }
        // Ouch, went off the end -- report error.
        Token::XPathError
    }

    fn LexNumber(&mut self) -> Token {
        let start_pos = self.next_pos;
        let mut seen_dot = false;
        // Go until end or a non-digits character.
        while self.next_pos < self.data.len() {
            let a_char = self.data[self.next_pos];
            if a_char >= 0xff {
                break;
            }
            if !(b'0' as u16..=b'9' as u16).contains(&a_char) {
                if a_char == b'.' as u16 && !seen_dot {
                    seen_dot = true;
                } else {
                    break;
                }
            }
            self.next_pos += 1;
        }
        Token::Number(self.Substring(start_pos, self.next_pos))
    }

    fn LexNCName(&mut self) -> Option<String> {
        let start_pos = self.next_pos;
        if self.next_pos >= self.data.len() {
            return None;
        }
        if CharCat(self.data[self.next_pos]) != XMLCat::kNameStart {
            return None;
        }
        // Keep going until we get a character that's not good for names.
        while self.next_pos < self.data.len() {
            if CharCat(self.data[self.next_pos]) == XMLCat::kNotPartOfName {
                break;
            }
            self.next_pos += 1;
        }
        Some(self.Substring(start_pos, self.next_pos))
    }

    // cpp: xpath_parser.cc Parser::LexQName (for `$` QName). Blink peeks one
    // character past the current one for the `:`.
    fn LexQName(&mut self) -> Option<String> {
        let n1 = self.LexNCName()?;
        self.SkipWS();
        // If the next character is :, what we just got it the prefix, if
        // not, it's the whole thing.
        if self.PeekAheadHelper() != b':' {
            return Some(n1);
        }
        let n2 = self.LexNCName()?;
        Some(format!("{n1}:{n2}"))
    }

    // cpp: xpath_parser.cc Parser::NextTokenInternal.
    fn NextTokenInternal(&mut self) -> Token {
        self.SkipWS();

        if self.next_pos >= self.data.len() {
            return Token::End;
        }

        let code = self.PeekCurHelper();
        match code {
            b'(' | b')' | b'[' | b']' | b'@' | b',' | b'|' => {
                return self.MakeTokenAndAdvance(Token::Char(code), 1);
            }
            b'\'' | b'"' => return self.LexString(),
            b'0'..=b'9' => return self.LexNumber(),
            b'.' => {
                let next = self.PeekAheadHelper();
                if next == b'.' {
                    return self.MakeTokenAndAdvance(Token::DotDot, 2);
                }
                if next.is_ascii_digit() {
                    return self.LexNumber();
                }
                return self.MakeTokenAndAdvance(Token::Char(b'.'), 1);
            }
            b'/' => {
                if self.PeekAheadHelper() == b'/' {
                    return self.MakeTokenAndAdvance(Token::SlashSlash, 2);
                }
                return self.MakeTokenAndAdvance(Token::Char(b'/'), 1);
            }
            b'+' => return self.MakeTokenAndAdvance(Token::Plus, 1),
            b'-' => return self.MakeTokenAndAdvance(Token::Minus, 1),
            b'=' => return self.MakeTokenAndAdvance(Token::EqOp(EqTestOpcode::kOpcodeEqual), 1),
            b'!' => {
                if self.PeekAheadHelper() == b'=' {
                    return self.MakeTokenAndAdvance(Token::EqOp(EqTestOpcode::kOpcodeNotEqual), 2);
                }
                return Token::XPathError;
            }
            b'<' => {
                if self.PeekAheadHelper() == b'=' {
                    return self.MakeTokenAndAdvance(Token::RelOp(EqTestOpcode::kOpcodeLessOrEqual), 2);
                }
                return self.MakeTokenAndAdvance(Token::RelOp(EqTestOpcode::kOpcodeLessThan), 1);
            }
            b'>' => {
                if self.PeekAheadHelper() == b'=' {
                    return self
                        .MakeTokenAndAdvance(Token::RelOp(EqTestOpcode::kOpcodeGreaterOrEqual), 2);
                }
                return self.MakeTokenAndAdvance(Token::RelOp(EqTestOpcode::kOpcodeGreaterThan), 1);
            }
            b'*' => {
                if self.IsBinaryOperatorContext() {
                    return self.MakeTokenAndAdvance(Token::MulOp(NumericOpcode::kOP_Mul), 1);
                }
                self.next_pos += 1;
                return Token::NameTest("*".into());
            }
            b'$' => {
                // $ QName. The DOM XPath API doesn't support any variables
                // (WebFeature::kXPathMissingVariableParsed).
                self.next_pos += 1;
                return match self.LexQName() {
                    Some(name) => Token::VariableReference(name),
                    None => Token::XPathError,
                };
            }
            _ => {}
        }

        let Some(mut name) = self.LexNCName() else {
            return Token::XPathError;
        };

        self.SkipWS();
        // If we're in an operator context, check for any operator names.
        if self.IsBinaryOperatorContext() {
            match name.as_str() {
                "and" => return Token::And,
                "or" => return Token::Or,
                "mod" => return Token::MulOp(NumericOpcode::kOP_Mod),
                "div" => return Token::MulOp(NumericOpcode::kOP_Div),
                _ => {}
            }
        }

        // See whether we are at a :
        if self.PeekCurHelper() == b':' {
            self.next_pos += 1;
            // Any chance it's an axis name?
            if self.PeekCurHelper() == b':' {
                self.next_pos += 1;
                // It might be an axis name.
                if let Some(axis) = AxisNamed(&name) {
                    return Token::AxisName(axis);
                }
                // Ugh, :: is only valid in axis names -> error
                return Token::XPathError;
            }

            // Seems like this is a fully qualified qname, or perhaps the *
            // modified one from NameTest.
            self.SkipWS();
            if self.PeekCurHelper() == b'*' {
                self.next_pos += 1;
                return Token::NameTest(format!("{name}:*"));
            }

            // Make a full qname.
            let Some(n2) = self.LexNCName() else {
                return Token::XPathError;
            };
            name = format!("{name}:{n2}");
        }

        self.SkipWS();
        if self.PeekCurHelper() == b'(' {
            // Note: we don't swallow the ( here!
            // Either node type of function name.
            if IsNodeTypeName(&name) {
                if name == "processing-instruction" {
                    return Token::PI(name);
                }
                return Token::NodeType(name);
            }
            // Must be a function name.
            return Token::FunctionName(name);
        }

        // At this point, it must be NAMETEST.
        Token::NameTest(name)
    }

    // cpp: xpath_parser.cc Parser::NextToken.
    fn NextToken(&mut self) -> Token {
        let token = self.NextTokenInternal();
        self.last_token = Some(token.clone());
        token
    }
}

/// Why the grammar stopped (bison's parse error, with
/// `got_namespace_error_`).
enum ParseFailure {
    Syntax,
    Namespace,
}

type ParseResult<T> = Result<T, ParseFailure>;

/// xpath::Parser over the token stream.
struct Parser<'r> {
    tokens: Vec<Token>,
    position: usize,
    resolver: Option<NamespaceResolver<'r>>,
}

impl Parser<'_> {
    fn Peek(&self) -> &Token {
        self.tokens.get(self.position).unwrap_or(&Token::End)
    }

    fn Advance(&mut self) -> Token {
        let token = self.Peek().clone();
        if self.position < self.tokens.len() {
            self.position += 1;
        }
        token
    }

    fn Expect(&mut self, character: u8) -> ParseResult<()> {
        if *self.Peek() == Token::Char(character) {
            self.position += 1;
            Ok(())
        } else {
            Err(ParseFailure::Syntax)
        }
    }

    // cpp: xpath_parser.cc Parser::ExpandQName: (local name, namespace URI).
    fn ExpandQName(&mut self, q_name: &str) -> Option<(String, Option<String>)> {
        match q_name.find(':') {
            Some(colon) => {
                let resolver = self.resolver.as_mut()?;
                let prefix = &q_name[..colon];
                // V8XPathNSResolver::lookupNamespaceURI; an exception (printed
                // to the console by the verbose TryCatch) or null fails.
                let uri = resolver(prefix)?;
                Some((q_name[colon + 1..].to_owned(), Some(uri)))
            }
            None => Some((q_name.to_owned(), None)),
        }
    }

    // Expr: OrExpr.
    fn Expr(&mut self) -> ParseResult<Expression> {
        self.OrExpr()
    }

    fn OrExpr(&mut self) -> ParseResult<Expression> {
        let mut lhs = self.AndExpr()?;
        while *self.Peek() == Token::Or {
            self.Advance();
            let rhs = self.AndExpr()?;
            lhs = NewLogicalOp(LogicalOpcode::kOP_Or, lhs, rhs);
        }
        Ok(lhs)
    }

    fn AndExpr(&mut self) -> ParseResult<Expression> {
        let mut lhs = self.EqualityExpr()?;
        while *self.Peek() == Token::And {
            self.Advance();
            let rhs = self.EqualityExpr()?;
            lhs = NewLogicalOp(LogicalOpcode::kOP_And, lhs, rhs);
        }
        Ok(lhs)
    }

    fn EqualityExpr(&mut self) -> ParseResult<Expression> {
        let mut lhs = self.RelationalExpr()?;
        while let Token::EqOp(opcode) = *self.Peek() {
            self.Advance();
            let rhs = self.RelationalExpr()?;
            lhs = NewEqTestOp(opcode, lhs, rhs);
        }
        Ok(lhs)
    }

    fn RelationalExpr(&mut self) -> ParseResult<Expression> {
        let mut lhs = self.AdditiveExpr()?;
        while let Token::RelOp(opcode) = *self.Peek() {
            self.Advance();
            let rhs = self.AdditiveExpr()?;
            lhs = NewEqTestOp(opcode, lhs, rhs);
        }
        Ok(lhs)
    }

    fn AdditiveExpr(&mut self) -> ParseResult<Expression> {
        let mut lhs = self.MultiplicativeExpr()?;
        loop {
            let opcode = match self.Peek() {
                Token::Plus => NumericOpcode::kOP_Add,
                Token::Minus => NumericOpcode::kOP_Sub,
                _ => return Ok(lhs),
            };
            self.Advance();
            let rhs = self.MultiplicativeExpr()?;
            lhs = NewNumericOp(opcode, lhs, rhs);
        }
    }

    fn MultiplicativeExpr(&mut self) -> ParseResult<Expression> {
        let mut lhs = self.UnaryExpr()?;
        while let Token::MulOp(opcode) = *self.Peek() {
            self.Advance();
            let rhs = self.UnaryExpr()?;
            lhs = NewNumericOp(opcode, lhs, rhs);
        }
        Ok(lhs)
    }

    fn UnaryExpr(&mut self) -> ParseResult<Expression> {
        if *self.Peek() == Token::Minus {
            self.Advance();
            let operand = self.UnaryExpr()?;
            return Ok(NewNegative(operand));
        }
        self.UnionExpr()
    }

    fn UnionExpr(&mut self) -> ParseResult<Expression> {
        let mut lhs = self.PathExpr()?;
        while *self.Peek() == Token::Char(b'|') {
            self.Advance();
            let rhs = self.PathExpr()?;
            lhs = NewUnion(lhs, rhs);
        }
        Ok(lhs)
    }

    /// Whether `token` can start a Step.
    fn StartsStep(token: &Token) -> bool {
        matches!(
            token,
            Token::NameTest(_)
                | Token::NodeType(_)
                | Token::PI(_)
                | Token::AxisName(_)
                | Token::Char(b'@' | b'.')
                | Token::DotDot
        )
    }

    fn PathExpr(&mut self) -> ParseResult<Expression> {
        let token = self.Peek().clone();
        if Self::StartsStep(&token) || matches!(token, Token::Char(b'/') | Token::SlashSlash) {
            return Ok(self.LocationPath()?.IntoExpression());
        }
        let filter = self.FilterExpr()?;
        match self.Peek() {
            Token::Char(b'/') => {
                self.Advance();
                let mut path = self.RelativeLocationPath()?;
                path.SetAbsolute(true);
                Ok(NewPath(filter, path))
            }
            Token::SlashSlash => {
                self.Advance();
                let mut path = self.RelativeLocationPath()?;
                path.InsertFirstStep(DescendantOrSelf());
                path.SetAbsolute(true);
                Ok(NewPath(filter, path))
            }
            _ => Ok(filter),
        }
    }

    fn LocationPath(&mut self) -> ParseResult<LocationPath> {
        match self.Peek() {
            Token::Char(b'/') => {
                self.Advance();
                let mut path = if Self::StartsStep(self.Peek()) {
                    self.RelativeLocationPath()?
                } else {
                    LocationPath::new()
                };
                path.SetAbsolute(true);
                Ok(path)
            }
            Token::SlashSlash => {
                self.Advance();
                let mut path = self.RelativeLocationPath()?;
                path.InsertFirstStep(DescendantOrSelf());
                path.SetAbsolute(true);
                Ok(path)
            }
            _ => {
                let mut path = self.RelativeLocationPath()?;
                path.SetAbsolute(false);
                Ok(path)
            }
        }
    }

    fn RelativeLocationPath(&mut self) -> ParseResult<LocationPath> {
        let mut path = LocationPath::new();
        let step = self.Step()?;
        path.AppendStep(step);
        loop {
            match self.Peek() {
                Token::Char(b'/') => {
                    self.Advance();
                    let step = self.Step()?;
                    path.AppendStep(step);
                }
                Token::SlashSlash => {
                    self.Advance();
                    path.AppendStep(DescendantOrSelf());
                    let step = self.Step()?;
                    path.AppendStep(step);
                }
                _ => return Ok(path),
            }
        }
    }

    fn Step(&mut self) -> ParseResult<Step> {
        // AbbreviatedStep.
        match self.Peek() {
            Token::Char(b'.') => {
                self.Advance();
                return Ok(Step::new(Axis::kSelfAxis, NodeTest::new(NodeTestKind::kAnyNodeTest), Vec::new()));
            }
            Token::DotDot => {
                self.Advance();
                return Ok(Step::new(Axis::kParentAxis, NodeTest::new(NodeTestKind::kAnyNodeTest), Vec::new()));
            }
            _ => {}
        }
        // AxisSpecifier.
        let axis = match self.Peek().clone() {
            Token::AxisName(axis) => {
                self.Advance();
                axis
            }
            Token::Char(b'@') => {
                self.Advance();
                Axis::kAttributeAxis
            }
            _ => Axis::kChildAxis,
        };
        if let Token::NameTest(name) = self.Peek().clone() {
            self.Advance();
            let predicates = self.OptionalPredicateList()?;
            let Some((local_name, namespace_uri)) = self.ExpandQName(&name) else {
                return Err(ParseFailure::Namespace);
            };
            return Ok(Step::new(
                axis,
                NodeTest::WithName(NodeTestKind::kNameTest, local_name, namespace_uri),
                predicates,
            ));
        }
        let node_test = self.NodeTest()?;
        let predicates = self.OptionalPredicateList()?;
        Ok(Step::new(axis, node_test, predicates))
    }

    fn NodeTest(&mut self) -> ParseResult<NodeTest> {
        match self.Advance() {
            Token::NodeType(name) => {
                self.Expect(b'(')?;
                self.Expect(b')')?;
                Ok(NodeTest::new(match name.as_str() {
                    "node" => NodeTestKind::kAnyNodeTest,
                    "text" => NodeTestKind::kTextNodeTest,
                    _ => NodeTestKind::kCommentNodeTest,
                }))
            }
            Token::PI(_) => {
                self.Expect(b'(')?;
                if let Token::Literal(literal) = self.Peek().clone() {
                    self.Advance();
                    self.Expect(b')')?;
                    return Ok(NodeTest::WithData(
                        NodeTestKind::kProcessingInstructionNodeTest,
                        StripWhiteSpace(&literal),
                    ));
                }
                self.Expect(b')')?;
                Ok(NodeTest::new(NodeTestKind::kProcessingInstructionNodeTest))
            }
            _ => Err(ParseFailure::Syntax),
        }
    }

    fn OptionalPredicateList(&mut self) -> ParseResult<Vec<Predicate>> {
        let mut predicates = Vec::new();
        while *self.Peek() == Token::Char(b'[') {
            self.Advance();
            let expr = self.Expr()?;
            self.Expect(b']')?;
            predicates.push(Predicate::new(expr));
        }
        Ok(predicates)
    }

    fn FilterExpr(&mut self) -> ParseResult<Expression> {
        let primary = self.PrimaryExpr()?;
        if *self.Peek() == Token::Char(b'[') {
            let predicates = self.OptionalPredicateList()?;
            return Ok(NewFilter(primary, predicates));
        }
        Ok(primary)
    }

    fn PrimaryExpr(&mut self) -> ParseResult<Expression> {
        match self.Advance() {
            Token::VariableReference(name) => {
                Ok(Expression::new(ExpressionKind::VariableReference(name)))
            }
            Token::Char(b'(') => {
                let expr = self.Expr()?;
                self.Expect(b')')?;
                Ok(expr)
            }
            Token::Literal(value) => Ok(NewStringExpression(value)),
            Token::Number(number) => {
                let units: Vec<u16> = number.encode_utf16().collect();
                Ok(NewNumber(StringToDoubleUtf16(&units, &ChromiumDoubleConversion).unwrap_or(0.0)))
            }
            Token::FunctionName(name) => {
                self.Expect(b'(')?;
                if *self.Peek() == Token::Char(b')') {
                    self.Advance();
                    return CreateFunction(&name, None).ok_or(ParseFailure::Syntax);
                }
                let mut arguments = vec![self.Expr()?];
                while *self.Peek() == Token::Char(b',') {
                    self.Advance();
                    arguments.push(self.Expr()?);
                }
                self.Expect(b')')?;
                CreateFunction(&name, Some(arguments)).ok_or(ParseFailure::Syntax)
            }
            _ => Err(ParseFailure::Syntax),
        }
    }
}

/// DescendantOrSelf: `//`.
fn DescendantOrSelf() -> Step {
    Step::new(
        Axis::kDescendantOrSelfAxis,
        NodeTest::new(NodeTestKind::kAnyNodeTest),
        Vec::new(),
    )
}

// cpp: xpath_parser.cc Parser::ParseStatement.
pub fn ParseStatement(
    statement: &str,
    resolver: Option<NamespaceResolver<'_>>,
) -> Result<Expression, XPathException> {
    let mut lexer = Lexer {
        data: statement.encode_utf16().collect(),
        next_pos: 0,
        last_token: None,
    };
    let mut tokens = Vec::new();
    loop {
        let token = lexer.NextToken();
        let last = matches!(token, Token::End | Token::XPathError);
        tokens.push(token);
        if last {
            break;
        }
    }
    let mut parser = Parser {
        tokens,
        position: 0,
        resolver,
    };
    let parsed = parser.Expr().and_then(|expression| {
        if *parser.Peek() == Token::End {
            Ok(expression)
        } else {
            Err(ParseFailure::Syntax)
        }
    });
    parsed.map_err(|failure| match failure {
        ParseFailure::Namespace => XPathException::new(
            XPathExceptionCode::kNamespaceError,
            format!("The string '{statement}' contains unresolvable namespaces."),
        ),
        ParseFailure::Syntax => XPathException::new(
            XPathExceptionCode::kSyntaxError,
            format!("The string '{statement}' is not a valid XPath expression."),
        ),
    })
}
