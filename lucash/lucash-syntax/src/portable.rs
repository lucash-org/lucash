//! A deliberately limited, standalone Bash output target.
//!
//! Reuse the normal translation for block boundaries and the original parsed
//! forms for lowering runtime-dependent operations. An unhandled runtime
//! operation is an error, not an instruction to erase the operation.

use std::{collections::BTreeMap, fmt};

use crate::{
    contract::{self, ClauseKind, Contract},
    declaration::{self, single_quoted},
    expression::{self, Expression, Operator},
    portable_values::literal_text,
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
    fn at(line: usize, message: &str) -> Self {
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
    let mut result = String::with_capacity(bash.len());
    for (index, (input, lowered)) in original.zip(translated).enumerate() {
        let line = index + 1;
        let emitted = emit_line(line, input, lowered, guards.get(&line))?;
        result.push_str(&emitted);
    }
    Ok(result)
}

fn check_reserved(source: &str) -> Result<(), Error> {
    if let Some((index, _)) = source
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("__lucash_") || line.contains("@J}") || line.contains('\0'))
    {
        return Err(Error::at(
            index + 1,
            "reserved Lucash runtime syntax is not portable",
        ));
    }
    Ok(())
}

fn rewrite_shebang(text: &str, line: usize) -> Result<Option<String>, Error> {
    let Some(rest) = text.trim_end().strip_prefix("#!") else {
        return Ok(None);
    };
    if matches!(
        text.trim_end(),
        "#!/usr/bin/env lucash" | "#!/usr/bin/lucash" | "#!/usr/local/bin/lucash"
    ) {
        return Ok(Some(String::from("#!/usr/bin/env bash")));
    }
    if targets_lucash(rest) {
        return Err(Error::at(
            line,
            "unsupported Lucash shebang; use #!/usr/bin/env lucash",
        ));
    }
    Ok(None)
}

fn targets_lucash(rest: &str) -> bool {
    let mut words = rest.split_ascii_whitespace();
    let Some(interpreter) = words.next() else {
        return false;
    };
    if is_lucash_command(interpreter) {
        return true;
    }
    if interpreter == "env" || interpreter.ends_with("/env") {
        let command = words.find(|word| !word.starts_with('-') && !word.contains('='));
        return command.is_some_and(is_lucash_command);
    }
    false
}

fn is_lucash_command(word: &str) -> bool {
    word == "lucash" || word.ends_with("/lucash")
}

fn emit_line(
    line: usize,
    input: &str,
    lowered: &str,
    guard: Option<&String>,
) -> Result<String, Error> {
    let text = input.strip_suffix('\n').unwrap_or(input);
    let emitted = if line == 1
        && let Some(shebang) = rewrite_shebang(text, line)?
    {
        shebang
    } else if lowered.contains("__lucash_") {
        lower_line(text, lowered, guard).ok_or_else(|| {
            Error::at(
                line,
                "form needs the Lucash runtime and is not supported by the Bash target",
            )
        })?
    } else {
        return Ok(lowered.to_owned());
    };
    let newline = if input.ends_with('\n') { "\n" } else { "" };
    Ok(format!("{emitted}{newline}"))
}

fn lower_line(input: &str, lowered: &str, guard: Option<&String>) -> Option<String> {
    if let Some(guard) = guard {
        return Some(guard.clone());
    }
    if lowered
        .trim_start()
        .starts_with("__lucash_signature_define ")
    {
        let signature = signature::parse(input).or_else(|| signature::parse_head(input))?;
        if lowered.matches("__lucash_").count() != 1 {
            return None;
        }
        return signature.portable_bash();
    }
    if lowered.trim_start().starts_with("__lucash_declare ") {
        return declaration::parse(input)?.portable_bash();
    }
    if lowered.trim_start().starts_with("__lucash_type_alias ") {
        let alias = type_alias::parse(input)?;
        crate::types::parse(alias.type_text()).ok()?;
        return Some(String::from(":"));
    }
    if lowered.contains("__lucash_type ") {
        return portable_locals(input, lowered);
    }
    None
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
