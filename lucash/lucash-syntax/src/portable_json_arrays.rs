//! Decode shallow JSON arrays as Bash data, never as shell or arithmetic code.

use crate::{portable_records, portable_values::attribute_guard};
use brush_parser::{
    ParserOptions,
    word::{Parameter, ParameterExpr, WordPiece},
};

/// Parser input scratch.
pub const TEXT: &str = "_lsh_portable_json_text";
/// Parsed scalar scratch.
pub const ITEM: &str = "_lsh_portable_json_item";
/// Numeric validation scratch.
pub const PART: &str = "_lsh_portable_json_part";

/// Fail closed for unsupported JSON input.
pub const FAIL: &str =
    "builtin printf '%s\\n' 'Bash target: unsupported JSON array input' >&2; builtin exit 2";

const TRIM: &str = r#"TEXT=${TEXT#"${TEXT%%[!$' \t\r\n']*}"}"#;

const STRING: &str = r#"case "$TEXT" in (\"*) TEXT=${TEXT#\"};; (*) FAIL;; esac;
case "$TEXT" in (*\"*) ;; (*) FAIL;; esac;
ITEM=${TEXT%%\"*};
case "$ITEM" in (*[[:cntrl:]]*|*\\*) FAIL;; esac;
TEXT=${TEXT#"$ITEM"}; TEXT=${TEXT#\"}"#;

const ATOM: &str = r#"ITEM=${TEXT%%[,$' \t\r\n']*};
ITEM=${ITEM%%\]*}; TEXT=${TEXT#"$ITEM"}"#;

const NUMBER: &str = r#"ATOM;
PART=${ITEM#-};
case "$PART" in (*.*)
case "${PART#*.}" in (''|*[!0123456789]*) FAIL;; esac;
PART=${PART%%.*};; esac;
case "$PART" in (0|[123456789]*) ;; (*) FAIL;; esac;
case "$PART" in (*[!0123456789]*) FAIL;; esac"#;

const BOOLEAN: &str =
    r#"ATOM; builtin test "$ITEM" = true || builtin test "$ITEM" = false || { FAIL; }"#;

/// Whether a declared type has scalar JSON elements that can be decoded
/// without using a secondary runtime. Escaped strings and nested JSON remain
/// unsupported and fail explicitly at the point of conversion.
pub fn supported(ty: &str) -> bool {
    element_decoder(ty).is_some()
}

fn element_decoder(ty: &str) -> Option<&'static str> {
    match ty {
        "string[]" => Some(STRING),
        "number[]" => Some(NUMBER),
        "boolean[]" => Some(BOOLEAN),
        _ => None,
    }
}

/// Whitespace trimming for the same bounded JSON text grammar.
pub fn trim_command() -> String {
    expand(TRIM)
}

/// Decode one flat object field using the array scalar grammar with an
/// object delimiter. No field key is evaluated as shell code.
pub fn object_decoder(ty: &str) -> Option<String> {
    let decoder = element_decoder(&format!("{ty}[]"))?;
    let atom = ATOM.replace(r"\]*", r"\}*");
    Some(expand(&decoder.replace("ATOM", &atom)))
}

/// A single ordinary parameter or command substitution (optionally quoted).
/// Unsupported literal JSON must continue failing at compile time.
pub fn dynamic_word(raw: &str) -> bool {
    let Ok(mut parts) = brush_parser::word::parse(raw, &ParserOptions::default()) else {
        return false;
    };
    if let [part] = parts.as_mut_slice()
        && let WordPiece::DoubleQuotedSequence(inner) = &mut part.piece
    {
        parts = std::mem::take(inner);
    }
    matches!(parts.as_slice(), [part] if matches!(&part.piece,
        WordPiece::CommandSubstitution(_) | WordPiece::BackquotedCommandSubstitution(_)
        | WordPiece::ParameterExpansion(ParameterExpr::Parameter { parameter: Parameter::Named(_) | Parameter::Positional(_), indirect: false })))
}

/// Scratch names are reserved only for explicit erasure, before translation.
pub fn has_scratch(source: &str) -> bool {
    source.contains("_lsh_portable_json_")
}

/// Convert one shell word to a freshly initialized indexed array.
pub fn binding(keyword: &str, name: &str, raw: &str, ty: &str) -> Option<String> {
    if portable_records::special(name) || !matches!(keyword, "local" | "declare" | "typeset") {
        return None;
    }
    if keyword == "local" {
        return local_repeated_binding(name, raw, ty);
    }
    binding_with_guard((keyword, name), raw, ty, &attribute_guard(name))
}

/// A previously initialized ordinary indexed local may be replaced safely.
pub fn local_repeated_binding(name: &str, raw: &str, ty: &str) -> Option<String> {
    if portable_records::special(name) {
        return None;
    }
    let guard = format!(
        "(builtin shopt -u nocasematch; case \"$(builtin declare -p {name} 2>/dev/null || :)\" in (''|'declare -- '*|'declare -x '*|'declare -a '*) ;; (*) builtin exit 2;; esac) || {{ {FAIL}; }}"
    );
    binding_with_guard(("local", name), raw, ty, &guard)
}

fn binding_with_guard(
    (keyword, name): (&str, &str),
    raw: &str,
    ty: &str,
    guard: &str,
) -> Option<String> {
    let decoder = element_decoder(ty)?.replace("ATOM", ATOM);
    let decoder = expand(&decoder);
    let trim = expand(TRIM);
    let scratch = scratch_declaration(keyword, raw);
    let parser = format!(
        r#"{trim}; case "${{{TEXT}}}" in (\[*) {TEXT}=${{{TEXT}#?}};; (*) {FAIL};; esac;
{trim}; case "${{{TEXT}}}" in (\]*) {TEXT}=${{{TEXT}#?}};; (*)
while builtin :; do {trim}; {decoder}; {name}+=("${{{ITEM}}}"); {trim};
case "${{{TEXT}}}" in (\]*) {TEXT}=${{{TEXT}#?}}; break;; (,*) {TEXT}=${{{TEXT}#?}};; (*) {FAIL};; esac; done;; esac;
{trim}; case "${{{TEXT}}}" in ('') ;; (*) {FAIL};; esac"#
    );
    Some(format!(
        "{{ {scratch}; builtin test \"${{#{TEXT}}}\" -le 65536 || {{ {FAIL}; }}; {guard}; builtin {keyword} -a {name} || builtin exit 2; {name}=(); {}; builtin unset {TEXT} {ITEM} {PART} || builtin exit 2; }}",
        parser.replace('\n', " ")
    ))
}

/// Capture a single shell assignment word under scratch attribute guards.
pub fn scratch_declaration(keyword: &str, raw: &str) -> String {
    let guards = [TEXT, ITEM, PART]
        .iter()
        .map(|name| {
            format!(
                "(builtin shopt -u nocasematch; case \"$(builtin declare -p {name} 2>/dev/null || :)\" in (''|'declare -- {name}'|'declare -- {name}='*) ;; (*) builtin exit 2;; esac) || {{ {FAIL}; }}"
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    format!(
        "{guards}; builtin {keyword} {TEXT}='' {ITEM}='' {PART}='' || builtin exit 2; {TEXT}={raw} || builtin exit 2"
    )
}

fn expand(template: &str) -> String {
    template
        .replace("FAIL", FAIL)
        .replace("TEXT", TEXT)
        .replace("ITEM", ITEM)
        .replace("PART", PART)
        .replace('\n', " ")
}
