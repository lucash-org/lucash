//! A sealed straight-line subset for JSON boundaries. Collections may use
//! compact JSON scalar storage only when no shell operation can observe the
//! representation. Unknown effects, mutations and dynamic commands reject
//! the entire transformation, not just individual lines.

pub mod shell;
mod values;

use std::collections::{BTreeMap, BTreeSet};

use crate::{declaration, expression::Expression, portable_records, portable_values, tokens};
use brush_parser::Token;

#[derive(Default)]
struct Boundary {
    bindings: BTreeMap<String, Expression>,
    projected: BTreeSet<String>,
    exported: BTreeSet<String>,
    output: bool,
    replaced_json: bool,
    budget: usize,
}

/// Rewrite a complete eligible script without touching any emitted shell
/// operation that has not been proved safe for projected representations.
pub fn rewrite(source: &str) -> Option<String> {
    if !source.contains("@J}")
        && !source
            .lines()
            .any(|line| line.trim_start().starts_with("export "))
    {
        return None;
    }
    if source.len() > 65536 {
        return None;
    }
    let mut state = Boundary {
        budget: 4096,
        ..Boundary::default()
    };
    let mut bytes = 0usize;
    let lines = source
        .lines()
        .map(|line| {
            let output = state.line(line)?;
            bytes = bytes.saturating_add(output.len());
            (bytes <= 1_048_576).then_some(output)
        })
        .collect::<Option<Vec<_>>>()?;
    if !state.replaced_json
        && !state
            .projected
            .iter()
            .any(|name| state.exported.contains(name))
    {
        return None;
    }
    let newline = if source.ends_with('\n') { "\n" } else { "" };
    Some(format!("{}{newline}", lines.join("\n")))
}

impl Boundary {
    fn line(&mut self, original: &str) -> Option<String> {
        let text = original.trim();
        if text.is_empty() || text.starts_with('#') {
            return Some(original.to_owned());
        }
        if let Some(decl) = declaration::parse(text) {
            return self.declare(&decl);
        }
        if !self.output
            && let Some((name, value)) = shell::assignment(text)
        {
            self.insert(&name, value)?;
            let guard = portable_values::attribute_guard(&name);
            return Some(format!("{{ {guard}; {text}; }}"));
        }
        let words = tokens::of(text)?;
        if matches!(words.first(), Some(Token::Word(word, _)) if word == "export") {
            return self.export(&words);
        }
        self.output = true;
        if words
            .iter()
            .any(|token| matches!(token, Token::Word(word, _) if word.contains("@J}")))
        {
            return self.json_output(&words);
        }
        shell::output_or_external(&words, &self.projected, &self.exported)
    }

    fn insert(&mut self, name: &str, value: Expression) -> Option<()> {
        if self.output
            || portable_records::special(name)
            || self.bindings.contains_key(name)
            || self.bindings.len() >= 64
        {
            return None;
        }
        self.bindings.insert(name.to_owned(), value);
        Some(())
    }

    fn declare(&mut self, decl: &declaration::Declaration<'_>) -> Option<String> {
        let value = crate::portable_eval::evaluate_mode(
            &decl.expression()?,
            &crate::portable_eval::Bindings::new(),
            &mut self.budget,
            (0, crate::portable::RuntimeChecks::Erase),
        )?;
        let ty = values::homogeneous_type(&value, 0)?;
        if !decl.type_text().is_empty()
            && crate::types::parse(decl.type_text()).ok()? != crate::types::parse(&ty).ok()?
        {
            return None;
        }
        let aliases = crate::portable_erase::Aliases::new();
        decl.portable_bash(
            Some(&value),
            crate::portable::RuntimeChecks::Erase,
            &aliases,
        )?;
        let value = values::shell_order(value);
        self.insert(decl.name(), value.clone())?;
        let projected = matches!(
            value,
            Expression::Array(_) | Expression::Record(_) | Expression::Null
        );
        let storage = if projected {
            self.projected.insert(decl.name().to_owned());
            Expression::Text(crate::portable_collections::json(&value)?)
        } else {
            value
        };
        let literal = values::literal_source(&storage)?;
        let keyword = if decl.is_const() { "const" } else { "var" };
        Some(format!("{keyword} {} = {literal}", decl.name()))
    }

    fn export(&mut self, words: &[Token]) -> Option<String> {
        let mut names = Vec::new();
        for word in words.iter().skip(1) {
            let Token::Word(name, _) = word else {
                return None;
            };
            if !self.bindings.contains_key(name) {
                return None;
            }
            self.exported.insert(name.to_owned());
            names.push(name.as_str());
        }
        if names.is_empty() {
            return None;
        }
        self.output = true;
        Some(format!("export {}", names.join(" ")))
    }

    fn json_output(&mut self, words: &[Token]) -> Option<String> {
        let [Token::Word(command, _), args @ ..] = words else {
            return None;
        };
        if command != "echo" {
            return None;
        }
        let mut missing = BTreeSet::new();
        let args = args
            .iter()
            .map(|token| {
                let Token::Word(word, _) = token else {
                    return None;
                };
                let text = values::json_word(word, &self.bindings, &mut missing)?;
                Some(declaration::single_quoted(&text))
            })
            .collect::<Option<Vec<_>>>()?;
        self.replaced_json = true;
        let rendered = format!("echo {}", args.join(" "));
        if missing.is_empty() {
            Some(rendered)
        } else {
            let guards = missing.iter().map(|name| format!(
                "case \"$(builtin declare -p {name} 2>/dev/null || :)\" in ('') ;; (*) builtin printf '%s\\n' 'Bash target: unproved JSON binding is set' >&2; builtin exit 2;; esac"
            )).collect::<Vec<_>>().join("; ");
            Some(format!("{{ {guards}; {rendered}; }}"))
        }
    }
}
