//! Values that can lower to ordinary Bash assignments without a runtime.

use crate::{
    declaration::single_quoted,
    expression::{Expression, TemplatePart},
    portable_constants::{self, Constant},
};

/// A value that can be stored without recreating the Lucash evaluator.
/// Strict mode preserves assignment checks; erasure allows raw primitive
/// template values and mutable literal arrays.
pub fn literal(
    expression: &Expression,
    ty: &str,
    keyword: &str,
    checks: crate::portable::RuntimeChecks,
) -> Option<(bool, String)> {
    if matches!(ty, "" | "string") || (checks.erased() && crate::portable_erase::primitive(ty)) {
        if let Some(value) = literal_text(expression) {
            return Some((false, value));
        }
        if let Expression::Template(parts) = expression {
            return Some((false, template(parts)?));
        }
    }
    if keyword == "const" || checks.erased() {
        constant(expression, ty).or_else(|| {
            checks
                .erased()
                .then(|| crate::portable_collections::nested_array(expression, ty))
                .flatten()
        })
    } else {
        None
    }
}

fn constant(expression: &Expression, ty: &str) -> Option<(bool, String)> {
    if let Expression::Array(items) = expression {
        let element_type = ty
            .strip_suffix("[]")
            .or_else(|| ty.is_empty().then_some(""))?;
        if !matches!(
            element_type,
            "" | "string" | "number" | "integer" | "boolean"
        ) {
            return None;
        }
        let values = items
            .iter()
            .map(|item| portable_constants::fold(item, 0))
            .collect::<Option<Vec<_>>>()?;
        if element_type.is_empty()
            && values
                .iter()
                .zip(values.iter().skip(1))
                .any(|(left, right)| std::mem::discriminant(left) != std::mem::discriminant(right))
        {
            return None;
        }
        let words = values
            .iter()
            .map(|item| array_element(item, element_type))
            .collect::<Option<Vec<_>>>()?;
        return Some((true, format!("({})", words.join(" "))));
    }
    portable_constants::assignment(expression, ty)
}

/// Bash 3.2 corrupts `\x01` and `\x7f` inside indexed array literals.
fn array_element(value: &Constant, ty: &str) -> Option<String> {
    if !value.matches(ty) || *value == Constant::Null {
        return None;
    }
    let text = value.text();
    (!text.contains(['\0', '\x01', '\x7f'])).then(|| single_quoted(&text))
}

/// A quoted Bash word for one literal string.
pub fn literal_text(expression: &Expression) -> Option<String> {
    let Expression::Text(text) = expression else {
        return None;
    };
    (!text.contains('\0')).then(|| single_quoted(text))
}

fn template(parts: &[TemplatePart]) -> Option<String> {
    let words = parts
        .iter()
        .map(|part| match part {
            TemplatePart::Text(text) => (!text.contains('\0')).then(|| single_quoted(text)),
            TemplatePart::Name(name) => Some(format!("\"${{{name}-}}\"")),
            TemplatePart::Expression(expression) => {
                let text = portable_constants::fold(expression, 0)?.text();
                (!text.contains('\0')).then(|| single_quoted(&text))
            }
            TemplatePart::Command(command) => {
                (!command.contains('\0')).then(|| format!("\"$({command})\""))
            }
        })
        .collect::<Option<Vec<_>>>()?;
    Some(words.join(""))
}

/// Refuse an attributed Bash variable rather than accidentally interpreting a
/// text value as arithmetic, indexing an inherited array, or following a
/// nameref. An unset name, an ordinary scalar, or a plain exported scalar is
/// safe. Balanced case patterns keep process substitutions valid on Bash 3.2.
pub fn attribute_guard(name: &str) -> String {
    let message = single_quoted(&format!(
        "Bash target: {name} has unsupported shell attributes"
    ));
    format!(
        "case \"$(builtin declare -p {name} 2>/dev/null || :)\" in (''|'declare -- '*|'declare -x '*) ;; (*) builtin printf '%s\\n' {message} >&2; builtin exit 2;; esac"
    )
}

/// Like `attribute_guard`, but permits readonly scalars (`const`/`readonly`)
/// when the variable is only read (such as in a condition).
pub fn readable_scalar_guard(name: &str) -> String {
    let message = single_quoted(&format!(
        "Bash target: {name} has unsupported shell attributes"
    ));
    format!(
        "(builtin shopt -u nocasematch; case \"$(builtin declare -p {name} 2>/dev/null || :)\" in (''|'declare -- '*|'declare -x '*|'declare -r '*|'declare -rx '*|'declare -xr '*) ;; (*) builtin exit 2;; esac) || {{ builtin printf '%s\\n' {message} >&2; builtin exit 2; }}"
    )
}

/// A guarded declaration remains a single shell command in pipelines and
/// AND/OR lists.
pub fn guarded_declaration(name: &str, command: &str) -> String {
    let guard = attribute_guard(name);
    format!("{{ {guard}; {command}; }}")
}

/// Capture an exact status initializer before evaluating the guard. The
/// substitution changes only its own positional arguments and produces a
/// single literal-name assignment. A failed guard gives no assignment and
/// the empty declaration argument then aborts rather than mutating a name.
pub fn status_binding(keyword: &str, name: &str, value: Option<&str>) -> Option<String> {
    if !matches!(value?, "$?" | "\"$?\"" | "${?}" | "\"${?}\"") {
        return None;
    }
    let guard = attribute_guard(name);
    Some(format!(
        "{{ builtin {keyword} \"$(builtin set -- \"$?\"; {guard}; builtin printf '{name}=%s' \"$1\")\" || builtin exit 2; }}",
    ))
}

/// Preserve ASCII whitespace conversion at an erased numeric declaration,
/// without invoking arithmetic evaluation or changing following assignments.
pub fn trim_numeric_binding(name: &str, command: &str) -> String {
    let whitespace = "$' \\t\\r\\n\\v\\f'";
    let head = format!("${{{name}%%[!{whitespace}]*}}");
    let tail = format!("${{{name}##*[!{whitespace}]}}");
    format!(
        "{command}; case \"$?\" in (0) {name}=${{{name}#\"{head}\"}}; {name}=${{{name}%\"{tail}\"}};; (*) builtin exit 2;; esac"
    )
}

/// A generated guard changes preceding-command state. Do not lower values
/// that directly refer to that state.
pub fn reads_status(text: &str) -> bool {
    let direct = [
        "$?",
        "${?",
        "PIPESTATUS",
        "BASH_COMMAND",
        "BASH_LINENO",
        "LINENO",
    ]
    .iter()
    .any(|name| text.contains(name));
    direct || reads_last_argument(text)
}

fn reads_last_argument(text: &str) -> bool {
    ["$_", "${_"].iter().any(|prefix| {
        text.match_indices(prefix).any(|(offset, _)| {
            let after = text.get(offset + prefix.len()..).unwrap_or_default();
            !after
                .chars()
                .next()
                .is_some_and(|ch| ch == '_' || ch.is_ascii_alphanumeric())
        })
    })
}

/// Rewrites standard Lucash shebangs to `#!/usr/bin/env bash` and rejects
/// unsupported Lucash shebangs while leaving non-Lucash shebangs untouched.
pub fn rewrite_shebang(text: &str, line: usize) -> Result<Option<String>, crate::portable::Error> {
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
        return Err(crate::portable::Error::at(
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
