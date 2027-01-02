//! Closed scalar record field shapes.

use super::decoder::Fields;
use crate::{
    signature,
    types::{self, Type},
};

pub(super) fn primitive(ty: &str) -> Option<String> {
    matches!(ty, "string" | "number" | "boolean").then(|| ty.to_owned())
}

pub(super) fn object_fields(ty: &str) -> Option<Fields> {
    let Type::Object(fields) = types::parse(ty).ok()? else {
        return None;
    };
    let mut result = Fields::new();
    if fields.is_empty() || fields.len() > 32 {
        return None;
    }
    for field in fields {
        signature::identifier(&field.name)?;
        if field.optional
            || result
                .insert(field.name, primitive(&field.value.to_string())?)
                .is_some()
        {
            return None;
        }
    }
    Some(result)
}

use brush_parser::{
    ParserOptions, Token,
    word::{Parameter, ParameterExpr, WordPiece},
};

pub(super) fn local_shape(name: &str, ty: &str, source: &str) -> Option<(Fields, Option<String>)> {
    if let Some(fields) = object_fields(ty) {
        return Some((fields, None));
    }
    let Type::Record(key_type, value) = types::parse(ty).ok()? else {
        return None;
    };
    if *key_type != Type::String {
        return None;
    }
    let value_type = primitive(&value.to_string())?;
    let mut fields = Fields::new();
    for line in source.lines() {
        let Some(words) = crate::tokens::of(line.trim()) else {
            continue;
        };
        if !matches!(words.first(), Some(Token::Word(cmd, _)) if cmd == "echo") {
            continue;
        }
        collect_echo_fields(&words, name, &value_type, &mut fields)?;
    }
    (!fields.is_empty() && fields.len() <= 32).then_some((fields, Some(value_type)))
}

fn collect_echo_fields(
    words: &[Token],
    name: &str,
    value_type: &str,
    fields: &mut Fields,
) -> Option<()> {
    for token in words.iter().skip(1) {
        let Token::Word(raw, _) = token else {
            continue;
        };
        let Ok(parts) = brush_parser::word::parse(raw, &ParserOptions::default()) else {
            continue;
        };
        let [part] = parts.as_slice() else {
            continue;
        };
        let WordPiece::DoubleQuotedSequence(inner) = &part.piece else {
            continue;
        };
        for piece in inner {
            if let WordPiece::ParameterExpansion(ParameterExpr::Parameter {
                parameter: Parameter::NamedWithIndex { name: var, index },
                indirect: false,
            }) = &piece.piece
                && var == name
            {
                signature::identifier(index)?;
                fields.insert(index.clone(), value_type.to_owned());
            }
        }
    }
    Some(())
}

const UNSAFE_FUNCTIONS: &[&str] = &[
    "alias",
    "break",
    "builtin",
    "case",
    "command",
    "const",
    "continue",
    "coproc",
    "declare",
    "do",
    "done",
    "echo",
    "elif",
    "else",
    "enable",
    "esac",
    "eval",
    "exec",
    "exit",
    "export",
    "false",
    "fi",
    "for",
    "function",
    "if",
    "import",
    "in",
    "local",
    "mapfile",
    "needs",
    "printf",
    "read",
    "readarray",
    "readonly",
    "return",
    "select",
    "set",
    "shift",
    "shopt",
    "source",
    "test",
    "then",
    "time",
    "trap",
    "true",
    "type",
    "typeset",
    "unalias",
    "unset",
    "until",
    "var",
    "while",
];

/// A function name that cannot shadow the sealed subset's builtins or keywords.
pub fn safe_function(name: &str) -> Option<()> {
    signature::identifier(name)?;
    if crate::portable_records::special(name) || UNSAFE_FUNCTIONS.contains(&name) {
        return None;
    }
    Some(())
}
