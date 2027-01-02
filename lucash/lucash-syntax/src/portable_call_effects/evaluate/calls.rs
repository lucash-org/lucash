//! Direct function invocation and literal-format printf expression calls.

use super::super::CAPTURE;
use super::{Emitter, Kind, Value};
use crate::{
    declaration::single_quoted, expression::Expression, portable_record_projection::increment,
    portable_values::attribute_guard,
};

impl Emitter<'_> {
    pub(super) fn call(&mut self, name: &str, args: &[Expression], depth: usize) -> Option<Value> {
        if name == "printf" {
            return self.printf(args, depth);
        }
        let function = self.functions.get(name)?;
        if function.arity != args.len() {
            return None;
        }
        let kind = function.kind;
        let values = args
            .iter()
            .map(|expr| self.expression(expr, depth))
            .collect::<Option<Vec<_>>>()?;
        let (code, arguments) = arguments(&values);
        let init = self.slot(kind)?;
        let command = format!("{} {arguments}", super::super::internal_function(name));
        let body = match kind {
            Kind::Boolean => format!(
                "if {command}; then {}=true; else {}=false; fi",
                init.slot, init.slot
            ),
            Kind::Text | Kind::Number => {
                let guard = attribute_guard(CAPTURE);
                let validate = if kind == Kind::Number {
                    format!("; {}", increment::guard_decimal(&init.slot))
                } else {
                    String::new()
                };
                format!(
                    "{guard}; {CAPTURE}=''; {command}; {}=\"${{{CAPTURE}}}\"{validate}",
                    init.slot
                )
            }
        };
        self.calls += 1;
        Some(Value {
            code: format!("{code}{}; {body}", init.code),
            ..init
        })
    }

    fn printf(&mut self, args: &[Expression], depth: usize) -> Option<Value> {
        let [Expression::Text(format), rest @ ..] = args else {
            return None;
        };
        if !valid_format(format) {
            return None;
        }
        let values = rest
            .iter()
            .flat_map(|expr| {
                if let Expression::Array(items) = expr {
                    items.as_slice()
                } else {
                    std::slice::from_ref(expr)
                }
            })
            .map(|expr| self.expression(expr, depth))
            .collect::<Option<Vec<_>>>()?;
        let (code, arguments) = arguments(&values);
        let init = self.slot(Kind::Text)?;
        let format = single_quoted(format);
        let slot = &init.slot;
        self.calls += 1;
        Some(Value {
            code: format!(
                "{code}{}; builtin printf -v {slot} {format} {arguments} || builtin exit 2; while builtin :; do case \"${{{slot}}}\" in (*$'\\n') {slot}=${{{slot}%?}};; (*) break;; esac; done",
                init.code
            ),
            ..init
        })
    }
}

fn arguments(values: &[Value]) -> (String, String) {
    let mut code = String::new();
    let mut arguments = Vec::new();
    for value in values {
        code.push_str(&value.code);
        code.push_str("; ");
        arguments.push(format!("\"${{{}}}\"", value.slot));
    }
    (code, arguments.join(" "))
}

fn valid_format(format: &str) -> bool {
    if format.starts_with('-') || format.contains('\\') || format.chars().any(char::is_control) {
        return false;
    }
    let mut chars = format.chars();
    while let Some(ch) = chars.next() {
        if ch == '%' && !matches!(chars.next(), Some('s' | '%')) {
            return false;
        }
    }
    true
}
