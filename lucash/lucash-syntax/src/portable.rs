//! A deliberately limited, standalone Bash output target.
//!
//! Reuse the normal translation for block boundaries and the original parsed
//! forms for lowering runtime-dependent operations. An unhandled runtime
//! operation is an error, not an instruction to erase the operation.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use crate::{
    contract::{self, ClauseKind, Contract},
    declaration::{self, single_quoted},
    each,
    expression::{self, Expression, Operator},
    for_of,
    portable_check::{self, Metadata},
    portable_substitutions,
    portable_values::{attribute_guard, literal_text, rewrite_shebang},
    signature, type_alias, typed_local,
};

/// An error with the source line and a reason that Bash cannot represent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    /// One-based line number.
    pub line: usize,
    /// The reason the portable target refuses this form.
    pub message: String,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for Error {}

impl Error {
    pub(crate) fn at(line: usize, message: &str) -> Self {
        Self {
            line,
            message: message.to_owned(),
        }
    }
}

/// Emits standalone Bash for the supported subset, or rejects an unsupported
/// form. The caller must type-check the original source before publishing it.
pub fn transpile(source: &str) -> Result<String, Error> {
    check_reserved(source)?;
    portable_substitutions::check(source)?;
    let bash = crate::translate(source);
    let quoted = crate::quoted_lines::inside_words(source);
    let contracts = contract::contracts(source)
        .into_iter()
        .filter(|contract| {
            contract.translates() && !quoted.contains(&contract.line.saturating_sub(1))
        })
        .collect::<Vec<_>>();
    let guards = guards(&contracts)?;
    let original = source.split_inclusive('\n');
    let translated = bash.split_inclusive('\n');
    if original.clone().count() != translated.clone().count() {
        return Err(Error::at(1, "translation did not preserve source lines"));
    }
    let mut state = LowerState {
        quoted: &quoted,
        guards: &guards,
        meta: Metadata::default(),
    };
    let mut result = String::with_capacity(bash.len());
    for (index, (input, lowered)) in original.zip(translated).enumerate() {
        let emitted = state.emit_line(index + 1, input, lowered)?;
        result.push_str(&emitted);
    }
    portable_check::check(&result, &state.meta)?;
    Ok(result)
}

fn check_reserved(source: &str) -> Result<(), Error> {
    if let Some((index, _)) = source
        .lines()
        .enumerate()
        .find(|(_, line)| has_reserved(line))
    {
        return Err(Error::at(
            index + 1,
            "reserved Lucash runtime syntax is not portable",
        ));
    }
    Ok(())
}

pub(crate) fn check_reserved_at(text: &str, line: usize) -> Result<(), Error> {
    if has_reserved(text) {
        return Err(Error::at(
            line,
            "reserved Lucash runtime syntax is not portable",
        ));
    }
    Ok(())
}

fn has_reserved(text: &str) -> bool {
    text.contains("__lucash_") || text.contains("@J}") || text.contains('\0')
}

struct LowerState<'state> {
    quoted: &'state BTreeSet<usize>,
    guards: &'state BTreeMap<usize, String>,
    meta: Metadata,
}

impl LowerState<'_> {
    fn emit_line(&mut self, line: usize, input: &str, lowered: &str) -> Result<String, Error> {
        let text = input.strip_suffix('\n').unwrap_or(input);
        let emitted = if line == 1
            && let Some(shebang) = rewrite_shebang(text, line)?
        {
            shebang
        } else if lowered.contains("__lucash_") {
            self.lower_line(line, text, lowered).ok_or_else(|| {
                Error::at(
                    line,
                    "form needs the Lucash runtime and is not supported by the Bash target",
                )
            })?
        } else if !self.quoted.contains(&(line - 1))
            && let Some(loop_line) = rewrite_loop(text, lowered)
        {
            return Ok(loop_line);
        } else {
            return Ok(lowered.to_owned());
        };
        let newline = if input.ends_with('\n') { "\n" } else { "" };
        Ok(format!("{emitted}{newline}"))
    }

    fn lower_line(&mut self, line: usize, input: &str, lowered: &str) -> Option<String> {
        if let Some(guard) = self.guards.get(&line) {
            return Some(guard.clone());
        }
        let trimmed = lowered.trim_start();
        if trimmed.starts_with("__lucash_signature_define ") {
            return self.lower_signature(input, lowered);
        }
        if trimmed.starts_with("__lucash_declare ") {
            return self.lower_declaration(line, input);
        }
        if trimmed.starts_with("__lucash_type_alias ") {
            let alias = type_alias::parse(input)?;
            crate::types::parse(alias.type_text()).ok()?;
            return Some(String::from(":"));
        }
        if lowered.contains("__lucash_type ") {
            return portable_locals(input, lowered);
        }
        None
    }

    fn lower_signature(&mut self, input: &str, lowered: &str) -> Option<String> {
        let signature = signature::parse(input).or_else(|| signature::parse_head(input))?;
        if lowered.matches("__lucash_").count() != 1 {
            return None;
        }
        let bash = signature.portable_bash()?;
        for name in signature.parameter_names() {
            self.meta.param_names.insert(name.to_owned());
        }
        if let Some(rest) = signature.rest_parameter_name() {
            self.meta.array_names.insert(rest.to_owned());
        }
        Some(bash)
    }

    fn lower_declaration(&mut self, line: usize, input: &str) -> Option<String> {
        let declaration = declaration::parse(input)?;
        let (is_array, bash) = declaration.portable_bash()?;
        if declaration.is_const() {
            self.meta
                .const_lines
                .insert(line, declaration.name().to_owned());
        }
        if is_array {
            self.meta.array_names.insert(declaration.name().to_owned());
        }
        Some(bash)
    }
}

fn rewrite_loop(text: &str, lowered: &str) -> Option<String> {
    let (name, values) = if let Some(loop_head) = for_of::parse(text) {
        (loop_head.name(), loop_head.values())
    } else {
        let loop_head = each::parse(text)?;
        (loop_head.name(), loop_head.values())
    };
    let needle = format!("for {name} in \"${{{values}[@]}}\"");
    if !lowered.contains(&needle) {
        return None;
    }
    let guard = attribute_guard(name);
    let replacement = format!("{guard}; for {name} in ${{{values}[@]+\"${{{values}[@]}}\"}}");
    Some(lowered.replacen(&needle, &replacement, 1))
}

/// Only replace source ranges recognized by the existing typed-declaration
/// parser. Compare the normal output to prove no other lowering was needed.
fn portable_locals(input: &str, lowered: &str) -> Option<String> {
    let edits = typed_local::edits(input);
    if typed_local::apply(input, &edits) != lowered.trim_end_matches('\n') {
        return None;
    }
    let replacements = edits
        .iter()
        .map(|edit| {
            let declaration = typed_local::parse(input.get(edit.start..edit.end)?)?;
            Some(typed_local::Edit {
                start: edit.start,
                end: edit.end,
                text: declaration.portable_bash()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(typed_local::apply(input, &replacements))
}

fn guards(contracts: &[Contract]) -> Result<BTreeMap<usize, String>, Error> {
    let mut guards = BTreeMap::new();
    for contract in contracts {
        for clause in &contract.clauses {
            if clause.kind == ClauseKind::Ensures {
                return Err(Error::at(
                    clause.line,
                    "ensures requires the Lucash runtime",
                ));
            }
            let expression = expression::parse(&clause.expression)
                .map_err(|_| Error::at(clause.line, "invalid contract expression"))?;
            let test = string_test(&expression, contract).ok_or_else(|| {
                Error::at(
                    clause.line,
                    "only string equality preconditions are supported by the Bash target",
                )
            })?;
            let message = single_quoted(&format!(
                "{}: requires {}",
                contract.name, clause.expression
            ));
            guards.insert(
                clause.line,
                format!("  {test} || {{ builtin printf '%s\\n' {message} >&2; builtin exit 2; }}"),
            );
        }
    }
    Ok(guards)
}

fn string_test(expression: &Expression, contract: &Contract) -> Option<String> {
    let Expression::Binary {
        operator,
        left,
        right,
    } = expression
    else {
        return None;
    };
    let op = if *operator == Operator::Equal {
        "="
    } else if *operator == Operator::NotEqual {
        "!="
    } else {
        return None;
    };
    let left = string_word(left, contract)?;
    let right = string_word(right, contract)?;
    Some(format!("builtin test {left} {op} {right}"))
}

fn string_word(expression: &Expression, contract: &Contract) -> Option<String> {
    if let Some(text) = literal_text(expression) {
        return Some(text);
    }
    let Expression::Name(name) = expression else {
        return None;
    };
    contract
        .parameters
        .iter()
        .any(|parameter| {
            parameter.name == *name && parameter.type_name == "string" && !parameter.rest
        })
        .then(|| format!("\"${{{name}}}\""))
}
