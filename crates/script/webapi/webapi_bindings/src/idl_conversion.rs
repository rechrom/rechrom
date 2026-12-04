//! IDL DOMString conversion of host values (moved from
//! crates/script/webapi/webapi/src/dom_bindings.rs).

use javascript::javascript_runtime::HostValue;

// cpp: webapi/dom_bindings.cc:35-53
pub fn dom_string_argument(argument: Option<&HostValue>) -> Option<String> {
    match argument? {
        HostValue::String(value) => Some(value.clone()),
        HostValue::String16(value) => Some(String::from_utf16_lossy(value)),
        HostValue::Boolean(value) => Some(value.to_string()),
        HostValue::Number(value) => Some(dom_number_string(*value)),
        HostValue::Null(_) => Some("null".into()),
        HostValue::Undefined(_) => Some("undefined".into()),
        _ => None,
    }
}

// std::ostringstream uses defaultfloat with six significant decimal digits.
// Round before selecting fixed/scientific notation, including exponent carry.
pub fn dom_number_string(value: f64) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .into();
    }
    let rounded = format!("{value:.5e}");
    let (mantissa, exponent) = rounded.split_once('e').unwrap();
    let exponent: i32 = exponent.parse().unwrap();
    if (-4..6).contains(&exponent) {
        let fixed = format!("{value:.precision$}", precision = (5 - exponent) as usize);
        if fixed.contains('.') {
            fixed.trim_end_matches('0').trim_end_matches('.').into()
        } else {
            fixed
        }
    } else {
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        format!("{mantissa}e{exponent:+03}")
    }
}
