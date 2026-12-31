//! A sealed function subset whose record values are observed only through
//! literal scalar fields. Prove the complete source before choosing the
//! representation; unsupported commands and dynamic record reads reject the
//! whole optimization.

mod decoder;
pub mod increment;
mod shape;
mod words;

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    portable_boundary::shell::literal, portable_json_arrays, portable_records,
    portable_values::attribute_guard, signature, tokens, typed_local,
};
use brush_parser::Token;
use decoder::Fields;
use shape::{local_fields, object_fields, primitive};

#[derive(Default)]
struct Projection {
    function: Option<String>,
    depth: usize,
    ended: bool,
    called: bool,
    arity: usize,
    scalars: BTreeSet<String>,
    uninitialized: BTreeSet<String>,
    arrays: BTreeSet<String>,
    records: BTreeMap<String, Fields>,
}

/// Project a complete one-function program only if record storage cannot be
/// observed. The standard emitted-Bash checker still runs on the result.
pub fn rewrite(source: &str) -> Option<String> {
    if source.len() > 65536 || !source.contains('[') {
        return None;
    }
    let mut state = Projection::default();
    let lines = source
        .lines()
        .map(|line| state.line(line, source))
        .collect::<Option<Vec<_>>>()?;
    if !state.ended || !state.called || state.records.is_empty() {
        return None;
    }
    let newline = if source.ends_with('\n') { "\n" } else { "" };
    Some(format!("{}{newline}", lines.join("\n")))
}

impl Projection {
    fn line(&mut self, original: &str, source: &str) -> Option<String> {
        let text = original.trim();
        if text.is_empty() || text.starts_with('#') {
            return Some(original.to_owned());
        }
        if self.function.is_none() {
            return self.open(text);
        }
        if self.ended {
            return self.call(text);
        }
        if text == "}" && self.depth == 0 {
            self.ended = true;
            return Some(text.to_owned());
        }
        if text == "done" && self.depth > 0 {
            self.depth -= 1;
            return Some(text.to_owned());
        }
        if text.starts_with("for ") {
            return self.loop_head(text);
        }
        if let Some(local) = typed_local::parse(text) {
            return self.typed_local(&local, source);
        }
        if let Some(name) = text.strip_prefix("local ") {
            return self.plain_local(name);
        }
        words::output(text, &self.scalars, &self.arrays, &self.records)
    }

    fn open(&mut self, text: &str) -> Option<String> {
        if !text.ends_with('{') {
            return None;
        }
        if let Some(typed) = signature::parse(text) {
            return self.open_typed(&typed);
        }
        let raw_name = text.strip_suffix("() {")?.trim();
        safe_function(raw_name)?;
        self.function = Some(raw_name.to_owned());
        Some(text.to_owned())
    }

    fn open_typed(&mut self, typed: &signature::Signature<'_>) -> Option<String> {
        safe_function(typed.name())?;
        self.function = Some(typed.name().to_owned());
        let params = typed.parameter_records();
        self.arity = params.len();
        let bindings = params
            .into_iter()
            .zip(1..)
            .map(|(parameter, position)| {
                if parameter.kind != "required" {
                    return None;
                }
                self.parameter(&parameter.name, &parameter.type_text, position)
            })
            .collect::<Option<Vec<_>>>()?;
        let bindings = bindings.join("; ");
        let suffix = if bindings.is_empty() { "" } else { ";" };
        Some(format!("function {} {{ {bindings}{suffix}", typed.name()))
    }

    fn parameter(&mut self, name: &str, ty: &str, position: usize) -> Option<String> {
        self.fresh(name)?;
        let raw = format!("\"${position}\"");
        if let Some(fields) = object_fields(ty) {
            let binding = decoder::binding(name, &raw, &fields)?;
            self.records.insert(name.to_owned(), fields);
            return Some(binding);
        }
        primitive(ty)?;
        self.scalars.insert(name.to_owned());
        Some(format!(
            "{{ {}; builtin local {name}={raw} || builtin exit 2; }}",
            attribute_guard(name)
        ))
    }

    fn call(&mut self, text: &str) -> Option<String> {
        let list = tokens::of(text)?;
        let [Token::Word(name, _), args @ ..] = list.as_slice() else {
            return None;
        };
        if self.function.as_ref() != Some(name)
            || args.len() != self.arity
            || !args
                .iter()
                .all(|token| matches!(token, Token::Word(word, _) if words::argument(word)))
        {
            return None;
        }
        self.called = true;
        Some(text.to_owned())
    }

    fn fresh(&self, name: &str) -> Option<()> {
        signature::identifier(name)?;
        if portable_records::special(name)
            || self.scalars.contains(name)
            || self.uninitialized.contains(name)
            || self.arrays.contains(name)
            || self.records.contains_key(name)
            || self.function.as_deref() == Some(name)
        {
            return None;
        }
        Some(())
    }

    fn plain_local(&mut self, name: &str) -> Option<String> {
        self.fresh(name)?;
        self.uninitialized.insert(name.to_owned());
        Some(format!(
            "{{ {}; builtin local {name} || builtin exit 2; }}",
            attribute_guard(name)
        ))
    }

    fn loop_head(&mut self, text: &str) -> Option<String> {
        let list = tokens::of(text)?;
        let [
            Token::Word(for_word, _),
            Token::Word(name, _),
            Token::Word(in_word, _),
            tail @ ..,
        ] = list.as_slice()
        else {
            return None;
        };
        let [
            values @ ..,
            Token::Operator(separator, _),
            Token::Word(do_word, _),
        ] = tail
        else {
            return None;
        };
        if for_word != "for"
            || in_word != "in"
            || separator != ";"
            || do_word != "do"
            || values.is_empty()
            || !(self.scalars.contains(name) || self.uninitialized.contains(name))
            || self.depth >= 4
            || !values
                .iter()
                .all(|token| matches!(token, Token::Word(word, _) if literal(word).is_some()))
        {
            return None;
        }
        self.uninitialized.remove(name);
        self.scalars.insert(name.to_owned());
        self.depth += 1;
        Some(text.to_owned())
    }

    fn typed_local(&mut self, local: &typed_local::TypedLocal<'_>, source: &str) -> Option<String> {
        let name = local.name();
        self.fresh(name)?;
        if local.keyword() != "local" {
            return None;
        }
        let raw = local.raw_value()?;
        let ty = local.type_text();
        if matches!(ty, "number" | "integer")
            && let Some(binding) = increment::binding(name, raw)
        {
            self.scalars.insert(name.to_owned());
            return Some(binding);
        }
        if !words::template(raw, &self.scalars) {
            return None;
        }
        if let Some(fields) = local_fields(name, ty, source) {
            let binding = decoder::binding(name, raw, &fields)?;
            self.records.insert(name.to_owned(), fields);
            return Some(binding);
        }
        if portable_json_arrays::supported(ty) {
            self.arrays.insert(name.to_owned());
            return portable_json_arrays::local_repeated_binding(name, raw, ty);
        }
        None
    }
}

/// A function name that cannot shadow the sealed subset's builtins.
pub fn safe_function(name: &str) -> Option<()> {
    signature::identifier(name)?;
    if portable_records::special(name)
        || matches!(
            name,
            "builtin"
                | "command"
                | "echo"
                | "printf"
                | "test"
                | "local"
                | "declare"
                | "typeset"
                | "unset"
                | "exit"
                | "return"
                | "break"
                | "continue"
                | "true"
                | "false"
                | "case"
                | "for"
                | "while"
                | "done"
                | "if"
                | "fi"
                | "then"
                | "else"
        )
    {
        return None;
    }
    Some(())
}
