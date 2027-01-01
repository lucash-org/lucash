//! A sealed expression-call subset with real in-process Bash function calls.
//! Only a proved final echo is captured in a subshell, never the function
//! itself. Global assignments and short-circuit ordering remain observable.

mod evaluate;
mod function;
mod shell;

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    declaration, expression::Expression, portable_boundary::shell::assignment,
    portable_record_projection::safe_function, portable_records, portable_values::attribute_guard,
    signature,
};

use evaluate::{Emitter, Kind};
use function::{Active, Function};

const CAPTURE: &str = "_lsh_portable_json_call_capture";
const FAIL: &str =
    "builtin printf '%s\\n' 'Bash target: unsupported expression call value' >&2; builtin exit 2";

#[derive(Default)]
struct Program {
    functions: BTreeMap<String, Function>,
    active: Option<Active>,
    globals: BTreeSet<String>,
    constants: BTreeSet<String>,
    params: BTreeSet<String>,
    next_slot: usize,
    calls: usize,
}

/// Lower only a complete source proved within this limited effect model.
/// The generic emitted-Bash checker still verifies the resulting program.
pub fn rewrite(source: &str) -> Option<String> {
    if source.len() > 65536 || !source.contains("function ") || !source.contains("const ") {
        return None;
    }
    let mut state = Program::default();
    let mut length = 0usize;
    let lines = source
        .lines()
        .map(|line| {
            let lowered = state.line(line)?;
            length = length.saturating_add(lowered.len());
            (length <= 1_048_576).then_some(lowered)
        })
        .collect::<Option<Vec<_>>>()?;
    if state.active.is_some() || state.calls == 0 {
        return None;
    }
    let newline = if source.ends_with('\n') { "\n" } else { "" };
    Some(format!("{}{newline}", lines.join("\n")))
}

impl Program {
    fn line(&mut self, original: &str) -> Option<String> {
        let text = original.trim();
        if text.is_empty() || text.starts_with('#') {
            return Some(original.to_owned());
        }
        if self.active.is_some() {
            return self.function_line(text);
        }
        if let Some(signature) = signature::parse(text) {
            return self.open_function(text, &signature);
        }
        if let Some(decl) = declaration::parse(text) {
            return self.declare(&decl);
        }
        if let Some((name, Expression::Text(value))) = assignment(text) {
            self.fresh(&name)?;
            self.globals.insert(name.clone());
            return Some(format!(
                "{{ {}; {name}={}; }}",
                attribute_guard(&name),
                declaration::single_quoted(&value)
            ));
        }
        let names = self.globals.union(&self.constants).cloned().collect();
        shell::echo(text, &names).map(|args| format!("echo {args}"))
    }

    fn fresh(&self, name: &str) -> Option<()> {
        signature::identifier(name)?;
        if portable_records::special(name)
            || self.globals.contains(name)
            || self.constants.contains(name)
            || self.functions.contains_key(name)
        {
            return None;
        }
        Some(())
    }

    fn open_function(
        &mut self,
        _text: &str,
        signature: &signature::Signature<'_>,
    ) -> Option<String> {
        if !signature.body().trim().is_empty() {
            return None;
        }
        let name = signature.name();
        self.fresh(name)?;
        safe_function(name)?;
        let kind = Kind::from_type(signature.return_type())?;
        let params = signature.parameter_records();
        let mut names = BTreeSet::new();
        let mut bindings = Vec::new();
        for (parameter, position) in params.iter().zip(1..) {
            let target = &parameter.name;
            if parameter.kind != "required"
                || parameter.type_text != "string"
                || self.globals.contains(target)
                || self.constants.contains(target)
                || portable_records::special(target)
                || !names.insert(target.to_owned())
            {
                return None;
            }
            bindings.push(format!(
                "{}; builtin local {target}=\"${{{position}}}\" || builtin exit 2",
                attribute_guard(target)
            ));
        }
        self.params.extend(names.iter().cloned());
        self.active = Some(Active::new(name, kind, names));
        let binds = bindings.join("; ");
        let suffix = if binds.is_empty() { "" } else { ";" };
        Some(format!(
            "function {} {{ {binds}{suffix}",
            internal_function(name)
        ))
    }

    fn function_line(&mut self, text: &str) -> Option<String> {
        if text == "}" {
            let active = self.active.take()?;
            let (name, function) = active.finish()?;
            self.functions.insert(name, function);
            return Some(text.to_owned());
        }
        self.active.as_mut()?.line(text, &self.globals)
    }

    fn declare(&mut self, decl: &declaration::Declaration<'_>) -> Option<String> {
        if !decl.is_const() || !decl.type_text().is_empty() || self.params.contains(decl.name()) {
            return None;
        }
        self.fresh(decl.name())?;
        let expression = decl.expression()?;
        let mut emitter = Emitter::new(&self.functions, self.next_slot);
        let result = emitter.expression(&expression, 0)?;
        self.next_slot = emitter.next_slot();
        self.calls += emitter.calls();
        let name = decl.name();
        self.constants.insert(name.to_owned());
        Some(format!(
            "{{ {}; {}; builtin declare -r {name}=\"${{{}}}\" || builtin exit 2; }}",
            result.code,
            attribute_guard(name),
            result.slot
        ))
    }
}

fn internal_function(name: &str) -> String {
    format!("_lsh_portable_json_function_{name}")
}
