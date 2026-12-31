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
    expression::{self, Expression, Operator},
    portable_check,
    portable_collisions::Metadata,
    portable_conditions, portable_constants, portable_loops, portable_prefix,
    portable_substitutions,
    portable_values::{literal_text, rewrite_shebang},
    signature,
    translator::Translator,
    type_alias, typed_local,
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
    let mut translator = Translator::default();
    let bash = translator.translate(source);
    portable_substitutions::check(source, &translator)?;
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
    let prefix = portable_prefix::constants(source);
    let mut state = LowerState {
        prefix: &prefix,
        quoted: &quoted,
        guards: &guards,
        loops: BTreeMap::new(),
        meta: Metadata::default(),
    };
    let mut result = String::with_capacity(bash.len());
    for (index, (input, lowered)) in original.zip(translated).enumerate() {
        let emitted = state.emit_line(index + 1, input, lowered)?;
        result.push_str(&emitted);
    }
    let result = portable_loops::wrap(&result, &state.loops)?;
    portable_substitutions::check(&result, &translator)?;
    portable_check::check(&result, &state.meta)?;
    Ok(result)
}

fn check_reserved(source: &str) -> Result<(), Error> {
    for (index, line) in source.lines().enumerate() {
        check_reserved_at(line, index + 1)?;
    }
    Ok(())
}

pub(crate) fn check_reserved_at(text: &str, line: usize) -> Result<(), Error> {
    if text.contains("__lucash_") || text.contains("@J}") || text.contains('\0') {
        return Err(Error::at(
            line,
            "reserved Lucash runtime syntax is not portable",
        ));
    }
    Ok(())
}

struct LowerState<'state> {
    prefix: &'state BTreeMap<usize, Expression>,
    quoted: &'state BTreeSet<usize>,
    guards: &'state BTreeMap<usize, String>,
    loops: BTreeMap<usize, String>,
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
            && let Some((name, loop_line)) = portable_loops::rewrite_line(text, lowered)
        {
            self.loops.insert(line, name);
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
            return self.lower_locals(line, input, lowered);
        }
        portable_conditions::lower(input, lowered)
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
        let (is_array, bash) = declaration.portable_bash(self.prefix.get(&line))?;
        if declaration.is_const() {
            self.meta
                .const_lines
                .entry(line)
                .or_default()
                .insert(declaration.name().to_owned());
        } else if declaration.type_text() == "string" {
            self.meta.scalar_vars.insert(declaration.name().to_owned());
        }
        if is_array {
            self.meta.array_names.insert(declaration.name().to_owned());
        }
        Some(bash)
    }

    fn lower_locals(&mut self, line: usize, input: &str, lowered: &str) -> Option<String> {
        let edits = typed_local::edits(input);
        if typed_local::apply(input, &edits) != lowered.trim_end_matches('\n') {
            return None;
        }
        let mut names = Vec::new();
        let mut readonly_names = Vec::new();
        let replacements = edits
            .iter()
            .map(|edit| {
                let declaration = typed_local::parse(input.get(edit.start..edit.end)?)?;
                let bash = declaration.portable_bash()?;
                names.push(declaration.name().to_owned());
                if declaration.is_readonly() {
                    readonly_names.push(declaration.name().to_owned());
                }
                Some(typed_local::Edit {
                    start: edit.start,
                    end: edit.end,
                    text: bash,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        self.meta.scalar_vars.extend(names);
        if !readonly_names.is_empty() {
            self.meta
                .const_lines
                .entry(line)
                .or_default()
                .extend(readonly_names);
        }
        Some(typed_local::apply(input, &replacements))
    }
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
            let test = portable_constants::test(&expression)
                .or_else(|| string_test(&expression, contract))
                .ok_or_else(|| {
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
