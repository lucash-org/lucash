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

pub(super) fn local_fields(name: &str, ty: &str, source: &str) -> Option<Fields> {
    if let Some(fields) = object_fields(ty) {
        return Some(fields);
    }
    let Type::Record(key_type, value) = types::parse(ty).ok()? else {
        return None;
    };
    if *key_type != Type::String {
        return None;
    }
    let value_type = primitive(&value.to_string())?;
    let prefix = format!("${{{name}[");
    let mut fields = Fields::new();
    for tail in source.split(&prefix).skip(1) {
        let (key, _) = tail.split_once("]}")?;
        signature::identifier(key)?;
        fields.insert(key.to_owned(), value_type.clone());
    }
    (!fields.is_empty() && fields.len() <= 32).then_some(fields)
}
