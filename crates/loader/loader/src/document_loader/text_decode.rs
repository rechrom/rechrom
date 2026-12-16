use std::io;
use loader_network::URLResponse;

// cpp: browser/browser.cc:192-203
fn AppendUTF8(code_point: u32, output: &mut String) {
    output.push(char::from_u32(code_point).expect("Windows-1252 code point is valid"));
}

// cpp: browser/browser.cc:205-219
fn DecodeWindows1252(bytes: &[u8]) -> String {
    const C1_CODE_POINTS: [u16; 32] = [
        0x20ac, 0xfffd, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160,
        0x2039, 0x0152, 0xfffd, 0x017d, 0xfffd, 0xfffd, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022,
        0x2013, 0x2014, 0x02dc, 0x2122, 0x0161, 0x203a, 0x0153, 0xfffd, 0x017e, 0x0178,
    ];
    let mut decoded = String::with_capacity(bytes.len());
    for &byte in bytes {
        let code_point = if (0x80..=0x9f).contains(&byte) {
            u32::from(C1_CODE_POINTS[usize::from(byte - 0x80)])
        } else {
            u32::from(byte)
        };
        AppendUTF8(code_point, &mut decoded);
    }
    decoded
}

/// The WHATWG Encoding Standard labels of windows-1252
/// (TextCodecLatin1::RegisterEncodingNames, text_codec_latin1.cc).
fn IsWindows1252Label(label: &str) -> bool {
    matches!(
        label,
        "ansi_x3.4-1968"
            | "ascii"
            | "cp1252"
            | "cp819"
            | "csisolatin1"
            | "ibm819"
            | "iso-8859-1"
            | "iso-ir-100"
            | "iso8859-1"
            | "iso88591"
            | "iso_8859-1"
            | "iso_8859-1:1987"
            | "l1"
            | "latin1"
            | "latin-1"
            | "us-ascii"
            | "windows-1252"
            | "x-cp1252"
    )
}

// cpp: browser/browser.cc:221-238
/// TextResourceDecoder::Decode of a complete subresource body (style
/// sheets, classic and module scripts). Decoding never fails on bytes: a
/// UTF-8 BOM selects UTF-8 (TextResourceDecoder::CheckForBOM), an invalid
/// sequence becomes U+FFFD (TextCodecUTF8 kReplacementCharacter), and an
/// unknown or unsupported charset falls back to the default UTF-8 decoding
/// (an invalid WTF::TextEncoding keeps the decoder's default).
pub fn DecodeText(response: &URLResponse) -> io::Result<String> {
    let bom = response.body.starts_with(&[0xef, 0xbb, 0xbf]);
    let encoding = response
        .text_encoding
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_ascii_lowercase();
    if !bom && IsWindows1252Label(&encoding) {
        return Ok(DecodeWindows1252(&response.body));
    }
    let offset = usize::from(bom) * 3;
    Ok(String::from_utf8_lossy(&response.body[offset..]).into_owned())
}
