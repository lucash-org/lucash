//! Erased and checked standalone Bash function signatures.

use super::{Parameter, Signature};

impl Signature<'_> {
    /// Emits a plain Bash signature; rejects required conversion unless erased.
    /// Fresh locals shadow outer attributes and binding failures exit 2.
    pub(crate) fn portable_bash(
        &self,
        checks: crate::portable::RuntimeChecks,
        aliases: &crate::portable_erase::Aliases,
    ) -> Option<String> {
        if self
            .parameters
            .iter()
            .zip(1..)
            .any(|(parameter, position)| {
                parameter.to_check(self.name, position).is_some()
                    && !(checks.erased()
                        && (crate::portable_erase::primitive_alias(&parameter.type_text, aliases)
                            || json_array_parameter(parameter, aliases)))
            })
        {
            return None;
        }
        if self.parameters.is_empty() {
            return Some(format!(
                "{}function {} {{{}",
                self.indent, self.name, self.body
            ));
        }
        let binding_command = if checks.erased()
            && self
                .parameters
                .iter()
                .any(|parameter| json_array_parameter(parameter, aliases))
        {
            self.portable_bindings(aliases)?
        } else {
            format!("{} || builtin exit 2;", self.binding_command())
        };
        Some(format!(
            "{}function {} {{ {binding_command}{}",
            self.indent, self.name, self.body
        ))
    }

    fn portable_bindings(&self, aliases: &crate::portable_erase::Aliases) -> Option<String> {
        if self
            .parameters
            .iter()
            .any(|parameter| parameter.kind() != "required")
        {
            return None;
        }
        self.parameters
            .iter()
            .zip(1..)
            .map(|(parameter, position)| {
                if json_array_parameter(parameter, aliases) {
                    let ty = crate::portable_erase::resolved(&parameter.type_text, aliases);
                    let raw = format!("\"${{{position}}}\"");
                    Some(format!(
                        "{};",
                        crate::portable_json_arrays::binding("local", parameter.name, &raw, &ty)?
                    ))
                } else {
                    Some(format!(
                        "local {} || builtin exit 2;",
                        parameter.to_binding(position)
                    ))
                }
            })
            .collect()
    }

    pub(crate) fn json_array_parameters(
        &self,
        aliases: &crate::portable_erase::Aliases,
    ) -> Vec<String> {
        self.parameters
            .iter()
            .filter(|parameter| json_array_parameter(parameter, aliases))
            .map(|parameter| parameter.name.to_owned())
            .collect()
    }
}

fn json_array_parameter(
    parameter: &Parameter<'_>,
    aliases: &crate::portable_erase::Aliases,
) -> bool {
    parameter.kind() == "required"
        && crate::portable_json_arrays::supported(&crate::portable_erase::resolved(
            &parameter.type_text,
            aliases,
        ))
}
