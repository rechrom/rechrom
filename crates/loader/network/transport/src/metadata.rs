//! Response metadata shared by scheme implementations.
#![allow(non_snake_case)]
use crate::{RequestDestination, URLRequest};
use std::io;

pub(crate) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

// cpp: resource_loader/default_resource_loader.cc:22-28
pub(crate) fn LowerASCII(input: &str) -> String {
    input.to_ascii_lowercase()
}

// cpp: resource_loader/default_resource_loader.cc:30-38
pub(crate) fn Trim(input: &str) -> String {
    input
        .trim_matches(|character: char| character.is_ascii_whitespace())
        .to_owned()
}

// cpp: resource_loader/default_resource_loader.cc:75-88
pub(crate) fn MimeTypeFor(request: &URLRequest) -> &'static str {
    match request.destination {
        RequestDestination::kDocument => "text/html",
        RequestDestination::kStyleSheet => "text/css",
        RequestDestination::kScript => "text/javascript",
        RequestDestination::kImage
        | RequestDestination::kVideo
        | RequestDestination::kTrack
        | RequestDestination::kFetch
        | RequestDestination::kReport
        | RequestDestination::kFont => "application/octet-stream",
    }
}

// cpp: resource_loader/default_resource_loader.cc:90-117
pub(crate) fn ParseContentType(content_type: &str, mime_type: &mut String, encoding: &mut String) {
    let (main, parameters) = content_type.split_once(';').unwrap_or((content_type, ""));
    *mime_type = LowerASCII(&Trim(main));
    for parameter in parameters.split(';') {
        let parameter = Trim(parameter);
        let Some((name, value)) = parameter.split_once('=') else {
            continue;
        };
        if LowerASCII(&Trim(name)) != "charset" {
            continue;
        }
        let mut value = Trim(value);
        if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            value = value[1..value.len() - 1].to_owned();
        }
        *encoding = LowerASCII(&value);
    }
}
