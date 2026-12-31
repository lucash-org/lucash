//! Explicit erasure of supported contract syntax before lowering the program.

use std::collections::BTreeMap;

use crate::{
    contract::{self, Opening},
    portable::Error,
    quoted_lines, signature, tokens, type_alias, type_aliases,
    types::{self, Type},
};

/// Whether a primitive scalar can be bound without runtime conversion.
pub fn primitive(ty: &str) -> bool {
    matches!(
        ty,
        "string" | "number" | "integer" | "boolean" | "any" | "unknown"
    )
}

/// Resolved aliases of the initial unconditional type-declaration prefix.
pub type Aliases = BTreeMap<String, Type>;

/// Capture only simple, non-redefined aliases declared before executable code.
pub fn aliases(source: &str, bash: &str, checks: crate::portable::RuntimeChecks) -> Aliases {
    let mut aliases = Aliases::new();
    if !checks.erased() || !alias_safe(bash) {
        return aliases;
    }
    let mut prefix = true;
    let quoted = quoted_lines::inside_words(source);
    for (index, text) in source.lines().enumerate() {
        if quoted.contains(&index) || text.trim().is_empty() || text.trim_start().starts_with('#') {
            continue;
        }
        let Some(decl) = type_alias::parse(text) else {
            prefix = false;
            continue;
        };
        if aliases.contains_key(decl.name()) {
            return Aliases::new();
        }
        if let Some(ty) = prefix
            .then(|| resolve_type(decl.type_text(), &aliases))
            .flatten()
        {
            aliases.insert(decl.name().to_owned(), ty);
        }
    }
    aliases
}

fn alias_safe(bash: &str) -> bool {
    tokens::of(bash).is_some_and(|words| {
        !words.iter().enumerate().any(|(index, word)| {
            let brush_parser::Token::Word(text, _) = word else {
                return false;
            };
            let command_start = tokens::starts_command(tokens::before(&words, index, 1));
            matches!(
                text.as_str(),
                "eval" | "source" | "." | "alias" | "trap" | "enable" | "builtin" | "command"
            ) || (command_start && text.contains(['$', '`']))
        })
    })
}

/// Resolve a type using the proven prefix; if unavailable, retain original spelling.
pub fn resolved(ty: &str, aliases: &Aliases) -> String {
    resolve_type(ty, aliases).map_or_else(|| ty.to_owned(), |parsed| parsed.to_string())
}

fn resolve_type(ty: &str, aliases: &Aliases) -> Option<Type> {
    types::parse(ty)
        .ok()
        .and_then(|parsed| type_aliases::resolve(&parsed, &|name| aliases.get(name).cloned()).ok())
}

/// Test whether an original type resolves to an erased primitive scalar.
pub fn primitive_alias(ty: &str, aliases: &Aliases) -> bool {
    primitive(&resolved(ty, aliases))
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
