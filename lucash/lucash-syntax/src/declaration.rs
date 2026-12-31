//! Declarations: `const name: type = expression` and `var name: type = expression`.

use crate::signature::identifier;

/// A `const` or `var` declaration on one line.
pub struct Declaration<'source> {
    indent: &'source str,
    keyword: &'source str,
    name: &'source str,
    type_text: &'source str,
    expression: &'source str,
}

/// Storage used by a standalone Bash declaration.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PortableStorage {
    /// A scalar declaration.
    Scalar,
    /// An indexed array declaration.
    Array,
    /// An associative record declaration.
    Record,
}

impl Declaration<'_> {
    /// Returns the declared name.
    pub const fn name(&self) -> &str {
        self.name
    }

    /// Returns the text of the declared type, or empty text without one.
    pub const fn type_text(&self) -> &str {
        self.type_text
    }

    /// Returns whether this is a `const` declaration.
    pub(crate) const fn is_const(&self) -> bool {
        self.keyword.len() == 5
    }

    /// Parse the value expression of this declaration.
    pub(crate) fn expression(&self) -> Option<crate::expression::Expression> {
        crate::expression::parse(self.expression).ok()
    }

    /// Lower the declaration using an already folded immutable prefix value,
    /// if one was proven, otherwise lower the original expression.
    pub(crate) fn portable_bash(
        &self,
        folded: Option<&crate::expression::Expression>,
        checks: crate::portable::RuntimeChecks,
        aliases: &crate::portable_erase::Aliases,
    ) -> Option<(PortableStorage, String)> {
        let parsed = self.expression()?;
        let expression = folded.unwrap_or(&parsed);
        if matches!(parsed, crate::expression::Expression::Template(_))
            && crate::portable_values::reads_status(self.expression)
        {
            return None;
        }
        let ty = if checks.erased() {
            crate::portable_erase::resolved(self.type_text, aliases)
        } else {
            self.type_text.to_owned()
        };
        if checks.erased()
            && let Some(record) = self.portable_record(expression, &ty)
        {
            return Some((PortableStorage::Record, record));
        }
        let (array, value) =
            crate::portable_values::literal(expression, &ty, self.keyword, checks)?;
        let flags = match (self.keyword, array) {
            ("const", true) => "-ar ",
            ("const", false) => "-r ",
            (_, false) => "",
            (_, true) if checks.erased() => "-a ",
            (_, true) => return None,
        };
        let command = format!("declare {flags}{}={value}", self.name);
        let guarded = crate::portable_values::guarded_declaration(self.name, &command);
        Some((
            if array {
                PortableStorage::Array
            } else {
                PortableStorage::Scalar
            },
            format!("{}{guarded}", self.indent),
        ))
    }

    fn portable_record(
        &self,
        expression: &crate::expression::Expression,
        ty: &str,
    ) -> Option<String> {
        use crate::portable_records::RecordBinding;
        let words = crate::portable_collections::closed_record(expression, ty)?;
        let binding = if self.is_const() {
            RecordBinding::Readonly
        } else {
            RecordBinding::Mutable
        };
        let guarded = crate::portable_records::guarded_record(self.name, &words, binding)?;
        Some(format!("{}{guarded}", self.indent))
    }

    /// Returns the bash line that calls the declare builtin.
    pub fn to_bash(&self) -> String {
        format!(
            "{}__lucash_declare {} {} {} {} \"${{BASH_SOURCE[0]:-$0}}\" \"$LINENO\"",
            self.indent,
            self.keyword,
            self.name,
            single_quoted(self.type_text),
            single_quoted(self.expression)
        )
    }
}

/// Parses a line that holds a declaration. Returns `None` for any other line,
/// including a command named `const` or `var` without an assignment.
pub fn parse(line: &str) -> Option<Declaration<'_>> {
    let text = line.trim_start();
    let indent = line.strip_suffix(text)?;
    let (keyword, rest) = text.split_once(' ')?;
    if keyword != "const" && keyword != "var" {
        return None;
    }
    let (target, expression) = rest.split_once('=')?;
    let (name, type_text) = target
        .split_once(':')
        .map_or((target, ""), |(name, type_text)| (name, type_text.trim()));
    Some(Declaration {
        indent,
        keyword,
        name: identifier(name.trim())?,
        type_text,
        expression: expression.trim(),
    })
}

/// Returns the text in bash single quotes.
pub fn single_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}
