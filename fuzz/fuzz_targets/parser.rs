#![no_main]
#![allow(missing_docs)]

use std::io::BufReader;

use libfuzzer_sys::fuzz_target;

const MAX_INPUT: usize = 64 * 1024;

fn parse_bash(source: &str) {
    let _ = brush_parser::tokenize_str(source);
    let options = brush_parser::ParserOptions::default();
    let mut parser = brush_parser::Parser::new(BufReader::new(source.as_bytes()), &options);
    let _ = parser.parse_program();
}

fuzz_target!(|data: &[u8]| {
    if data.len() > MAX_INPUT {
        return;
    }
    let Ok(source) = std::str::from_utf8(data) else {
        return;
    };

    parse_bash(source);
    brush_parser::lucash::enable_json_transform();
    let translated = lucash_syntax::translate(source);
    parse_bash(&translated);
});
