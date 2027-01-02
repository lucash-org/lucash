//! Parser entry point and source-aware parse failure reporting.

use crate::{Diagnostic, expect};
use std::io::BufReader;

/// Returns the errors of a script whose bash does not parse. A contract
/// error, such as a signature without its `{`, explains the parse error
/// better, so it comes instead of the parse error.
pub fn unparsed(
    file: &str,
    source: &str,
    error: &brush_parser::ParseError,
    contract_errors: Vec<Diagnostic>,
) -> Vec<Diagnostic> {
    if contract_errors.is_empty() {
        return vec![Diagnostic::in_file(file, error.to_string())];
    }
    let mut diagnostics = expect::apply(file, source, contract_errors);
    diagnostics.sort();
    diagnostics
}

/// Parses bash text into a program.
pub fn parse(bash: &str) -> Result<brush_parser::ast::Program, brush_parser::ParseError> {
    let options = brush_parser::ParserOptions::default();
    brush_parser::Parser::new(BufReader::new(bash.as_bytes()), &options).parse_program()
}
