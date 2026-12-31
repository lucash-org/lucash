//! Static AST checks on the emitted Bash for forms that Bash cannot safely
//! represent with readonly declarations, array exports, or scalar types.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::BufReader,
};

use brush_parser::{
    Parser, ParserOptions,
    ast::{
        AndOr, AndOrList, Assignment, AssignmentName, AssignmentValue, Command,
        CommandPrefixOrSuffixItem, CompoundCommand, CompoundList, CompoundListItem,
        FunctionDefinition, IfClauseCommand, IoFileRedirectTarget, IoRedirect, Pipeline, Program,
        RedirectList, SimpleCommand,
    },
};

use crate::{
    portable::Error,
    portable_collisions::{
        Metadata, check_const_collisions, check_export, record_const, unwrap_command,
    },
    portable_substitutions,
};

const MAX_SUBSTITUTION_DEPTH: usize = 32;

/// Checks the emitted Bash AST (including command substitutions) for
/// non-portable `const` lifetimes, array exports, and array assignments to
/// typed string variables.
pub fn check(bash: &str, meta: &Metadata) -> Result<(), Error> {
    if meta.const_lines.is_empty() && meta.array_names.is_empty() && meta.scalar_vars.is_empty() {
        return Ok(());
    }
    let options = ParserOptions::default();
    let Ok(program) = Parser::new(BufReader::new(bash.as_bytes()), &options).parse_program() else {
        return Ok(());
    };
    let mut checker = Checker::new(meta);
    checker.program(&program)?;
    check_const_collisions(&checker.scope_consts, &checker.calls)
}

struct Checker<'meta> {
    meta: &'meta Metadata,
    loop_depth: usize,
    sub_depth: usize,
    outer_line: Option<usize>,
    function: Option<String>,
    scope_consts: BTreeMap<Option<String>, BTreeMap<String, usize>>,
    calls: BTreeMap<String, BTreeSet<String>>,
}

impl<'meta> Checker<'meta> {
    const fn new(meta: &'meta Metadata) -> Self {
        Self {
            meta,
            loop_depth: 0,
            sub_depth: 0,
            outer_line: None,
            function: None,
            scope_consts: BTreeMap::new(),
            calls: BTreeMap::new(),
        }
    }

    fn line_of(&self, parsed_line: usize) -> usize {
        self.outer_line.unwrap_or(parsed_line)
    }

    fn program(&mut self, program: &Program) -> Result<(), Error> {
        for list in &program.complete_commands {
            self.list(list)?;
        }
        Ok(())
    }

    fn list(&mut self, list: &CompoundList) -> Result<(), Error> {
        for CompoundListItem(and_or, _) in &list.0 {
            self.and_or(and_or)?;
        }
        Ok(())
    }

    fn and_or(&mut self, and_or: &AndOrList) -> Result<(), Error> {
        self.pipeline(&and_or.first)?;
        for next in &and_or.additional {
            let (AndOr::And(pipeline) | AndOr::Or(pipeline)) = next;
            self.pipeline(pipeline)?;
        }
        Ok(())
    }

    fn pipeline(&mut self, pipeline: &Pipeline) -> Result<(), Error> {
        for command in &pipeline.seq {
            match command {
                Command::Simple(simple) => self.simple(simple)?,
                Command::Compound(compound, redirects) => {
                    self.compound(compound)?;
                    self.redirect_list(redirects.as_ref())?;
                }
                Command::Function(definition) => self.function(definition)?,
            }
        }
        Ok(())
    }

    fn function(&mut self, definition: &FunctionDefinition) -> Result<(), Error> {
        let previous = self.function.replace(definition.fname.value.clone());
        let previous_loop = self.loop_depth;
        self.loop_depth = 0;
        let result = self
            .compound(&definition.body.0)
            .and_then(|()| self.redirect_list(definition.body.1.as_ref()));
        self.loop_depth = previous_loop;
        self.function = previous;
        result
    }

    fn simple(&mut self, command: &SimpleCommand) -> Result<(), Error> {
        if let Some(word) = &command.word_or_name {
            let line = self.line_of(word.loc.as_ref().map_or(1, |span| span.start.line));
            self.check_word_substitutions(&word.value, line)?;
            let (target_name, rest_index) = unwrap_command(command, &word.value);
            if self.outer_line.is_none() && target_name == "declare" {
                record_const(
                    self.meta,
                    &mut self.scope_consts,
                    (&self.function, self.loop_depth),
                    line,
                )?;
            }
            check_export(self.meta, command, (target_name, rest_index), line)?;
            if let Some(caller) = &self.function {
                self.calls
                    .entry(caller.clone())
                    .or_default()
                    .insert(target_name.to_owned());
            }
        }
        self.simple_items(command)
    }

    fn simple_items(&mut self, command: &SimpleCommand) -> Result<(), Error> {
        let prefix = command.prefix.iter().flat_map(|items| items.0.iter());
        let suffix = command.suffix.iter().flat_map(|items| items.0.iter());
        for item in prefix.chain(suffix) {
            match item {
                CommandPrefixOrSuffixItem::IoRedirect(redirect) => self.redirect(redirect)?,
                CommandPrefixOrSuffixItem::ProcessSubstitution(_, subshell) => {
                    self.list(&subshell.list)?;
                }
                CommandPrefixOrSuffixItem::Word(word) => {
                    let line = self.line_of(word.loc.as_ref().map_or(1, |span| span.start.line));
                    self.check_word_substitutions(&word.value, line)?;
                }
                CommandPrefixOrSuffixItem::AssignmentWord(assignment, word) => {
                    let line = self.line_of(word.loc.as_ref().map_or(1, |span| span.start.line));
                    self.check_assignment(assignment, line)?;
                }
            }
        }
        Ok(())
    }

    fn check_assignment(&mut self, assignment: &Assignment, line: usize) -> Result<(), Error> {
        let (AssignmentName::VariableName(name) | AssignmentName::ArrayElementName(name, _)) =
            &assignment.name;
        match &assignment.value {
            AssignmentValue::Scalar(word) => self.check_word_substitutions(&word.value, line),
            AssignmentValue::Array(items) => {
                if self.meta.scalar_vars.contains(name) {
                    return Err(Error::at(
                        line,
                        "assigning an array to a typed string variable is not supported by the Bash target",
                    ));
                }
                for word in items
                    .iter()
                    .flat_map(|(key, value)| key.iter().chain(std::iter::once(value)))
                {
                    self.check_word_substitutions(&word.value, line)?;
                }
                Ok(())
            }
        }
    }

    fn check_word_substitutions(&mut self, word: &str, line: usize) -> Result<(), Error> {
        let substitutions = portable_substitutions::extract_from_word(word, line)?;
        self.walk_substitutions(&substitutions, line)
    }

    fn walk_substitutions(&mut self, substitutions: &[String], line: usize) -> Result<(), Error> {
        if substitutions.is_empty() {
            return Ok(());
        }
        if self.sub_depth >= MAX_SUBSTITUTION_DEPTH {
            return Err(Error::at(
                line,
                "command substitution nesting is too deep for the Bash target",
            ));
        }
        let previous_line = self.outer_line;
        self.outer_line = Some(line);
        self.sub_depth += 1;
        let result = substitutions
            .iter()
            .try_for_each(|text| self.walk_substitution_text(text));
        self.sub_depth -= 1;
        self.outer_line = previous_line;
        result
    }

    fn walk_substitution_text(&mut self, text: &str) -> Result<(), Error> {
        let options = ParserOptions::default();
        let Ok(program) = Parser::new(BufReader::new(text.as_bytes()), &options).parse_program()
        else {
            return Ok(());
        };
        self.program(&program)
    }

    fn redirect_list(&mut self, list: Option<&RedirectList>) -> Result<(), Error> {
        for redirect in list.iter().flat_map(|items| items.0.iter()) {
            self.redirect(redirect)?;
        }
        Ok(())
    }

    fn redirect(&mut self, redirect: &IoRedirect) -> Result<(), Error> {
        match redirect {
            IoRedirect::File(_, _, IoFileRedirectTarget::ProcessSubstitution(_, subshell)) => {
                self.list(&subshell.list)
            }
            IoRedirect::File(_, _, IoFileRedirectTarget::Filename(word))
            | IoRedirect::HereString(_, word) => {
                let line = self.line_of(word.loc.as_ref().map_or(1, |span| span.start.line));
                self.check_word_substitutions(&word.value, line)
            }
            IoRedirect::HereDocument(_, doc) if doc.requires_expansion => {
                let line = self.line_of(doc.doc.loc.as_ref().map_or(1, |span| span.start.line));
                let subs = portable_substitutions::extract_from_heredoc(&doc.doc.value, line)?;
                self.walk_substitutions(&subs, line)
            }
            IoRedirect::File(..)
            | IoRedirect::HereDocument(..)
            | IoRedirect::OutputAndError(..) => Ok(()),
        }
    }

    fn compound(&mut self, compound: &CompoundCommand) -> Result<(), Error> {
        match compound {
            CompoundCommand::BraceGroup(group) => self.list(&group.list),
            CompoundCommand::Subshell(subshell) => self.list(&subshell.list),
            CompoundCommand::ForClause(clause) => self.in_loop(|this| this.list(&clause.body.list)),
            CompoundCommand::ArithmeticForClause(clause) => {
                self.in_loop(|this| this.list(&clause.body.list))
            }
            CompoundCommand::WhileClause(clause) | CompoundCommand::UntilClause(clause) => self
                .in_loop(|this| {
                    this.list(&clause.0)?;
                    this.list(&clause.1.list)
                }),
            CompoundCommand::IfClause(clause) => self.if_clause(clause),
            CompoundCommand::CaseClause(clause) => {
                for list in clause.cases.iter().filter_map(|item| item.cmd.as_ref()) {
                    self.list(list)?;
                }
                Ok(())
            }
            CompoundCommand::ExtendedTest(_)
            | CompoundCommand::Arithmetic(_)
            | CompoundCommand::Coprocess(_) => Ok(()),
        }
    }

    fn in_loop(&mut self, body: impl FnOnce(&mut Self) -> Result<(), Error>) -> Result<(), Error> {
        self.loop_depth += 1;
        let result = body(self);
        self.loop_depth -= 1;
        result
    }

    fn if_clause(&mut self, clause: &IfClauseCommand) -> Result<(), Error> {
        self.list(&clause.condition)?;
        self.list(&clause.then)?;
        for other in clause.elses.iter().flatten() {
            if let Some(condition) = &other.condition {
                self.list(condition)?;
            }
            self.list(&other.body)?;
        }
        Ok(())
    }
}
