// Package Blink's UA resources without changing CSS bytes or source offsets.
// Build a byte-pair dictionary once across all sheets. Expand its entries
// here so decoding in the renderer is a single pass without recursion.
use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    let root = PathBuf::from("resources/user_agent");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files: Vec<_> = fs::read_dir(root)
        .unwrap()
        .map(|file| file.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "css"))
        .collect();
    files.sort();
    let originals: Vec<_> = files
        .iter()
        .map(|p| fs::read_to_string(p).unwrap())
        .collect();
    let mut sheets: Vec<_> = originals.iter().map(|s| s.as_bytes().to_vec()).collect();
    let mut dictionary: Vec<_> = (0..=255u8).map(|b| vec![b]).collect();
    let mut literal = [false; 256];
    for &byte in sheets.iter().flatten() {
        literal[byte as usize] = true;
    }

    // Leave all literal bytes available, including UTF-8 in future sheets.
    // Resolve frequency ties by byte value for reproducible output.
    let mut counts = vec![0u32; 65536];
    for code in 128..=255u8 {
        if literal[code as usize] {
            continue;
        }
        counts.fill(0);
        for sheet in &sheets {
            for pair in sheet.windows(2) {
                counts[u16::from_be_bytes([pair[0], pair[1]]) as usize] += 1;
            }
        }
        let (index, &count) = counts.iter().enumerate().max_by_key(|&(_, n)| n).unwrap();
        if count < 3 {
            break;
        }
        let pair = (index as u16).to_be_bytes();
        let mut phrase = dictionary[pair[0] as usize].clone();
        phrase.extend_from_slice(&dictionary[pair[1] as usize]);
        dictionary[code as usize] = phrase;
        for sheet in &mut sheets {
            let (mut read, mut write) = (0, 0);
            while read < sheet.len() {
                if sheet[read..].starts_with(&pair) {
                    sheet[write] = code;
                    read += 2;
                } else {
                    sheet[write] = sheet[read];
                    read += 1;
                }
                write += 1;
            }
            sheet.truncate(write);
        }
    }

    let mut generated = String::from("static PHRASES: [&[u8]; 128] = [\n");
    for phrase in &dictionary[128..] {
        writeln!(generated, "&{phrase:?},").unwrap();
    }
    generated.push_str("];\n");
    for ((path, source), packed) in files.iter().zip(&originals).zip(&sheets) {
        assert!(
            packed
                .iter()
                .flat_map(|&b| dictionary[b as usize].iter().copied())
                .eq(source.bytes()),
            "UA sheet packing changed {}",
            path.display()
        );
        let name = path.file_stem().unwrap().to_str().unwrap();
        let ident = name.to_ascii_uppercase();
        let len = source.len();
        fs::write(out.join(format!("{name}.bin")), packed).unwrap();
        writeln!(
            generated,
            r#"const {ident}: Sheet = Sheet {{
            bytes: include_bytes!(concat!(env!("OUT_DIR"), "/{name}.bin")),
            len: {len},
        }};"#
        )
        .unwrap();
    }
    fs::write(out.join("ua_sheets.rs"), generated).unwrap();
}
