//! Constant folding of a straight-line declaration prefix, before any shell
//! command, definition, branch, mutable declaration or external effect.

use std::collections::{BTreeMap, BTreeSet};

use crate::{declaration, expression::Expression, portable_eval, portable_values, tokens};
use brush_parser::Token;

/// The closed folded values of each initial, immutable declaration. No name
/// is propagated beyond this prefix, because Bash has dynamic scope.
pub struct Prefix {
    lines: BTreeMap<usize, Expression>,
    bindings: BTreeMap<String, Expression>,
    record_sites: BTreeSet<usize>,
    bindings_at: BTreeMap<String, usize>,
    checks: crate::portable::RuntimeChecks,
}

impl Prefix {
    /// The literal tree folded on one declaration line.
    pub fn get(&self, line: usize) -> Option<&Expression> {
        self.lines.get(&line)
    }

    /// Whether a record declaration is in the unconditional initial prefix.
    pub fn record_site(&self, line: usize) -> bool {
        self.record_sites.contains(&line)
    }

    /// Fold a pure array chain over preceding immutable top-level bindings.
    pub fn array_words(&self, expr: &Expression, line: usize) -> Option<String> {
        let values = self.array_elements(expr, line)?;
        let words = values
            .iter()
            .map(|value| {
                let text = match value {
                    Expression::Text(text) => text.clone(),
                    Expression::Number(number) if self.checks.erased() => number.clone(),
                    Expression::Template(_)
                    | Expression::Number(_)
                    | Expression::Boolean(_)
                    | Expression::Null
                    | Expression::Array(_)
                    | Expression::Record(_)
                    | Expression::Name(_)
                    | Expression::Member { .. }
                    | Expression::Index { .. }
                    | Expression::Optional(_)
                    | Expression::Call { .. }
                    | Expression::FunctionCall { .. }
                    | Expression::Arrow { .. }
                    | Expression::Not(_)
                    | Expression::Negate(_)
                    | Expression::TypeOf(_)
                    | Expression::Conditional { .. }
                    | Expression::Binary { .. } => return None,
                };
                (!text.contains(['\0', '\x01', '\x7f'])).then(|| declaration::single_quoted(&text))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(words.join(" "))
    }

    /// Text-only facts; numeric loop words cannot be used as text type hints.
    pub fn text_array(&self, expr: &Expression, line: usize) -> bool {
        self.array_elements(expr, line).is_some_and(|values| {
            values.iter().all(|value| matches!(value, Expression::Text(text) if !text.contains(['\0', '\x01', '\x7f'])))
        })
    }

    fn array_elements(&self, expr: &Expression, line: usize) -> Option<Vec<Expression>> {
        let earlier = self
            .bindings
            .iter()
            .filter(|(name, _)| {
                self.bindings_at
                    .get(*name)
                    .is_some_and(|declared| *declared < line)
            })
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let Expression::Array(values) =
            portable_eval::evaluate_mode(expr, &earlier, &mut 4096, (0, self.checks))?
        else {
            return None;
        };
        Some(values)
    }
}

/// Collect the literal prefix and retain bindings for later loop chains only
/// if the emitted program has no dynamic scope or code-loading commands.
pub fn constants(source: &str, bash: &str, checks: crate::portable::RuntimeChecks) -> Prefix {
    let mut builder = Builder::new(source, bash, checks);
    for (text, line) in source.lines().zip(1..) {
        let text = text.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        if checks.erased()
            && let Some(alias) = crate::type_alias::parse(text)
            && builder.aliases.contains_key(alias.name())
        {
            continue;
        }
        if checks.erased()
            && let Some(head) = crate::portable_loops::output_only_each(text)
            && !builder.prefix.bindings.contains_key(head.name())
            && head
                .receiver_expression()
                .is_some_and(|expr| builder.prefix.array_words(&expr, line).is_some())
        {
            continue;
        }
        let Some(decl) = declaration::parse(text) else {
            break;
        };
        if builder.add(line, &decl).is_none() {
            break;
        }
    }
    if !scope_safe(bash) {
        builder.prefix.bindings.clear();
    }
    builder.prefix
}

struct Builder {
    prefix: Prefix,
    aliases: crate::portable_erase::Aliases,
    checks: crate::portable::RuntimeChecks,
    budget: usize,
    size: usize,
}

impl Builder {
    fn new(source: &str, bash: &str, checks: crate::portable::RuntimeChecks) -> Self {
        let aliases = crate::portable_erase::aliases(source, bash, checks);
        let record_sites = if checks.erased() {
            crate::portable_records::initial_sites(source)
        } else {
            BTreeSet::new()
        };
        Self {
            prefix: Prefix {
                lines: BTreeMap::new(),
                bindings: BTreeMap::new(),
                record_sites,
                bindings_at: BTreeMap::new(),
                checks,
            },
            aliases,
            checks,
            budget: 4096,
            size: 0,
        }
    }

    fn add(&mut self, line: usize, decl: &declaration::Declaration<'_>) -> Option<()> {
        if !decl.is_const()
            || special(decl.name())
            || self.prefix.bindings.contains_key(decl.name())
        {
            return None;
        }
        let value = self.value(&decl.expression()?)?;
        let resolved_ty = if self.checks.erased() {
            crate::portable_erase::resolved(decl.type_text(), &self.aliases)
        } else {
            decl.type_text().to_owned()
        };
        if !resolved_ty.is_empty()
            && !matches!(resolved_ty.as_str(), "string" | "any" | "unknown")
            && matches!(value, Expression::Text(_))
        {
            return None;
        }
        let word = self.word(line, &value, decl.type_text())?;
        self.size = self.size.saturating_add(word.len());
        if self.size > 1_048_576 || self.prefix.bindings.len() >= 64 {
            return None;
        }
        let mut bound = value.clone();
        if let Expression::Record(entries) = &mut bound {
            entries.sort_by(|left, right| left.0.cmp(&right.0));
        }
        self.prefix.bindings.insert(decl.name().to_owned(), bound);
        self.prefix.bindings_at.insert(decl.name().to_owned(), line);
        self.prefix.lines.insert(line, value);
        Some(())
    }

    fn value(&mut self, expr: &Expression) -> Option<Expression> {
        portable_eval::evaluate_mode(
            expr,
            &self.prefix.bindings,
            &mut self.budget,
            (0, self.checks),
        )
        .or_else(|| {
            (self.checks.erased() && crate::portable_records::optional_null(expr))
                .then_some(Expression::Null)
        })
    }

    fn word(&self, line: usize, value: &Expression, ty: &str) -> Option<String> {
        let ty = if self.checks.erased() {
            crate::portable_erase::resolved(ty, &self.aliases)
        } else {
            ty.to_owned()
        };
        portable_values::literal(value, &ty, "const", self.checks)
            .map(|(_, word)| word)
            .or_else(|| {
                (self.checks.erased() && self.prefix.record_sites.contains(&line))
                    .then(|| crate::portable_collections::closed_record(value, &ty))
                    .flatten()
            })
    }
}

fn scope_safe(bash: &str) -> bool {
    let Some(list) = tokens::of(bash) else {
        return false;
    };
    !list.iter().enumerate().any(|(index, token)| match token {
        Token::Word(word, _) => {
            let unquoted = brush_parser::unquote_str(word);
            let command = tokens::starts_command(tokens::before(&list, index, 1));
            matches!(
                unquoted.as_str(),
                "function" | "eval" | "source" | "." | "alias" | "enable" | "trap"
            ) || (command && word.contains(['$', '`']))
        }
        Token::Operator(op, _) if op == "(" => {
            matches!(list.get(index + 1), Some(Token::Operator(after, _)) if after == ")")
        }
        Token::Operator(..) => false,
    })
}

/// Names whose shell-managed values cannot be treated as ordinary text.
pub fn special(name: &str) -> bool {
    name.starts_with("BASH_")
        || matches!(
            name,
            "_" | "BASH"
                | "BASHPID"
                | "BASHOPTS"
                | "RANDOM"
                | "SRANDOM"
                | "SECONDS"
                | "LINENO"
                | "FUNCNAME"
                | "FUNCNEST"
                | "GROUPS"
                | "DIRSTACK"
                | "PIPESTATUS"
                | "OPTIND"
                | "OPTARG"
                | "EUID"
                | "UID"
                | "PPID"
                | "SHLVL"
                | "PWD"
                | "OLDPWD"
                | "EPOCHSECONDS"
                | "EPOCHREALTIME"
                | "SHELLOPTS"
                | "HISTCMD"
                | "EXECIGNORE"
                | "TMOUT"
                | "REPLY"
                | "MAPFILE"
                | "LC_ALL"
                | "LC_CTYPE"
                | "LC_COLLATE"
                | "LANG"
        )
}
