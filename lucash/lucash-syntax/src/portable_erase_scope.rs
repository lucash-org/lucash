//! Scope-aware erased-mode primitive hints from the translated Bash AST.
//! Only sequential, unconditional declarations dominate later conditions.
//! Function bodies start fresh; caller-global types are not assumed.

mod loop_scope;

use std::{collections::BTreeMap, io::BufReader};

use brush_parser::{
    Parser, ParserOptions,
    ast::{
        AndOrList, Command, CommandPrefixOrSuffixItem, CompoundCommand, CompoundList,
        CompoundListItem, FunctionDefinition, Pipeline, SeparatorOperator, SimpleCommand,
        SourceLocation,
    },
};

use crate::{
    declaration,
    portable_commands::{declared_targets, unwrap_command},
    portable_erase_conditions::Hints,
    signature,
};
use loop_scope::{has_printf_v, parameter_binding, standalone_local};

/// Gather facts at condition lines from actual parsed control-flow and local binding sites.
pub fn hints(
    source: &str,
    bash: &str,
    checks: crate::portable::RuntimeChecks,
) -> BTreeMap<usize, Hints> {
    if !checks.erased() {
        return BTreeMap::new();
    }
    let options = ParserOptions::default();
    let Ok(program) = Parser::new(BufReader::new(bash.as_bytes()), &options).parse_program() else {
        return BTreeMap::new();
    };
    let mut walker = Walker {
        lines: source.lines().collect(),
        hints: BTreeMap::new(),
        opaque: false,
        budget: 16_384,
    };
    let mut scope = Hints::default();
    for list in &program.complete_commands {
        walker.list(list, &mut scope);
    }
    if walker.opaque {
        BTreeMap::new()
    } else {
        walker.hints
    }
}

struct Walker<'source> {
    lines: Vec<&'source str>,
    hints: BTreeMap<usize, Hints>,
    opaque: bool,
    budget: usize,
}

impl Walker<'_> {
    fn list(&mut self, list: &CompoundList, scope: &mut Hints) {
        for CompoundListItem(and_or, separator) in &list.0 {
            if !and_or.additional.is_empty() || matches!(separator, SeparatorOperator::Async) {
                self.conditional(and_or, scope);
            } else {
                self.pipeline(&and_or.first, scope);
            }
        }
    }

    fn conditional(&mut self, list: &AndOrList, scope: &mut Hints) {
        if self.generated_signature_check(list) {
            return;
        }
        let mut current = scope.clone();
        self.pipeline(&list.first, &mut current);
        for next in &list.additional {
            let (brush_parser::ast::AndOr::And(pipe) | brush_parser::ast::AndOr::Or(pipe)) = next;
            let mut branch = current.clone();
            self.pipeline(pipe, &mut branch);
            current.retain_shared(&branch);
        }
        scope.clear();
    }

    fn generated_signature_check(&self, list: &AndOrList) -> bool {
        list.location()
            .and_then(|span| self.lines.get(span.start.line.saturating_sub(1)))
            .is_some_and(|text| {
                signature::parse(text).is_some_and(|sig| sig.body().trim().is_empty())
            })
    }

    fn pipeline(&mut self, pipeline: &Pipeline, scope: &mut Hints) {
        if pipeline.seq.len() != 1 {
            for command in &pipeline.seq {
                let mut possible = scope.clone();
                self.command(command, &mut possible);
                scope.retain_shared(&possible);
            }
            return;
        }
        if let Some(command) = pipeline.seq.first() {
            self.command(command, scope);
        }
    }

    fn command(&mut self, command: &Command, scope: &mut Hints) {
        if self.budget == 0 || self.opaque {
            self.opaque = true;
            return;
        }
        self.budget -= 1;
        match command {
            Command::Simple(simple) => self.simple(simple, scope),
            Command::Function(definition) => self.function(definition),
            Command::Compound(compound, _) => self.compound(compound, scope),
        }
    }

    fn function(&mut self, definition: &FunctionDefinition) {
        let mut locals = Hints::default();
        if let Some(span) = definition.location()
            && let Some(text) = self.lines.get(span.start.line.saturating_sub(1))
            && let Some(sig) = signature::parse(text)
            && sig.name() == definition.fname.value
        {
            for parameter in sig
                .parameter_records()
                .into_iter()
                .filter(|parameter| parameter.kind != "optional")
            {
                locals.record(&parameter.name, &parameter.type_text);
            }
        }
        self.compound(&definition.body.0, &mut locals);
    }

    fn simple(&mut self, command: &SimpleCommand, scope: &mut Hints) {
        let Some(word) = &command.word_or_name else {
            return;
        };
        let (name, start) = unwrap_command(command, &word.value);
        let line = word.loc.as_ref().map_or(0, |span| span.start.line);
        let text = self
            .lines
            .get(line.saturating_sub(1))
            .copied()
            .unwrap_or_default();
        match name.as_str() {
            "__lucash_condition" => {
                self.hints
                    .entry(line)
                    .and_modify(|old| old.retain_shared(scope))
                    .or_insert_with(|| scope.clone());
            }
            "__lucash_declare" => {
                Self::declare(text, scope);
            }
            "__lucash_type" => {
                if let Some(decl) = standalone_local(text) {
                    scope.record(decl.name(), decl.type_text());
                } else {
                    scope.clear();
                }
            }
            "local" | "declare" | "typeset" | "readonly" => {
                let column = word.loc.as_ref().map_or(0, |span| span.start.column);
                if !parameter_binding(text, column) && standalone_local(text).is_none() {
                    self.plain_declaration(command, start, scope);
                }
            }
            "printf" if has_printf_v(command, start) => self.opaque = true,
            "export" | "eval" | "source" | "." | "unset" | "alias" | "trap" | "enable" | "let"
            | "read" | "mapfile" | "readarray" => self.opaque = true,
            _ if name.contains(['$', '`']) => self.opaque = true,
            _ => {}
        }
    }

    fn compound(&mut self, compound: &CompoundCommand, scope: &mut Hints) {
        match compound {
            CompoundCommand::BraceGroup(group) => self.list(&group.list, scope),
            CompoundCommand::Subshell(group) => self.list(&group.list, &mut scope.clone()),
            CompoundCommand::IfClause(clause) => {
                self.if_branches(clause, scope);
            }
            CompoundCommand::WhileClause(clause) | CompoundCommand::UntilClause(clause) => {
                self.branch(&clause.1.list, scope);
                self.branch(&clause.0, scope);
                self.branch(&clause.1.list, scope);
                self.branch(&clause.0, scope);
            }
            CompoundCommand::ForClause(clause) => self.for_loop(clause, scope),
            CompoundCommand::ArithmeticForClause(clause) => {
                self.branch(&clause.body.list, scope);
                self.branch(&clause.body.list, scope);
            }
            CompoundCommand::CaseClause(clause) => {
                for list in clause.cases.iter().filter_map(|item| item.cmd.as_ref()) {
                    self.branch(list, scope);
                }
            }
            CompoundCommand::Coprocess(coproc) => self.command(&coproc.body, &mut scope.clone()),
            CompoundCommand::Arithmetic(_) | CompoundCommand::ExtendedTest(_) => {}
        }
    }

    fn declare(text: &str, scope: &mut Hints) {
        if let Some(decl) = declaration::parse(text) {
            if loop_scope::closed_text_array(&decl) {
                scope.record_text_array(decl.name());
            } else {
                scope.record(decl.name(), decl.type_text());
            }
        } else {
            scope.clear();
        }
    }

    fn if_branches(&mut self, clause: &brush_parser::ast::IfClauseCommand, scope: &mut Hints) {
        self.branch(&clause.condition, scope);
        self.branch(&clause.then, scope);
        for other in clause.elses.iter().flatten() {
            if let Some(condition) = &other.condition {
                self.branch(condition, scope);
            }
            self.branch(&other.body, scope);
        }
    }

    fn branch(&mut self, list: &CompoundList, scope: &mut Hints) {
        let mut path = scope.clone();
        self.list(list, &mut path);
        scope.retain_shared(&path);
    }

    fn plain_declaration(&mut self, command: &SimpleCommand, start: usize, scope: &mut Hints) {
        let options = command
            .suffix
            .iter()
            .flat_map(|suffix| suffix.0.iter())
            .skip(start);
        if options.into_iter().any(|item| {
            matches!(item, CommandPrefixOrSuffixItem::Word(word) if {
                let unquoted = brush_parser::unquote_str(&word.value);
                word.value.contains(['$', '`'])
                    || (unquoted.starts_with('-') && unquoted.contains(['g', 'n']))
            })
        }) {
            self.opaque = true;
        }
        for target in declared_targets(command, start) {
            if signature::identifier(&target).is_none() {
                self.opaque = true;
            }
            scope.invalidate(&target);
        }
    }
}
