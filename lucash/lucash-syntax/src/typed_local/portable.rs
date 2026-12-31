//! Lowering of typed declaration commands for standalone Bash.

use super::{TypedLocal, is_one_word};

/// The kind of generated local declaration.
#[derive(Clone, Copy)]
pub enum PortableLocal {
    /// An ordinary scalar declaration.
    Scalar,
    /// An indexed array declaration.
    Array,
    /// An associative record declaration.
    Record,
    /// A scalar declaration with an exact previous-status initializer.
    Status,
}

impl TypedLocal<'_> {
    /// The ordinary Bash declaration, when no value conversion is necessary.
    pub(crate) fn portable_bash(
        &self,
        checks: crate::portable::RuntimeChecks,
        aliases: &crate::portable_erase::Aliases,
    ) -> Option<(PortableLocal, String)> {
        use crate::portable_values::{guarded_declaration, status_binding, trim_numeric_binding};
        let ty = crate::portable_erase::resolved(self.type_text, aliases);
        let numeric = checks.erased()
            && matches!(ty.as_str(), "number" | "integer")
            && self.keyword != "readonly"
            && !crate::portable_prefix::special(self.name);
        if numeric && let Some(binding) = status_binding(self.keyword, self.name, self.value) {
            return Some((PortableLocal::Status, format!("{}{binding}", self.indent)));
        }
        if checks.erased()
            && self.keyword != "readonly"
            && let Some(words) = self
                .value
                .and_then(|raw| crate::portable_collections::literal_json_record(raw, &ty))
        {
            let guarded = crate::portable_records::guarded_record(
                self.name,
                &words,
                crate::portable_records::RecordBinding::Mutable,
            )?;
            return Some((PortableLocal::Record, format!("{}{guarded}", self.indent)));
        }
        if checks.erased()
            && let Some(binding) = self.dynamic_json_array(&ty)
        {
            return Some((PortableLocal::Array, format!("{}{binding}", self.indent)));
        }
        let (array, command) = self.portable_command(checks, aliases)?;
        let command = if numeric && self.value.is_some() {
            trim_numeric_binding(self.name, &command)
        } else {
            command
        };
        let guarded = guarded_declaration(self.name, &command);
        let kind = if array {
            PortableLocal::Array
        } else {
            PortableLocal::Scalar
        };
        Some((kind, format!("{}{guarded}", self.indent)))
    }

    fn dynamic_json_array(&self, ty: &str) -> Option<String> {
        let raw = self.value?;
        if crate::portable_values::reads_status(raw)
            || !crate::portable_json_arrays::dynamic_word(raw)
            || !crate::portable_json_arrays::supported(ty)
        {
            return None;
        }
        crate::portable_json_arrays::binding(self.keyword, self.name, raw, ty)
    }

    fn portable_command(
        &self,
        checks: crate::portable::RuntimeChecks,
        aliases: &crate::portable_erase::Aliases,
    ) -> Option<(bool, String)> {
        if checks.erased() && self.keyword != "readonly" {
            if let Some(command) = self.nullable_literal(aliases) {
                return Some((false, command));
            }
            let ty = crate::portable_erase::resolved(self.type_text, aliases);
            if let Some(array) = self
                .value
                .and_then(|raw| crate::portable_collections::literal_json_array(raw, &ty))
            {
                return Some((true, format!("{} -a {}={array}", self.keyword, self.name)));
            }
        }
        if !(self.portable_type()
            || (checks.erased() && crate::portable_erase::primitive_alias(self.type_text, aliases)))
            || self.value.is_some_and(|value| {
                value.starts_with('(')
                    || !is_one_word(value)
                    || crate::portable_values::reads_status(value)
            })
        {
            return None;
        }
        Some((
            false,
            self.value.map_or_else(
                || format!("{} {}", self.keyword, self.name),
                |value| format!("{} {}={value}", self.keyword, self.name),
            ),
        ))
    }

    fn nullable_literal(&self, aliases: &crate::portable_erase::Aliases) -> Option<String> {
        use crate::types::Type;
        let ty =
            crate::types::parse(&crate::portable_erase::resolved(self.type_text, aliases)).ok()?;
        let members = ty.members();
        if members.iter().any(Type::accepts_all_text)
            || !members.contains(&Type::Null)
            || !members.iter().all(|member| {
                matches!(
                    member,
                    Type::Null | Type::Number | Type::Integer | Type::Boolean
                )
            })
            || !matches!(self.value?, "null" | "''" | "\"\"")
        {
            return None;
        }
        Some(format!("{} {}=''", self.keyword, self.name))
    }

    fn portable_type(&self) -> bool {
        if matches!(self.type_text, "string" | "any" | "unknown") {
            return true;
        }
        if self.keyword != "readonly" {
            return false;
        }
        self.value.is_some_and(|value| match self.type_text {
            "number" => crate::types::is_number(value),
            "integer" => crate::types::is_integer(value),
            "boolean" => matches!(value, "true" | "false"),
            _ => false,
        })
    }
}
