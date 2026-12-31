//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! DateComponents parsing/numeric projection: platform/text/date_components.cc
//! 58-343,487-553; WTF date_math.cc115-136,237-250. Input subclasses retain
//! their source unit (month or milliseconds); no locale/host Date parsing.
use crate::kind::Type;
fn leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}
fn month_days(year: i64, month: i64) -> i64 {
    if month == 2 && leap(year) {
        29
    } else {
        [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month as usize - 1]
    }
}
fn days(year: i64, month: i64, day: i64) -> i64 {
    let y = year - 1;
    let mut result =
        365 * (year - 1970) + y / 4 - 1970 / 4 - (y / 100 - 1970 / 100) + y / 400 - 1970 / 400;
    for m in 1..month {
        result += month_days(year, m);
    }
    result + day - 1
}
fn weekday(year: i64) -> i64 {
    (days(year, 1, 1) + 4).rem_euclid(7)
}
fn digits(value: &[u16], position: &mut usize, count: usize) -> Option<i64> {
    let mut number = 0i64;
    for _ in 0..count {
        let digit = (*value.get(*position)?).checked_sub(b'0' as u16)?;
        if digit > 9 {
            return None;
        }
        number = number.checked_mul(10)?.checked_add(digit as i64)?;
        *position += 1;
    }
    Some(number)
}
fn take(value: &[u16], position: &mut usize, byte: u8) -> Option<()> {
    if *value.get(*position)? != byte as u16 {
        return None;
    }
    *position += 1;
    Some(())
}
fn year(value: &[u16], position: &mut usize) -> Option<i64> {
    let count = value[*position..]
        .iter()
        .take_while(|&&c| (48..=57).contains(&c))
        .count();
    if count < 4 {
        return None;
    }
    let year = digits(value, position, count)?;
    (1..=275760).contains(&year).then_some(year)
}
fn month(value: &[u16], position: &mut usize) -> Option<(i64, i64)> {
    let year = year(value, position)?;
    take(value, position, b'-')?;
    let month = digits(value, position, 2)?;
    if !(1..=12).contains(&month) || (year == 275760 && month > 9) {
        return None;
    }
    Some((year, month))
}
fn date(value: &[u16], position: &mut usize) -> Option<(i64, i64, i64)> {
    let (year, month) = month(value, position)?;
    take(value, position, b'-')?;
    let day = digits(value, position, 2)?;
    if day < 1 || day > month_days(year, month) || (year == 275760 && month == 9 && day > 13) {
        return None;
    }
    Some((year, month, day))
}
fn time(value: &[u16], position: &mut usize) -> Option<i64> {
    let hour = digits(value, position, 2)?;
    take(value, position, b':')?;
    let minute = digits(value, position, 2)?;
    if hour > 23 || minute > 59 {
        return None;
    }
    let mut second = 0;
    let mut millisecond = 0;
    if value.get(*position) == Some(&(b':' as u16)) {
        *position += 1;
        second = digits(value, position, 2)?;
        if second > 59 {
            return None;
        }
        if value.get(*position) == Some(&(b'.' as u16)) {
            *position += 1;
            let count = value[*position..]
                .iter()
                .take_while(|&&c| (48..=57).contains(&c))
                .count();
            if count == 0 || count > 3 {
                return None;
            }
            millisecond = digits(value, position, count)? * [0, 100, 10, 1][count];
        }
    }
    Some(((hour * 60 + minute) * 60 + second) * 1000 + millisecond)
}
/// BaseTemporalInputType::ParseToNumberOrNaN and subclass parsers. The whole
/// UTF-16 input must be consumed, preserving Chromium's strict HTML grammar.
pub fn ParseToNumber(kind: Type, value: &[u16]) -> Option<i64> {
    let mut position = 0;
    let number = match kind {
        Type::kMonth => {
            let (y, m) = month(value, &mut position)?;
            (y - 1970) * 12 + m - 1
        }
        Type::kDate | Type::kDateTimeLocal => {
            let (y, m, d) = date(value, &mut position)?;
            let mut milliseconds = days(y, m, d) * 86400000;
            if kind == Type::kDateTimeLocal {
                if !matches!(value.get(position), Some(0x54 | 0x20)) {
                    return None;
                }
                position += 1;
                let t = time(value, &mut position)?;
                if y == 275760 && m == 9 && d == 13 && t != 0 {
                    return None;
                }
                milliseconds += t;
            }
            milliseconds
        }
        Type::kTime => time(value, &mut position)?,
        Type::kWeek => {
            let y = year(value, &mut position)?;
            take(value, &mut position, b'-')?;
            take(value, &mut position, b'W')?;
            let week = digits(value, &mut position, 2)?;
            let weekday = weekday(y);
            let max = if weekday == 4 || (weekday == 3 && leap(y)) {
                53
            } else {
                52
            };
            if week < 1 || week > max || (y == 275760 && week > 37) {
                return None;
            }
            let offset = if weekday > 4 {
                8 - weekday
            } else if weekday == 0 {
                1
            } else {
                1 - weekday
            };
            (days(y, 1, 1) + offset + (week - 1) * 7) * 86400000
        }
        _ => return None,
    };
    (position == value.len()).then_some(number)
}

/// DateComponents::SetMillisecondsSinceEpochFor{Date,DateTimeLocal,Week},
/// SetMonthsSinceEpoch, and ToString (date_components.cc:364-505,556-629).
/// MsToYear's estimate and one-year correction follow date_math.cc:143-156.
#[derive(Clone, Copy)]
pub enum SecondFormat {
    None,
    Second,
    Millisecond,
}
pub fn Serialize(kind: Type, value: f64, format: SecondFormat) -> Vec<u16> {
    if !value.is_finite() {
        return Vec::new();
    }
    let mut fields = DateTimeFieldsState::default();
    if kind == Type::kMonth {
        let months = value.round() as i64;
        let year = 1970 + months.div_euclid(12);
        if !(1..=275760).contains(&year) {
            return Vec::new();
        }
        fields.year = Some(year as u32);
        fields.month = Some((months.rem_euclid(12) + 1) as u32);
    } else {
        if kind != Type::kTime && !(-62135596800000.0..=8640000000000000.0).contains(&value) {
            return Vec::new();
        }
        let milliseconds = if kind == Type::kTime {
            value.floor()
        } else {
            value.round()
        };
        let day = (milliseconds / 86400000.0).floor() as i64;
        if kind != Type::kTime {
            let mut year = (milliseconds / (86400000.0 * 365.2425)).floor() as i64 + 1970;
            if days(year, 1, 1) > day {
                year -= 1;
            } else if days(year + 1, 1, 1) <= day {
                year += 1;
            }
            if kind == Type::kWeek {
                let first_week = |year| {
                    let weekday = weekday(year);
                    days(year, 1, 1)
                        + if weekday > 4 {
                            8 - weekday
                        } else {
                            1 - weekday
                        }
                };
                if day < first_week(year) {
                    year -= 1;
                } else if day >= first_week(year + 1) {
                    year += 1;
                }
                fields.week = Some(((day - first_week(year)) / 7 + 1) as u32);
            } else {
                let mut day_in_year = day - days(year, 1, 1);
                let mut month = 1;
                while day_in_year >= month_days(year, month) {
                    day_in_year -= month_days(year, month);
                    month += 1;
                }
                fields.month = Some(month as u32);
                fields.day = Some((day_in_year + 1) as u32);
            }
            if !(1..=275760).contains(&year) {
                return Vec::new();
            }
            fields.year = Some(year as u32);
        }
        if matches!(kind, Type::kTime | Type::kDateTimeLocal) {
            let time = milliseconds.rem_euclid(86400000.0) as u32;
            fields.hour = Some(time / 3600000);
            fields.minute = Some(time / 60000 % 60);
            fields.second = (time % 60000 != 0).then_some(time / 1000 % 60);
            fields.millisecond = (time % 1000 != 0).then_some(time % 1000);
        }
    }
    if matches!(kind, Type::kTime | Type::kDateTimeLocal) {
        // DateComponents::ToStringForTime preserves .SSS, unlike the
        // datetime-local editor's FormatDateTimeFieldsState normalization.
        let mut text = if kind == Type::kDateTimeLocal {
            format!(
                "{:04}-{:02}-{:02}T",
                fields.year.unwrap(),
                fields.month.unwrap(),
                fields.day.unwrap()
            )
        } else {
            String::new()
        };
        text.push_str(&format!(
            "{:02}:{:02}",
            fields.hour.unwrap(),
            fields.minute.unwrap()
        ));
        let milliseconds = fields.millisecond.unwrap_or(0);
        let seconds = fields.second.unwrap_or(0);
        if milliseconds != 0 || seconds != 0 || !matches!(format, SecondFormat::None) {
            text.push_str(&format!(":{seconds:02}"));
        }
        if milliseconds != 0 || matches!(format, SecondFormat::Millisecond) {
            text.push_str(&format!(".{milliseconds:03}"));
        }
        let units: Vec<u16> = text.encode_utf16().collect();
        return if ParseToNumber(kind, &units).is_some() {
            units
        } else {
            Vec::new()
        };
    }
    fields.Value(kind)
}

/// date_time_fields_state.h:38-125. Missing is distinct from zero and from an
/// invalid date (for example February 30). Field validity is resolved only by
/// the owning InputType's SanitizeValue after formatting the fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DateTimeFieldsState {
    pub year: Option<u32>,
    pub month: Option<u32>,
    pub day: Option<u32>,
    pub week: Option<u32>,
    pub hour: Option<u32>,
    pub minute: Option<u32>,
    pub second: Option<u32>,
    pub millisecond: Option<u32>,
    pub ampm: Option<u32>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateTimeField {
    Year,
    Month,
    Day,
    Week,
    Hour,
    Hour11,
    Hour12,
    Hour24,
    AmPm,
    SymbolicMonth,
    Minute,
    Second,
    Millisecond,
}
impl DateTimeFieldsState {
    pub fn Field(&self, field: DateTimeField) -> Option<u32> {
        use DateTimeField::*;
        match field {
            Year => self.year,
            Month | SymbolicMonth => self.month,
            Day => self.day,
            Week => self.week,
            Hour => self.hour,
            Hour11 => self.hour.map(|hour| hour % 12),
            Hour12 => self
                .hour
                .map(|hour| if hour % 12 == 0 { 12 } else { hour % 12 }),
            Hour24 => self.hour.map(|hour| if hour == 0 { 24 } else { hour }),
            AmPm => self.ampm,
            Minute => self.minute,
            Second => self.second,
            Millisecond => self.millisecond,
        }
    }
    pub fn SetField(&mut self, field: DateTimeField, value: Option<u32>) {
        use DateTimeField::*;
        match field {
            Hour11 | Hour12 => {
                self.hour = value.map(|hour| hour % 12 + self.ampm.unwrap_or(0) * 12);
                return;
            }
            Hour24 => {
                self.hour = value.map(|hour| hour % 24);
                self.ampm = self.hour.map(|hour| hour / 12);
                return;
            }
            Hour => {
                self.hour = value;
                self.ampm = value.map(|hour| hour / 12);
                return;
            }
            AmPm => {
                self.ampm = value;
                if let (Some(hour), Some(ampm)) = (self.hour, value) {
                    self.hour = Some(hour % 12 + ampm * 12);
                }
                return;
            }
            _ => {}
        }
        *match field {
            Year => &mut self.year,
            Month | SymbolicMonth => &mut self.month,
            Day => &mut self.day,
            Week => &mut self.week,
            Hour | Hour11 | Hour12 | Hour24 | AmPm => unreachable!(),
            Minute => &mut self.minute,
            Second => &mut self.second,
            Millisecond => &mut self.millisecond,
        } = value;
    }
    pub fn Parse(kind: Type, value: &[u16]) -> Self {
        if ParseToNumber(kind, value).is_none() {
            return Self::default();
        }
        let mut result = Self::default();
        let mut p = 0;
        if matches!(kind, Type::kDate | Type::kDateTimeLocal) {
            let (y, m, d) = date(value, &mut p).unwrap();
            result.year = Some(y as u32);
            result.month = Some(m as u32);
            result.day = Some(d as u32);
        } else if kind == Type::kMonth {
            let (y, m) = month(value, &mut p).unwrap();
            result.year = Some(y as u32);
            result.month = Some(m as u32);
        } else if kind == Type::kWeek {
            result.year = Some(year(value, &mut p).unwrap() as u32);
            p += 2;
            result.week = Some(digits(value, &mut p, 2).unwrap() as u32);
        }
        if matches!(kind, Type::kTime | Type::kDateTimeLocal) {
            if kind == Type::kDateTimeLocal {
                p += 1;
            }
            let milliseconds = time(value, &mut p).unwrap();
            result.hour = Some((milliseconds / 3600000) as u32);
            result.ampm = result.hour.map(|hour| hour / 12);
            result.minute = Some((milliseconds / 60000 % 60) as u32);
            result.second = Some((milliseconds / 1000 % 60) as u32);
            result.millisecond = Some((milliseconds % 1000) as u32);
        }
        result
    }
    /// Subclass FormatDateTimeFieldsState followed by BaseTemporalInputType::
    /// SanitizeValue, including partial and internally inconsistent fields.
    pub fn Value(&self, kind: Type) -> Vec<u16> {
        let value = (|| -> Option<String> {
            let date = || {
                Some(format!(
                    "{:04}-{:02}-{:02}",
                    self.year?, self.month?, self.day?
                ))
            };
            let time = || -> Option<String> {
                let mut value = format!("{:02}:{:02}", self.hour?, self.minute?);
                if self.second.unwrap_or(0) != 0
                    || self.millisecond.unwrap_or(0) != 0
                    || (kind == Type::kTime
                        && (self.second.is_some() || self.millisecond.is_some()))
                {
                    value.push_str(&format!(":{:02}", self.second.unwrap_or(0)));
                }
                if self.millisecond.unwrap_or(0) != 0
                    || (kind == Type::kTime && self.millisecond.is_some())
                {
                    value.push_str(&format!(".{:03}", self.millisecond?));
                    while kind == Type::kDateTimeLocal && value.ends_with('0') {
                        value.pop();
                    }
                }
                Some(value)
            };
            Some(match kind {
                Type::kDate => date()?,
                Type::kMonth => format!("{:04}-{:02}", self.year?, self.month?),
                Type::kWeek => format!("{:04}-W{:02}", self.year?, self.week?),
                Type::kTime => time()?,
                Type::kDateTimeLocal => format!("{}T{}", date()?, time()?),
                _ => return None,
            })
        })()
        .unwrap_or_default()
        .encode_utf16()
        .collect::<Vec<_>>();
        if ParseToNumber(kind, &value).is_some() {
            value
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_temporal_units_and_invalid_fields() {
        for (kind, text, expected) in [
            (Type::kDate, "1970-01-01", 0),
            (Type::kDate, "1969-12-31", -86400000),
            (Type::kMonth, "1969-12", -1),
            (Type::kWeek, "1970-W01", -259200000),
            (Type::kTime, "12:34:56.789", 45296789),
            (Type::kDateTimeLocal, "1970-01-02T00:00:00.125", 86400125),
        ] {
            let units = text.encode_utf16().collect::<Vec<_>>();
            assert_eq!(ParseToNumber(kind, &units), Some(expected), "{text}");
            assert_eq!(
                Serialize(kind, expected as f64, SecondFormat::Millisecond),
                units,
                "{text}"
            );
        }
        for (kind, text) in [
            (Type::kDate, "1900-02-29"),
            (Type::kMonth, "2024-13"),
            (Type::kWeek, "2021-W53"),
            (Type::kTime, "24:00"),
            (Type::kDateTimeLocal, "2024-02-30T12:34"),
        ] {
            assert!(
                ParseToNumber(kind, &text.encode_utf16().collect::<Vec<_>>()).is_none(),
                "{text}"
            );
        }
    }
}
