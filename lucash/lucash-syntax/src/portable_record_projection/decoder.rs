//! Flat JSON objects whose only observable representation is literal fields.

use std::collections::BTreeMap;

use crate::{
    declaration::single_quoted, portable_json_arrays as json, portable_values::attribute_guard,
};

const KEY: &str = "_lsh_portable_json_key";

pub(super) type Fields = BTreeMap<String, String>;

pub(super) enum RecordShape<'a> {
    Object(&'a Fields),
    OpenRecord {
        fields: &'a Fields,
        value_type: &'a str,
    },
}

impl<'a> RecordShape<'a> {
    const fn fields(&self) -> &'a Fields {
        match self {
            Self::Object(fields) | Self::OpenRecord { fields, .. } => fields,
        }
    }
}

pub(super) fn field_name(record: &str, field: &str) -> String {
    format!("_lsh_portable_json_field_{}_{record}_{field}", record.len())
}

fn seen_name(record: &str, field: &str) -> String {
    format!("_lsh_portable_json_seen_{}_{record}_{field}", record.len())
}

pub(super) fn binding(name: &str, raw: &str, shape: &RecordShape<'_>) -> Option<String> {
    use json::{FAIL, ITEM, PART, TEXT};
    let fields = shape.fields();
    let trim = json::trim_command();
    let scratch = json::scratch_declaration("local", raw);
    let (locals, cleanup) = locals(name, fields);
    let branches = branches(name, shape)?;
    let checks = match shape {
        RecordShape::Object(_) => {
            let tests = fields
                .keys()
                .map(|field| {
                    let seen = seen_name(name, field);
                    format!("builtin test \"${{{seen}}}\" = yes || {{ {FAIL}; }}")
                })
                .collect::<Vec<_>>()
                .join("; ");
            format!("{tests}; ")
        }
        RecordShape::OpenRecord { .. } => String::new(),
    };
    let string = json::object_decoder("string")?;
    let key_guard = attribute_guard(KEY);
    let parser = format!(
        r#"{trim}; case "${{{TEXT}}}" in (\{{*) {TEXT}=${{{TEXT}#?}};; (*) {FAIL};; esac;
{trim}; case "${{{TEXT}}}" in (\}}*) {TEXT}=${{{TEXT}#?}};; (*)
while builtin :; do {trim}; {string}; {KEY}=${{{ITEM}}}; {trim};
case "${{{TEXT}}}" in (:*) {TEXT}=${{{TEXT}#?}};; (*) {FAIL};; esac; {trim};
{branches};
{trim}; case "${{{TEXT}}}" in (\}}*) {TEXT}=${{{TEXT}#?}}; break;; (,*) {TEXT}=${{{TEXT}#?}};; (*) {FAIL};; esac; done;; esac;
{trim}; case "${{{TEXT}}}" in ('') ;; (*) {FAIL};; esac; {checks}"#
    );
    Some(format!(
        "{{ {scratch}; builtin test \"${{#{TEXT}}}\" -le 65536 || {{ {FAIL}; }}; {key_guard}; builtin local {KEY}='' || builtin exit 2; {locals}; {}builtin unset {TEXT} {ITEM} {PART} {KEY} {cleanup} || builtin exit 2; }}",
        parser.replace('\n', " ")
    ))
}

fn locals(name: &str, fields: &Fields) -> (String, String) {
    let mut declarations = Vec::new();
    let mut cleanup = Vec::new();
    for field in fields.keys() {
        let target = field_name(name, field);
        let seen = seen_name(name, field);
        declarations.push(format!(
            "{}; {}; builtin local {target}='' {seen}='' || builtin exit 2",
            attribute_guard(&target),
            attribute_guard(&seen)
        ));
        cleanup.push(seen);
    }
    (declarations.join("; "), cleanup.join(" "))
}

fn branches(name: &str, shape: &RecordShape<'_>) -> Option<String> {
    let mut parts = Vec::new();
    for (field, ty) in shape.fields() {
        let target = field_name(name, field);
        let seen = seen_name(name, field);
        let decoder = json::object_decoder(ty)?;
        let key = single_quoted(field);
        let keyword = if parts.is_empty() { "if" } else { "elif" };
        parts.push(format!(
            "{keyword} builtin test \"${{{}}}\" = {key}; then builtin test \"${{{seen}}}\" != yes || {{ {}; }}; {decoder}; {target}=\"${{{}}}\"; {seen}=yes",
            KEY, json::FAIL, json::ITEM
        ));
    }
    let fallback = match shape {
        RecordShape::Object(_) => json::FAIL.to_owned(),
        RecordShape::OpenRecord { value_type, .. } => json::object_decoder(value_type)?,
    };
    parts.push(format!("else {fallback}; fi"));
    Some(parts.join("; "))
}
