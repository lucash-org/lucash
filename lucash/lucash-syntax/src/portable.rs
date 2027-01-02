//! A deliberately limited, standalone Bash output target.
//!
//! Reuse the normal translation for block boundaries and the original parsed
//! forms for lowering runtime-dependent operations. An unhandled runtime
//! operation is an error, not an instruction to erase the operation.

mod local_metadata;

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use crate::{
    contract, declaration, portable_check, portable_collisions::Metadata, portable_conditions,
    portable_guards, portable_loops, portable_prefix, portable_substitutions,
    portable_values::rewrite_shebang, signature, translator::Translator, type_alias, typed_local,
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

/// Whether generated code retains supported runtime checks.
#[derive(Clone, Copy, Default)]
pub enum RuntimeChecks {
    /// Preserve supported checks and reject unsupported conversions.
    #[default]
    Preserve,
    /// Omit runtime type and contract validation explicitly.
    Erase,
}

impl RuntimeChecks {
    /// Returns whether the caller chose runtime erasure.
    pub const fn erased(self) -> bool {
        matches!(self, Self::Erase)
    }
}

/// Emits standalone Bash for the supported subset, or rejects an unsupported
/// form. The caller must type-check the original source before publishing it.
pub fn transpile(source: &str) -> Result<String, Error> {
    transpile_mode(source, RuntimeChecks::Preserve)
}

/// Emits standalone Bash with explicit type and contract erasure.
/// The caller must type-check the original, unmodified source first.
/// Runtime validation and conversion of annotated inputs are not retained.
pub fn transpile_erased(source: &str) -> Result<String, Error> {
    if source.contains("__lucash_") || source.contains('\0') {
        crate::portable_reserved::check_reserved(source)?;
    }
    if crate::portable_json_arrays::has_scratch(source) {
        return Err(Error::at(1, "reserved portable JSON scratch name"));
    }
    let boundary = crate::portable_boundary::rewrite(source);
    let source = boundary.as_deref().unwrap_or(source);
    crate::portable_reserved::check_reserved(source)?;
    let flow = crate::scalar_flow::analyze(source).rewrite(source);
    let source = flow.as_deref().unwrap_or(source);
    crate::portable_reserved::check_reserved(source)?;
    let erased = crate::portable_erase::contracts(source)?;
    let projected = crate::portable_record_projection::rewrite(&erased);
    let projected_source = projected.as_deref().unwrap_or(&erased);
    let effects = crate::portable_call_effects::rewrite(projected_source);
    transpile_mode(
        effects.as_deref().unwrap_or(projected_source),
        RuntimeChecks::Erase,
    )
}

fn transpile_mode(source: &str, checks: RuntimeChecks) -> Result<String, Error> {
    crate::portable_reserved::check_reserved(source)?;
    let mut translator = Translator::default();
    let bash = translator.translate(source);
    portable_substitutions::check(&bash, &translator)?;
    let quoted = crate::quoted_lines::inside_words(source);
    let contracts = contract::contracts(source)
        .into_iter()
        .filter(|contract| {
            contract.translates() && !quoted.contains(&contract.line.saturating_sub(1))
        })
        .collect::<Vec<_>>();
    let guards = portable_guards::guards(&contracts)?;
    let original = source.split_inclusive('\n');
    let translated = bash.split_inclusive('\n');
    if original.clone().count() != translated.clone().count() {
        return Err(Error::at(1, "translation did not preserve source lines"));
    }
    let prefix = portable_prefix::constants(source, &bash, checks);
    let scopes = portable_loops::text_scopes(source, &bash, &prefix);
    let hints = crate::portable_erase_scope::hints(source, &bash, checks);
    let mut state = LowerState {
        checks,
        aliases: crate::portable_erase::aliases(source, &bash, checks),
        hints: &hints,
        scopes: &scopes,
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
    finish(&result, &state, &translator)
}

fn finish(result: &str, state: &LowerState<'_>, translator: &Translator) -> Result<String, Error> {
    let result = portable_loops::wrap(result, &state.loops)?;
    let result = if state.checks.erased() {
        crate::portable_type_builtin::normalize(&result)
    } else {
        result
    };
    portable_substitutions::check(&result, translator)?;
    portable_check::check(&result, &state.meta)?;
    Ok(result)
}

struct LowerState<'state> {
    checks: RuntimeChecks,
    aliases: crate::portable_erase::Aliases,
    hints: &'state BTreeMap<usize, crate::portable_erase_conditions::Hints>,
    scopes: &'state BTreeMap<usize, BTreeSet<String>>,
    prefix: &'state portable_prefix::Prefix,
    quoted: &'state BTreeSet<usize>,
    guards: &'state BTreeMap<usize, String>,
    loops: BTreeMap<usize, portable_loops::LoopGuard>,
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
            && let Some((loop_guard, loop_line)) = portable_loops::rewrite_line(text, lowered)
        {
            self.loops.insert(line, loop_guard);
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
            return self.lower_declaration(line, input).or_else(|| {
                let (name, bash) = portable_loops::fold_chain(input, lowered, self.prefix, line)?;
                self.meta.folded_loops.insert(line, name.clone());
                self.loops
                    .insert(line, portable_loops::LoopGuard { name, array: None });
                Some(bash)
            });
        }
        if trimmed.starts_with("__lucash_type_alias ") {
            let alias = type_alias::parse(input)?;
            crate::types::parse(alias.type_text()).ok()?;
            return Some(String::from(":"));
        }
        if lowered.contains("__lucash_type ") {
            return self.lower_locals(line, input, lowered);
        }
        portable_conditions::lower(
            input,
            lowered,
            self.scopes.get(&line),
            self.hints.get(&line),
        )
    }

    fn lower_signature(&mut self, input: &str, lowered: &str) -> Option<String> {
        let signature = signature::parse(input).or_else(|| signature::parse_head(input))?;
        let supported = if self.checks.erased() {
            signature.to_bash() == lowered.trim_end_matches('\n')
        } else {
            lowered.matches("__lucash_").count()
                == 1 + lowered.matches("__lucash_local ").count()
        };
        if !supported {
            return None;
        }
        let bash = signature.portable_bash(self.checks, &self.aliases)?;
        for name in signature.parameter_names() {
            self.meta.param_names.insert(name.to_owned());
        }
        if self.checks.erased() {
            self.meta
                .array_names
                .extend(signature.json_array_parameters(&self.aliases));
        }
        if let Some(rest) = signature.rest_parameter_name() {
            self.meta.array_names.insert(rest.to_owned());
        }
        Some(bash)
    }

    fn lower_declaration(&mut self, line: usize, input: &str) -> Option<String> {
        let declaration = declaration::parse(input)?;
        let (storage, bash) =
            declaration.portable_bash(self.prefix.get(line), self.checks, &self.aliases)?;
        let is_array = storage != declaration::PortableStorage::Scalar;
        if storage == declaration::PortableStorage::Record {
            self.register_record(line, declaration.name())?;
        }
        if declaration.is_const() {
            self.meta
                .const_lines
                .entry(line)
                .or_default()
                .insert(declaration.name().to_owned());
        } else if !is_array && (declaration.type_text() == "string" || self.checks.erased()) {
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
        let mut readonly_names = Vec::new();
        let replacements = edits
            .iter()
            .map(|edit| {
                let declaration = typed_local::parse(input.get(edit.start..edit.end)?)?;
                let (kind, bash) = declaration.portable_bash(self.checks, &self.aliases)?;
                self.record_local_kind(line, declaration.name(), kind)?;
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
