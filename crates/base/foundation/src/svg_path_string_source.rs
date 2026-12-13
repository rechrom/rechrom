//! Blink's SVG path data string source (core/svg/svg_path_string_source.cc,
//! the number grammar of core/svg/svg_parser_utilities.cc) and
//! svg_path_parser::ParsePath (core/svg/svg_path_parser.h:36-46), feeding
//! the shared SVGPathBuilder (`svg_path_byte_stream::NativeSvgPathBuilder`)
//! that emits into an injected path sink. `BuildPathFromString` is
//! core/svg/svg_path_utilities.cc:35-44 over that sink: Path2D's string
//! constructor reaches it with its PathBuilder.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15. Path data is ASCII
//! (every character the grammar accepts is), so the 8-bit and 16-bit spans
//! of the source are one byte span here: a non-ASCII byte is neither a
//! space, a digit nor a command letter, exactly as its UTF-16 unit is not.
#![allow(non_snake_case)]

use crate::svg_path_byte_stream::{
    NativePathSink, NativeSvgPathBuilder, SvgPathCommand, SvgPathSegmentData,
};
use gfx::PointF;

/// IsHTMLSpace (wtf/text/ascii_ctype.h): space, \t, \n, \r, \f.
fn IsHTMLSpace(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// SkipOptionalSVGSpaces (svg_parser_utilities.h:47-62).
fn SkipOptionalSVGSpaces(span: &mut &[u8]) -> bool {
    let mut position = 0;
    while position < span.len() && IsHTMLSpace(span[position]) {
        position += 1;
    }
    *span = &span[position..];
    !span.is_empty()
}

/// SkipOptionalSVGSpacesOrDelimiter (svg_parser_utilities.h:64-94) with
/// the default ',' delimiter.
fn SkipOptionalSVGSpacesOrDelimiter(span: &mut &[u8]) -> bool {
    if !span.is_empty() && !IsHTMLSpace(span[0]) && span[0] != b',' {
        return true;
    }
    if SkipOptionalSVGSpaces(span) && span[0] == b',' {
        *span = &span[1..];
        SkipOptionalSVGSpaces(span);
    }
    !span.is_empty()
}

/// IsValidRange (svg_parser_utilities.cc:33-37).
fn IsValidRange(x: f32) -> bool {
    x >= -f32::MAX && x <= f32::MAX
}

/// GenericParseNumber<CharType, float> (svg_parser_utilities.cc:42-175)
/// with ParseNumber's default kAllowLeadingAndTrailingWhitespace.
fn ParseNumber(result_span: &mut &[u8], number: &mut f32) -> bool {
    SkipOptionalSVGSpaces(result_span);

    let mut span: &[u8] = *result_span;
    // read the sign
    let mut sign = 1.0_f32;
    if !span.is_empty() && span[0] == b'+' {
        span = &span[1..];
    } else if !span.is_empty() && span[0] == b'-' {
        span = &span[1..];
        sign = -1.0;
    }

    if span.is_empty() || (!span[0].is_ascii_digit() && span[0] != b'.') {
        // The first character of a number must be one of [0-9+-.]
        return false;
    }

    // read the integer part, build right-to-left
    let mut digits_count = 0;
    while digits_count < span.len() && span[digits_count].is_ascii_digit() {
        digits_count += 1;
    }

    let mut integer = 0.0_f32;
    if digits_count != 0 {
        let mut multiplier = 1.0_f32;
        let mut index = digits_count;
        while index > 0 {
            integer += multiplier * (span[index - 1] - b'0') as f32;
            multiplier *= 10.0;
            index -= 1;
        }
        // Bail out early if this overflows.
        if !IsValidRange(integer) {
            return false;
        }
        span = &span[digits_count..];
    }

    let mut decimal = 0.0_f32;
    if !span.is_empty() && span[0] == b'.' {
        // read the decimals
        span = &span[1..];

        // There must be a least one digit following the .
        if span.is_empty() || !span[0].is_ascii_digit() {
            return false;
        }

        let mut frac = 1.0_f32;
        let mut decimal_count = 0;
        while decimal_count < span.len() && span[decimal_count].is_ascii_digit() {
            frac *= 0.1_f32;
            decimal += (span[decimal_count] - b'0') as f32 * frac;
            decimal_count += 1;
        }
        span = &span[decimal_count..];
        digits_count += decimal_count;
    }

    // When we get here we should have consumed either a digit for the
    // integer part or a fractional part (with at least one digit after the
    // '.'.)
    debug_assert_ne!(digits_count, 0);

    *number = integer + decimal;
    *number *= sign;

    // read the exponent part
    if span.len() > 1 && (span[0] == b'e' || span[0] == b'E') && (span[1] != b'x' && span[1] != b'm') {
        span = &span[1..];

        // read the sign of the exponent
        let mut exponent_is_negative = false;
        if span[0] == b'+' {
            span = &span[1..];
        } else if span[0] == b'-' {
            span = &span[1..];
            exponent_is_negative = true;
        }

        // There must be an exponent
        if span.is_empty() || !span[0].is_ascii_digit() {
            return false;
        }

        let mut exponent = 0.0_f32;
        let mut exponent_count = 0;
        while exponent_count < span.len() && span[exponent_count].is_ascii_digit() {
            exponent *= 10.0;
            exponent += (span[exponent_count] - b'0') as f32;
            exponent_count += 1;
        }

        if exponent_is_negative {
            exponent = -exponent;
        }
        // Fail if the exponent is greater than the largest positive power
        // of ten (that would yield a representable float.)
        // std::numeric_limits<float>::max_exponent10 is 38.
        if exponent > f32::MAX_10_EXP as f32 {
            return false;
        }
        // If the exponent is smaller than smallest negative power of 10
        // (that would yield a representable float), then rely on the
        // pow()+rounding to produce a reasonable result (likely zero.)
        if exponent != 0.0 {
            *number *= 10.0_f64.powf(exponent as f64) as f32;
        }

        span = &span[exponent_count..];
    }

    // Don't return Infinity() or NaN().
    if !IsValidRange(*number) {
        return false;
    }

    // A valid number has been parsed. Commit cursor.
    *result_span = span;

    SkipOptionalSVGSpacesOrDelimiter(result_span);

    true
}

/// ParseArcFlag (svg_path_string_source.cc:32-53): "0" or "1", which may
/// be followed directly by the next value.
fn ParseArcFlag(span: &mut &[u8]) -> Option<bool> {
    let flag_char = *span.first()?;
    let flag = match flag_char {
        b'0' => false,
        b'1' => true,
        _ => return None,
    };
    *span = &span[1..];
    SkipOptionalSVGSpacesOrDelimiter(span);
    Some(flag)
}

/// IsNumberStart (svg_path_string_source.cc:55-58).
fn IsNumberStart(lookahead: u8) -> bool {
    lookahead.is_ascii_digit() || lookahead == b'+' || lookahead == b'-' || lookahead == b'.'
}

/// MapLetterToSegmentType (core/svg/svg_path_data.h): `None` is
/// kPathSegUnknown.
fn MapLetterToSegmentType(lookahead: u8) -> Option<SvgPathCommand> {
    use SvgPathCommand::*;
    Some(match lookahead {
        b'Z' | b'z' => Close,
        b'M' => MoveAbs,
        b'm' => MoveRel,
        b'L' => LineAbs,
        b'l' => LineRel,
        b'C' => CubicAbs,
        b'c' => CubicRel,
        b'Q' => QuadAbs,
        b'q' => QuadRel,
        b'A' => ArcAbs,
        b'a' => ArcRel,
        b'H' => HLineAbs,
        b'h' => HLineRel,
        b'V' => VLineAbs,
        b'v' => VLineRel,
        b'S' => SmoothCubicAbs,
        b's' => SmoothCubicRel,
        b'T' => SmoothQuadAbs,
        b't' => SmoothQuadRel,
        _ => return None,
    })
}

/// MaybeImplicitCommand (svg_path_string_source.cc:60-80).
fn MaybeImplicitCommand(lookahead: u8, previous_command: SvgPathCommand) -> Option<SvgPathCommand> {
    // Check if the current lookahead may start a number - in which case it
    // could be the start of an implicit command. The 'close' command does
    // not have any parameters though and hence can't have an implicit
    // 'continuation'.
    if !IsNumberStart(lookahead) || previous_command == SvgPathCommand::Close {
        return None;
    }
    // Implicit continuations of moveto command translate to linetos.
    Some(match previous_command {
        SvgPathCommand::MoveAbs => SvgPathCommand::LineAbs,
        SvgPathCommand::MoveRel => SvgPathCommand::LineRel,
        other => other,
    })
}

/// SVGPathStringSource (svg_path_string_source.h/.cc): the segments of an
/// SVG path data string; stops at the first error (its SVGParsingError is
/// not reported: BuildPathFromString ignores it).
pub struct SVGPathStringSource<'a> {
    remaining: &'a [u8],
    /// `None` is kPathSegUnknown.
    previous_command: Option<SvgPathCommand>,
    error: bool,
}

impl<'a> SVGPathStringSource<'a> {
    /// svg_path_string_source.cc:84-96.
    pub fn new(source: &'a str) -> Self {
        let mut this = Self {
            remaining: source.as_bytes(),
            previous_command: None,
            error: false,
        };
        this.EatWhitespace();
        this
    }

    /// HasMoreData (svg_path_string_source.h).
    pub fn HasMoreData(&self) -> bool {
        !self.remaining.is_empty()
    }

    fn EatWhitespace(&mut self) {
        SkipOptionalSVGSpaces(&mut self.remaining);
    }

    /// SetErrorMark (svg_path_string_source.cc:106-113): the first error
    /// wins.
    fn SetErrorMark(&mut self) {
        self.error = true;
    }

    /// svg_path_string_source.cc:115-123.
    fn ParseNumberWithError(&mut self) -> f32 {
        let mut number_value = 0.0;
        if !ParseNumber(&mut self.remaining, &mut number_value) {
            self.SetErrorMark();
        }
        number_value
    }

    /// svg_path_string_source.cc:125-134.
    fn ParseArcFlagWithError(&mut self) -> bool {
        match ParseArcFlag(&mut self.remaining) {
            Some(flag) => flag,
            None => {
                self.SetErrorMark();
                false
            }
        }
    }

    /// ParseSegment (svg_path_string_source.cc:136-230): `None` is a
    /// segment whose command is kPathSegUnknown (an error).
    pub fn ParseSegment(&mut self) -> Option<SvgPathSegmentData> {
        debug_assert!(self.HasMoreData());
        let lookahead = self.remaining[0];
        let mut command = MapLetterToSegmentType(lookahead);
        let previous_command = self.previous_command;
        match previous_command {
            None => {
                // First command has to be a moveto.
                if !matches!(command, Some(SvgPathCommand::MoveRel | SvgPathCommand::MoveAbs)) {
                    self.SetErrorMark();
                    return None;
                }
                // Consume command letter.
                self.remaining = &self.remaining[1..];
            }
            Some(previous) if command.is_none() => {
                // Possibly an implicit command.
                command = MaybeImplicitCommand(lookahead, previous);
                if command.is_none() {
                    self.SetErrorMark();
                    return None;
                }
            }
            Some(_) => {
                // Valid explicit command.
                self.remaining = &self.remaining[1..];
            }
        }
        let command = command.expect("a moveto, explicit or implicit command");
        self.previous_command = Some(command);
        let mut segment = SvgPathSegmentData::new(command);

        use SvgPathCommand::*;
        match command {
            CubicRel | CubicAbs | SmoothCubicRel | SmoothCubicAbs => {
                if matches!(command, CubicRel | CubicAbs) {
                    let x = self.ParseNumberWithError();
                    let y = self.ParseNumberWithError();
                    segment.point1 = PointF::new(x, y);
                }
                let x = self.ParseNumberWithError();
                let y = self.ParseNumberWithError();
                segment.point2 = PointF::new(x, y);
                let x = self.ParseNumberWithError();
                let y = self.ParseNumberWithError();
                segment.target = PointF::new(x, y);
            }
            MoveRel | MoveAbs | LineRel | LineAbs | SmoothQuadRel | SmoothQuadAbs => {
                let x = self.ParseNumberWithError();
                let y = self.ParseNumberWithError();
                segment.target = PointF::new(x, y);
            }
            HLineRel | HLineAbs => {
                let x = self.ParseNumberWithError();
                segment.target = PointF::new(x, 0.0);
            }
            VLineRel | VLineAbs => {
                let y = self.ParseNumberWithError();
                segment.target = PointF::new(0.0, y);
            }
            Close => self.EatWhitespace(),
            QuadRel | QuadAbs => {
                let x = self.ParseNumberWithError();
                let y = self.ParseNumberWithError();
                segment.point1 = PointF::new(x, y);
                let x = self.ParseNumberWithError();
                let y = self.ParseNumberWithError();
                segment.target = PointF::new(x, y);
            }
            ArcRel | ArcAbs => {
                // PathSegmentData::SetArcRadiusX / Y store the radii in
                // point1.
                let radius_x = self.ParseNumberWithError();
                let radius_y = self.ParseNumberWithError();
                segment.point1 = PointF::new(radius_x, radius_y);
                segment.arc_angle = self.ParseNumberWithError();
                segment.arc_large = self.ParseArcFlagWithError();
                segment.arc_sweep = self.ParseArcFlagWithError();
                let x = self.ParseNumberWithError();
                let y = self.ParseNumberWithError();
                segment.target = PointF::new(x, y);
            }
        }

        if self.error {
            return None;
        }
        Some(segment)
    }
}

/// svg_path_parser::ParsePath (svg_path_parser.h:36-46): emit every
/// segment up to the first error; whether the whole string parsed.
pub fn ParsePath(source: &mut SVGPathStringSource<'_>, consumer: &mut NativeSvgPathBuilder<'_>) -> bool {
    while source.HasMoreData() {
        let Some(segment) = source.ParseSegment() else {
            return false;
        };
        consumer.EmitSegment(segment);
    }
    true
}

/// BuildPathFromString (svg_path_utilities.cc:35-44): the SVGPathBuilder
/// over `sink` (the caller's PathBuilder) fed by an SVGPathStringSource.
/// The segments before a parse error stay in the path.
pub fn BuildPathFromString(path_string: &str, sink: &mut dyn NativePathSink) {
    if path_string.is_empty() {
        return;
    }
    let mut builder = NativeSvgPathBuilder::new(sink, 1.0, 0.0, 0.0);
    let mut source = SVGPathStringSource::new(path_string);
    ParsePath(&mut source, &mut builder);
}
