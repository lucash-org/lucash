//! Parser entry point and source-aware parse failure reporting.

use crate::{Diagnostic, Script, expect};
use std::io::BufReader;

/// Returns the errors of a script whose bash does not parse. A contract
/// error, such as a signature without its `{`, explains the parse error
/// better, so it comes instead of the parse error.
pub fn unparsed(
    script: &Script<'_>,
    error: &brush_parser::ParseError,
    contract_errors: Vec<Diagnostic>,
    comments: expect::Comments,
) -> Vec<Diagnostic> {
    if contract_errors.is_empty() {
        return vec![Diagnostic::in_file(script.name, error.to_string())];
    }
    let mut diagnostics = expect::apply(script.name, script.source, contract_errors, comments);
    diagnostics.sort();
    diagnostics
}

/// Parses bash text into a program.
pub fn parse(bash: &str) -> Result<brush_parser::ast::Program, brush_parser::ParseError> {
    let options = brush_parser::ParserOptions::default();
    brush_parser::Parser::new(BufReader::new(bash.as_bytes()), &options).parse_program()
}
