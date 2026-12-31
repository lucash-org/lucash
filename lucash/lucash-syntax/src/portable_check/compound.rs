//! Compound-command and redirect AST walking for portable Bash static checks.

use brush_parser::ast::{
    CaseClauseCommand, CompoundCommand, ExtendedTestExpr, IfClauseCommand, IoFileRedirectTarget,
    IoRedirect, RedirectList, SimpleCommand,
};

use super::Checker;
use crate::{portable::Error, portable_commands::local_targets, portable_substitutions};

impl Checker<'_> {
    pub(super) fn check_fd_alloc(&self, word: &brush_parser::ast::Word) -> Result<(), Error> {
        let Some(inner) = word
            .value
            .strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
        else {
            return Ok(());
        };
        let Some(end) = word.loc.as_ref().map(|span| span.end.byte_offset) else {
            return Ok(());
        };
        if self.outer_line.is_some()
            || !matches!(self.source.as_bytes().get(end), Some(b'<' | b'>'))
        {
            return Ok(());
        }
        let target = inner.split_once('[').map_or(inner, |(name, _)| name);
        if crate::signature::identifier(target).is_some() {
            return Err(Error::at(
                self.word_line(word),
                "redirect file-descriptor variable allocation is not supported by the Bash target",
            ));
        }
        Ok(())
    }

    pub(super) fn redirect_list(&mut self, list: Option<&RedirectList>) -> Result<(), Error> {
        for redirect in list.iter().flat_map(|items| items.0.iter()) {
            self.redirect(redirect)?;
        }
        Ok(())
    }

    pub(super) fn redirect(&mut self, redirect: &IoRedirect) -> Result<(), Error> {
        match redirect {
            IoRedirect::File(_, _, IoFileRedirectTarget::ProcessSubstitution(_, subshell)) => {
                self.list(&subshell.list)
            }
            IoRedirect::File(
                _,
                _,
                IoFileRedirectTarget::Filename(word) | IoFileRedirectTarget::Duplicate(word),
            )
            | IoRedirect::HereString(_, word)
            | IoRedirect::OutputAndError(word, _) => self.check_word(word),
            IoRedirect::HereDocument(_, doc) if doc.requires_expansion => {
                let line = self.word_line(&doc.doc);
                self.no_record_context("expanding heredoc", line)?;
                let subs = portable_substitutions::extract_from_heredoc(&doc.doc.value, line)?;
                self.walk_substitutions(&subs, line)
            }
            IoRedirect::File(..) | IoRedirect::HereDocument(..) => Ok(()),
        }
    }

    pub(super) fn compound(&mut self, compound: &CompoundCommand) -> Result<(), Error> {
        match compound {
            CompoundCommand::BraceGroup(group) => self.list(&group.list),
            CompoundCommand::Subshell(subshell) => self.list(&subshell.list),
            CompoundCommand::ForClause(clause) => {
                self.check_record_loop(clause)?;
                for word in clause.values.iter().flatten() {
                    self.check_word(word)?;
                }
                self.in_loop(|this| this.list(&clause.body.list))
            }
            CompoundCommand::ArithmeticForClause(clause) => {
                let line = clause.loc.start.line;
                self.no_record_context("arithmetic for loop", self.line_of(line))?;
                self.check_arithmetic(clause.initializer.as_ref(), line)?;
                self.check_arithmetic(clause.condition.as_ref(), line)?;
                self.check_arithmetic(clause.updater.as_ref(), line)?;
                self.in_loop(|this| this.list(&clause.body.list))
            }
            CompoundCommand::WhileClause(clause) | CompoundCommand::UntilClause(clause) => self
                .in_loop(|this| {
                    this.list(&clause.0)?;
                    this.list(&clause.1.list)
                }),
            CompoundCommand::IfClause(clause) => self.if_clause(clause),
            CompoundCommand::CaseClause(clause) => self.case_clause(clause),
            CompoundCommand::ExtendedTest(test) => {
                self.no_record_context("extended test", 1)?;
                self.extended_test(&test.expr)
            }
            CompoundCommand::Arithmetic(cmd) => {
                self.check_arithmetic(Some(&cmd.expr), cmd.loc.start.line)
            }
            CompoundCommand::Coprocess(coproc) => {
                self.no_record_context("coprocess", 1)?;
                self.command(&coproc.body)
            }
        }
    }

    fn case_clause(&mut self, clause: &CaseClauseCommand) -> Result<(), Error> {
        self.check_word(&clause.value)?;
        for item in &clause.cases {
            for pattern in &item.patterns {
                self.check_word(pattern)?;
            }
            if let Some(list) = &item.cmd {
                self.list(list)?;
            }
        }
        Ok(())
    }

    fn extended_test(&mut self, expr: &ExtendedTestExpr) -> Result<(), Error> {
        match expr {
            ExtendedTestExpr::And(left, right) | ExtendedTestExpr::Or(left, right) => {
                self.extended_test(left)?;
                self.extended_test(right)
            }
            ExtendedTestExpr::Not(inner) | ExtendedTestExpr::Parenthesized(inner) => {
                self.extended_test(inner)
            }
            ExtendedTestExpr::UnaryTest(_, word) => self.check_word(word),
            ExtendedTestExpr::BinaryTest(_, left, right) => {
                self.check_word(left)?;
                self.check_word(right)
            }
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
    pub(super) fn record_function_effects(
        &mut self,
        command: &SimpleCommand,
        target: (&str, usize),
        line: usize,
    ) {
        let Some(caller) = &self.function else {
            return;
        };
        let line_consts = self
            .outer_line
            .is_none()
            .then(|| self.meta.const_lines.get(&line))
            .flatten();
        let entry = self.scopes.locals.entry(caller.clone()).or_default();
        for name in local_targets(
            command,
            target,
            (self.meta, self.outer_line.is_none().then_some(line)),
        ) {
            let is_lowered_const =
                target.0 == "declare" && line_consts.is_some_and(|names| names.contains(&name));
            if !is_lowered_const {
                entry.entry(name).or_insert(line);
            }
        }
        self.scopes
            .calls
            .entry(caller.clone())
            .or_default()
            .insert(target.0.to_owned());
    }
}
