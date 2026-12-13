//! The CSS half of DOMMatrixReadOnly::SetMatrixValueFromString
//! (dom_matrix_read_only.cc:456-506): CSSParser::ParseSingleValue(kTransform)
//! in a strict context, TransformBuilder::IsResolvableAtParseTime
//! (transform_builder.cc:105-125), TransformBuilder::CreateTransformOperations
//! (transform_builder.cc CreateTransformOperation) with a
//! CSSToLengthConversionData without an element (zoom 1), and
//! TransformOperations::Apply / Has3DOperation.
//!
//! Rechrom gap: Style's <transform-list> consumer
//! (style_parser `property_parser::transform_parser`, a translation of
//! css_parsing_utils.cc:9446-9608) is internal to the Style engine, which
//! an area may reach only through its doors. Until Style exposes a single
//! value parse of `transform`, this module consumes the same grammar from
//! literal tokens: every transform function with comma-separated literal
//! arguments (numbers, percentages for scale, lengths in absolute or
//! relative units, angles in deg / rad / grad / turn, unitless zero for
//! lengths and angles), `none`, and comments. Math functions (calc(),
//! min(), ...) and escapes in identifiers are not consumed: such a value
//! is a parse failure (SyntaxError) here where Chromium may accept it.

/// Why a string is not a usable transform list.
#[derive(Debug, PartialEq)]
pub enum Failure {
    /// Not a <transform-list> (or a CSS-wide keyword): "Failed to parse".
    Parse,
    /// A percentage or a relative length (CSSPrimitiveValue::IsRelativeUnit):
    /// "Values must be resolvable at parse time".
    Unresolvable,
}

/// A length argument: its value in CSS pixels when absolute.
#[derive(Clone, Copy, Debug)]
pub struct Length {
    px: f64,
    relative: bool,
}

/// TransformOperation::OperationType of a rotation
/// (rotate_transform_operation.h:67-73: kRotate applies Rotate(angle), the
/// others RotateAbout(axis, angle)).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RotateType {
    Rotate,
    RotateX,
    RotateY,
    RotateZ,
    Rotate3D,
}

/// One TransformOperation of the list (platform/transforms).
#[derive(Clone, Debug)]
pub enum Operation {
    Scale { x: f64, y: f64, z: f64, three_d: bool },
    Translate { x: Length, y: Length, z: Length, three_d: bool },
    Rotate { x: f64, y: f64, z: f64, angle: f64, kind: RotateType },
    Skew { x: f64, y: f64 },
    Matrix([f64; 6]),
    Matrix3D([f64; 16]),
    /// `None` is `perspective(none)`.
    Perspective(Option<Length>),
}

impl Operation {
    /// TransformOperation::Is3DOperation (transform_operation.h:108-115).
    fn Is3D(&self) -> bool {
        match self {
            Self::Scale { three_d, .. } | Self::Translate { three_d, .. } => *three_d,
            Self::Rotate { kind, .. } => {
                matches!(kind, RotateType::RotateX | RotateType::RotateY | RotateType::Rotate3D)
            }
            Self::Matrix3D(_) | Self::Perspective(_) => true,
            Self::Skew { .. } | Self::Matrix(_) => false,
        }
    }

    fn Lengths(&self) -> Vec<Length> {
        match self {
            Self::Translate { x, y, z, .. } => vec![*x, *y, *z],
            Self::Perspective(Some(length)) => vec![*length],
            _ => Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Whitespace,
    /// ASCII-lowercased.
    Ident(String),
    /// A function token's ASCII-lowercased name.
    Function(String),
    Number(f64),
    Percentage(f64),
    /// The value and its ASCII-lowercased unit.
    Dimension(f64, String),
    Comma,
    CloseParen,
    Other,
}

fn IsNameStart(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || !c.is_ascii()
}
fn IsName(c: char) -> bool {
    IsNameStart(c) || c.is_ascii_digit() || c == '-'
}

/// Whether an identifier starts at `i` (css-syntax-3 4.3.9).
fn StartsIdentifier(chars: &[char], i: usize) -> bool {
    match chars.get(i) {
        Some('-') => chars
            .get(i + 1)
            .is_some_and(|&c| IsNameStart(c) || c == '-'),
        Some(&c) => IsNameStart(c),
        None => false,
    }
}

/// Whether a number starts at `i` (css-syntax-3 4.3.10).
fn StartsNumber(chars: &[char], i: usize) -> bool {
    let digit = |j: usize| chars.get(j).is_some_and(|c| c.is_ascii_digit());
    match chars.get(i) {
        Some('+') | Some('-') => digit(i + 1) || (chars.get(i + 1) == Some(&'.') && digit(i + 2)),
        Some('.') => digit(i + 1),
        Some(c) => c.is_ascii_digit(),
        None => false,
    }
}

/// The tokens of `text` (css-syntax-3 4.3, the subset a <transform-list>
/// uses); `None` for an escape.
fn Tokenize(text: &str) -> Option<Vec<Token>> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // Comments.
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            continue;
        }
        if matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}') {
            while i < chars.len() && matches!(chars[i], ' ' | '\t' | '\n' | '\r' | '\u{c}') {
                i += 1;
            }
            tokens.push(Token::Whitespace);
            continue;
        }
        if c == '\\' {
            return None;
        }
        if StartsNumber(&chars, i) {
            let start = i;
            if matches!(chars[i], '+' | '-') {
                i += 1;
            }
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            if chars.get(i) == Some(&'.') && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if matches!(chars.get(i), Some('e') | Some('E')) {
                let sign = matches!(chars.get(i + 1), Some('+') | Some('-'));
                let first = if sign { i + 2 } else { i + 1 };
                if chars.get(first).is_some_and(|c| c.is_ascii_digit()) {
                    i = first;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let literal: String = chars[start..i].iter().collect();
            let value = literal.parse::<f64>().ok()?;
            if chars.get(i) == Some(&'%') {
                i += 1;
                tokens.push(Token::Percentage(value));
            } else if StartsIdentifier(&chars, i) {
                let unit_start = i;
                while i < chars.len() && IsName(chars[i]) {
                    i += 1;
                }
                if chars.get(i) == Some(&'\\') {
                    return None;
                }
                let unit: String = chars[unit_start..i].iter().collect();
                tokens.push(Token::Dimension(value, unit.to_ascii_lowercase()));
            } else {
                tokens.push(Token::Number(value));
            }
            continue;
        }
        if StartsIdentifier(&chars, i) {
            let start = i;
            while i < chars.len() && IsName(chars[i]) {
                i += 1;
            }
            if chars.get(i) == Some(&'\\') {
                return None;
            }
            let name: String = chars[start..i].iter().collect::<String>().to_ascii_lowercase();
            if chars.get(i) == Some(&'(') {
                i += 1;
                tokens.push(Token::Function(name));
            } else {
                tokens.push(Token::Ident(name));
            }
            continue;
        }
        tokens.push(match c {
            ',' => Token::Comma,
            ')' => Token::CloseParen,
            _ => Token::Other,
        });
        i += 1;
    }
    Some(tokens)
}

/// A function argument's grammar (transform_parser.rs `Argument`).
#[derive(Clone, Copy)]
enum Argument {
    Number,
    NumberOrPercent,
    /// An angle; unitless zero allowed.
    Angle,
    /// A length; `percent` admits a percentage, `nonnegative` rejects < 0.
    Length { percent: bool, nonnegative: bool },
}

#[derive(Clone, Copy, Debug)]
enum Value {
    Number(f64),
    /// Degrees (CSSPrimitiveValue::ComputeDegrees).
    Angle(f64),
    Length(Length),
}

impl Value {
    fn AsNumber(self) -> f64 {
        match self {
            Self::Number(value) | Self::Angle(value) => value,
            Self::Length(length) => length.px,
        }
    }
    fn AsLength(self) -> Length {
        match self {
            Self::Length(length) => length,
            other => Length {
                px: other.AsNumber(),
                relative: false,
            },
        }
    }
}

/// CSSPrimitiveValue::ComputeLength of an absolute unit in CSS pixels
/// (css_primitive_value.cc ConversionToCanonicalUnitsScaleFactor); `Some`
/// with `relative` for a font-, viewport- or container-relative unit
/// (CSSPrimitiveValue::IsRelativeUnit); `None` for an unknown unit.
fn LengthOf(value: f64, unit: &str) -> Option<Length> {
    let absolute = |scale: f64| {
        Some(Length {
            px: value * scale,
            relative: false,
        })
    };
    match unit {
        "px" => absolute(1.0),
        "cm" => absolute(96.0 / 2.54),
        "mm" => absolute(96.0 / 25.4),
        "q" => absolute(96.0 / 101.6),
        "in" => absolute(96.0),
        "pt" => absolute(96.0 / 72.0),
        "pc" => absolute(16.0),
        "em" | "rem" | "ex" | "rex" | "cap" | "rcap" | "ch" | "rch" | "ic" | "ric" | "lh"
        | "rlh" | "vw" | "vh" | "vi" | "vb" | "vmin" | "vmax" | "svw" | "svh" | "svi" | "svb"
        | "svmin" | "svmax" | "lvw" | "lvh" | "lvi" | "lvb" | "lvmin" | "lvmax" | "dvw"
        | "dvh" | "dvi" | "dvb" | "dvmin" | "dvmax" | "cqw" | "cqh" | "cqi" | "cqb" | "cqmin"
        | "cqmax" => Some(Length {
            px: 0.0,
            relative: true,
        }),
        _ => None,
    }
}

/// CSSPrimitiveValue::ComputeDegrees of an angle unit.
fn DegreesOf(value: f64, unit: &str) -> Option<f64> {
    Some(match unit {
        "deg" => value,
        "rad" => value.to_degrees(),
        "grad" => value * 360.0 / 400.0,
        "turn" => value * 360.0,
        _ => return None,
    })
}

struct Stream {
    tokens: Vec<Token>,
    position: usize,
}

impl Stream {
    fn Peek(&self) -> Option<&Token> {
        self.tokens.get(self.position)
    }
    fn Next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.position).cloned();
        self.position += 1;
        token
    }
    fn SkipWhitespace(&mut self) {
        while self.Peek() == Some(&Token::Whitespace) {
            self.position += 1;
        }
    }
    fn AtEnd(&self) -> bool {
        self.position >= self.tokens.len()
    }
}

/// ConsumeArgument (transform_parser.rs:25-91) for literal tokens.
fn ConsumeArgument(stream: &mut Stream, argument: Argument) -> Result<Value, Failure> {
    let token = stream.Next().ok_or(Failure::Parse)?;
    let value = match (argument, token) {
        (Argument::Number, Token::Number(value)) => Value::Number(value),
        (Argument::NumberOrPercent, Token::Number(value)) => Value::Number(value),
        (Argument::NumberOrPercent, Token::Percentage(value)) => Value::Number(value / 100.0),
        (Argument::Angle, Token::Number(value)) if value == 0.0 => Value::Angle(0.0),
        (Argument::Angle, Token::Dimension(value, unit)) => {
            Value::Angle(DegreesOf(value, &unit).ok_or(Failure::Parse)?)
        }
        (Argument::Length { nonnegative, .. }, Token::Number(value)) if value == 0.0 => {
            let _ = nonnegative;
            Value::Length(Length {
                px: 0.0,
                relative: false,
            })
        }
        (Argument::Length { nonnegative, .. }, Token::Dimension(value, unit)) => {
            if nonnegative && value < 0.0 {
                return Err(Failure::Parse);
            }
            Value::Length(LengthOf(value, &unit).ok_or(Failure::Parse)?)
        }
        (Argument::Length { percent: true, nonnegative }, Token::Percentage(value)) => {
            if nonnegative && value < 0.0 {
                return Err(Failure::Parse);
            }
            Value::Length(Length {
                px: 0.0,
                relative: true,
            })
        }
        _ => return Err(Failure::Parse),
    };
    stream.SkipWhitespace();
    Ok(value)
}

/// ConsumeTransformFunction (transform_parser.rs:176-247,
/// css_parsing_utils.cc:9446-9608) after the function token `name`, then
/// CreateTransformOperation (transform_builder.cc) of its arguments.
fn ConsumeTransformFunction(stream: &mut Stream, name: &str) -> Result<Operation, Failure> {
    use Argument::{Angle, Number, NumberOrPercent};
    let translate = Argument::Length { percent: true, nonnegative: false };
    let (arguments, optional): (Vec<Argument>, bool) = match name {
        "rotate" | "rotatex" | "rotatey" | "rotatez" | "skewx" | "skewy" => (vec![Angle], false),
        "skew" => (vec![Angle, Angle], true),
        "scalex" | "scaley" | "scalez" => (vec![NumberOrPercent], false),
        "scale" => (vec![NumberOrPercent; 2], true),
        "scale3d" => (vec![NumberOrPercent; 3], false),
        "translatex" | "translatey" => (vec![translate], false),
        "translate" => (vec![translate; 2], true),
        "translatez" => (vec![Argument::Length { percent: false, nonnegative: false }], false),
        "translate3d" => (
            vec![translate, translate, Argument::Length { percent: false, nonnegative: false }],
            false,
        ),
        "rotate3d" => (vec![Number, Number, Number, Angle], false),
        "matrix" => (vec![Number; 6], false),
        "matrix3d" => (vec![Number; 16], false),
        "perspective" => (vec![], false),
        _ => return Err(Failure::Parse),
    };
    stream.SkipWhitespace();
    if stream.AtEnd() || stream.Peek() == Some(&Token::CloseParen) {
        return Err(Failure::Parse);
    }
    let mut values = Vec::new();
    let mut perspective_none = false;
    if name == "perspective" {
        // ConsumePerspective (transform_parser.rs:135-174) in a strict
        // context: `none` or a non-negative length.
        if stream.Peek() == Some(&Token::Ident("none".into())) {
            stream.Next();
            stream.SkipWhitespace();
            perspective_none = true;
        } else {
            values.push(ConsumeArgument(stream, Argument::Length { percent: false, nonnegative: true })?);
        }
    } else {
        for (index, argument) in arguments.iter().enumerate() {
            if index > 0 {
                if stream.Peek() != Some(&Token::Comma) {
                    if optional {
                        break;
                    }
                    return Err(Failure::Parse);
                }
                stream.Next();
                stream.SkipWhitespace();
            }
            values.push(ConsumeArgument(stream, *argument)?);
        }
    }
    if stream.Next() != Some(Token::CloseParen) {
        return Err(Failure::Parse);
    }
    let number = |index: usize| values[index].AsNumber();
    let zero = Length {
        px: 0.0,
        relative: false,
    };
    // transform_builder.cc CreateTransformOperation.
    Ok(match name {
        "scale" | "scalex" | "scaley" => {
            let (x, y) = match name {
                "scaley" => (1.0, number(0)),
                "scalex" => (number(0), 1.0),
                _ => (number(0), if values.len() > 1 { number(1) } else { number(0) }),
            };
            Operation::Scale { x, y, z: 1.0, three_d: false }
        }
        "scalez" => Operation::Scale { x: 1.0, y: 1.0, z: number(0), three_d: true },
        "scale3d" => Operation::Scale { x: number(0), y: number(1), z: number(2), three_d: true },
        "translate" | "translatex" | "translatey" => {
            let (x, y) = match name {
                "translatey" => (zero, values[0].AsLength()),
                "translatex" => (values[0].AsLength(), zero),
                _ => (
                    values[0].AsLength(),
                    if values.len() > 1 { values[1].AsLength() } else { zero },
                ),
            };
            Operation::Translate { x, y, z: zero, three_d: false }
        }
        "translatez" => Operation::Translate { x: zero, y: zero, z: values[0].AsLength(), three_d: true },
        "translate3d" => Operation::Translate {
            x: values[0].AsLength(),
            y: values[1].AsLength(),
            z: values[2].AsLength(),
            three_d: true,
        },
        "rotate" => Operation::Rotate { x: 0.0, y: 0.0, z: 1.0, angle: number(0), kind: RotateType::Rotate },
        "rotatex" => Operation::Rotate { x: 1.0, y: 0.0, z: 0.0, angle: number(0), kind: RotateType::RotateX },
        "rotatey" => Operation::Rotate { x: 0.0, y: 1.0, z: 0.0, angle: number(0), kind: RotateType::RotateY },
        "rotatez" => Operation::Rotate { x: 0.0, y: 0.0, z: 1.0, angle: number(0), kind: RotateType::RotateZ },
        "rotate3d" => Operation::Rotate {
            x: number(0),
            y: number(1),
            z: number(2),
            angle: number(3),
            kind: RotateType::Rotate3D,
        },
        "skew" => Operation::Skew {
            x: number(0),
            y: if values.len() > 1 { number(1) } else { 0.0 },
        },
        "skewx" => Operation::Skew { x: number(0), y: 0.0 },
        "skewy" => Operation::Skew { x: 0.0, y: number(0) },
        "matrix" => {
            let mut m = [0.0; 6];
            for (index, slot) in m.iter_mut().enumerate() {
                *slot = number(index);
            }
            Operation::Matrix(m)
        }
        "matrix3d" => {
            let mut m = [0.0; 16];
            for (index, slot) in m.iter_mut().enumerate() {
                *slot = number(index);
            }
            Operation::Matrix3D(m)
        }
        // "perspective"
        _ => Operation::Perspective(if perspective_none { None } else { Some(values[0].AsLength()) }),
    })
}

/// The transform list of `text`: `Ok(None)` for `none`, the operations
/// otherwise (dom_matrix_read_only.cc:465-488).
pub fn Parse(text: &str) -> Result<Option<Vec<Operation>>, Failure> {
    let tokens = Tokenize(text).ok_or(Failure::Parse)?;
    let mut stream = Stream { tokens, position: 0 };
    stream.SkipWhitespace();
    if let Some(Token::Ident(name)) = stream.Peek() {
        // `none`; a CSS-wide keyword (IsCSSWideKeyword) or any other
        // identifier fails.
        let none = name == "none";
        stream.Next();
        stream.SkipWhitespace();
        return if none && stream.AtEnd() { Ok(None) } else { Err(Failure::Parse) };
    }
    let mut operations = Vec::new();
    loop {
        stream.SkipWhitespace();
        if stream.AtEnd() {
            break;
        }
        let Some(Token::Function(name)) = stream.Next() else {
            return Err(Failure::Parse);
        };
        operations.push(ConsumeTransformFunction(&mut stream, &name)?);
    }
    if operations.is_empty() {
        return Err(Failure::Parse);
    }
    // TransformBuilder::IsResolvableAtParseTime (transform_builder.cc:105-125).
    if operations
        .iter()
        .flat_map(Operation::Lengths)
        .any(|length| length.relative)
    {
        return Err(Failure::Unresolvable);
    }
    Ok(Some(operations))
}

/// TransformOperations::Apply(gfx::SizeF(0, 0), matrix) of `operations`
/// onto `matrix` (each operation's Apply in order); returns
/// TransformOperations::Has3DOperation.
pub fn Apply(operations: &[Operation], matrix: &mut gfx::Transform) -> bool {
    for operation in operations {
        match *operation {
            // scale_transform_operation.h:47-49.
            Operation::Scale { x, y, z, .. } => matrix.Scale3d(x as f32, y as f32, z as f32),
            // translate_transform_operation.h:68-71.
            Operation::Translate { x, y, z, .. } => {
                matrix.Translate3d(x.px as f32, y.px as f32, z.px as f32)
            }
            // rotate_transform_operation.h:67-73 (the axis is a
            // gfx::Vector3dF).
            Operation::Rotate { x, y, z, angle, kind } => {
                if kind == RotateType::Rotate {
                    matrix.Rotate(angle);
                } else {
                    matrix.RotateAbout(
                        f64::from(x as f32),
                        f64::from(y as f32),
                        f64::from(z as f32),
                        angle,
                    );
                }
            }
            // skew_transform_operation.h:55-57.
            Operation::Skew { x, y } => matrix.Skew(x, y),
            // matrix_transform_operation.h:63-65.
            Operation::Matrix(m) => {
                matrix.PreConcat(&gfx::Transform::Affine(m[0], m[1], m[2], m[3], m[4], m[5]))
            }
            // matrix_3d_transform_operation.h:66-68.
            Operation::Matrix3D(m) => matrix.PreConcat(&gfx::Transform::ColMajor(&m)),
            // perspective_transform_operation.h:44-47, 70-74: UsedPerspective
            // is at least 1; `none` applies nothing.
            Operation::Perspective(p) => {
                if let Some(p) = p.map(|length| length.px) {
                    matrix.ApplyPerspectiveDepth(p.max(1.0));
                }
            }
        }
    }
    operations.iter().any(Operation::Is3D)
}
