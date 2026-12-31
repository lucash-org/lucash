//! Explicit erasure of supported contract syntax before lowering the program.

use crate::{
    contract::{self, Opening},
    portable::Error,
    quoted_lines, signature,
};

/// Whether a primitive scalar can be bound without runtime conversion.
pub fn primitive(ty: &str) -> bool {
    matches!(
        ty,
        "string" | "number" | "integer" | "boolean" | "any" | "unknown"
    )
}

/// Remove syntactically recognized contract clauses without touching quoted data.
pub fn contracts(source: &str) -> Result<String, Error> {
    let quoted = quoted_lines::inside_words(source);
    let mut lines = contract::lines(source)
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    for contract in contract::contracts(source) {
        if quoted.contains(&(contract.line - 1)) || !contract.translates() {
            continue;
        }
        let Opening::Line(opening) = contract.opening else {
            return Err(Error::at(contract.line, "incomplete contract"));
        };
        let head = line_mut(&mut lines, contract.line)?;
        if signature::parse_head(head).is_none() {
            return Err(Error::at(
                contract.line,
                "exported contracts require the Lucash runtime",
            ));
        }
        head.push_str(" {");
        for clause in contract.clauses {
            line_mut(&mut lines, clause.line)?.clear();
        }
        line_mut(&mut lines, opening)?.clear();
    }
    let mut result = lines.join("\n");
    if source.ends_with('\n') {
        result.push('\n');
    }
    Ok(result)
}

fn line_mut(lines: &mut [String], line: usize) -> Result<&mut String, Error> {
    lines
        .get_mut(line.saturating_sub(1))
        .ok_or_else(|| Error::at(line, "contract line is missing"))
}
