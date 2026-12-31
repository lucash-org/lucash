//! Static AST checks on the emitted Bash for forms that Bash cannot safely

mod compound;

use std::io::BufReader;

use brush_parser::{
    Parser, ParserOptions,
    ast::{
        AndOr, AndOrList, Assignment, AssignmentName, AssignmentValue, Command,
        CommandPrefixOrSuffixItem, CompoundList, CompoundListItem, FunctionDefinition, Pipeline,
        Program, SimpleCommand, UnexpandedArithmeticExpr, Word,
    },
};

use crate::{
    portable::Error,
    portable_collisions::{Metadata, Scopes, check_const_collisions, record_const},
    portable_commands::{
        check_export, check_read_array, declared_targets, local_targets, unwrap_command,
    },
    portable_runtime_commands, portable_substitutions,
};

const MAX_SUBSTITUTION_DEPTH: usize = 32;

/// Checks the emitted Bash AST (including command substitutions in every
/// command and compound-command word position) for non-portable `const`
/// lifetimes, local shadowing, array exports, and array writes to typed string
/// variables.
pub fn check(bash: &str, meta: &Metadata) -> Result<(), Error> {
    let options = ParserOptions::default();
    let program = Parser::new(BufReader::new(bash.as_bytes()), &options)
        .parse_program()
        .map_err(|_| {
            Error::at(
                1,
                "generated Bash could not be parsed for portability checks",
            )
        })?;
    let mut checker = Checker::new(meta);
    checker.program(&program)?;
    check_const_collisions(&checker.scopes)
}

struct Checker<'meta> {
    meta: &'meta Metadata,
    loop_depth: usize,
    sub_depth: usize,
    outer_line: Option<usize>,
    function: Option<String>,
    scopes: Scopes,
}

impl<'meta> Checker<'meta> {
    fn new(meta: &'meta Metadata) -> Self {
        Self {
            meta,
            loop_depth: 0,
            sub_depth: 0,
            outer_line: None,
            function: None,
            scopes: Scopes::default(),
        }
    }

    fn line_of(&self, parsed_line: usize) -> usize {
        self.outer_line.unwrap_or(parsed_line)
    }

    fn word_line(&self, word: &Word) -> usize {
        self.line_of(word.loc.as_ref().map_or(1, |span| span.start.line))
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
            self.command(command)?;
        }
        Ok(())
    }

    fn command(&mut self, command: &Command) -> Result<(), Error> {
        match command {
            Command::Simple(simple) => self.simple(simple),
            Command::Compound(compound, redirects) => {
                self.compound(compound)?;
                self.redirect_list(redirects.as_ref())
            }
            Command::Function(definition) => self.function(definition),
        }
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
            let line = self.word_line(word);
            self.check_word_substitutions(&word.value, line)?;
            let (target_name, rest_index) = unwrap_command(command, &word.value);
            portable_runtime_commands::check(&target_name, line)?;
            self.record_simple_effects(command, (&target_name, rest_index), line)?;
        }
        self.simple_items(command)
    }

    fn record_simple_effects(
        &mut self,
        command: &SimpleCommand,
        target: (&str, usize),
        line: usize,
    ) -> Result<(), Error> {
        if self.outer_line.is_none() && matches!(target.0, "declare" | "readonly") {
            let scope = if target.0 == "readonly" {
                &None
            } else {
                &self.function
            };
            for name in declared_targets(command, target.1) {
                record_const(
                    self.meta,
                    &mut self.scopes,
                    (scope, self.loop_depth),
                    (&name, line),
                )?;
            }
        }
        check_export(self.meta, command, target, line)?;
        check_read_array(self.meta, command, target, line)?;
        self.record_function_effects(command, target, line);
        Ok(())
    }

    fn record_function_effects(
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
        for name in local_targets(command, target.0, target.1) {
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

    fn simple_items(&mut self, command: &SimpleCommand) -> Result<(), Error> {
        let prefix = command.prefix.iter().flat_map(|items| items.0.iter());
        let suffix = command.suffix.iter().flat_map(|items| items.0.iter());
        for item in prefix.chain(suffix) {
            match item {
                CommandPrefixOrSuffixItem::IoRedirect(redirect) => self.redirect(redirect)?,
                CommandPrefixOrSuffixItem::ProcessSubstitution(_, subshell) => {
                    self.list(&subshell.list)?;
                }
                CommandPrefixOrSuffixItem::Word(word) => self.check_word(word)?,
                CommandPrefixOrSuffixItem::AssignmentWord(assignment, word) => {
                    self.check_assignment(assignment, self.word_line(word))?;
                }
            }
        }
        Ok(())
    }

    fn check_assignment(&mut self, assignment: &Assignment, line: usize) -> Result<(), Error> {
        let name = match &assignment.name {
            AssignmentName::VariableName(name) => name,
            AssignmentName::ArrayElementName(name, index) => {
                if self.meta.scalar_vars.contains(name) {
                    return Err(Error::at(
                        line,
                        "assigning an array element to a typed string variable is not supported by the Bash target",
                    ));
                }
                self.check_word_substitutions(index, line)?;
                name
            }
        };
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

    fn check_word(&mut self, word: &Word) -> Result<(), Error> {
        self.check_word_substitutions(&word.value, self.word_line(word))
    }

    fn check_arithmetic(
        &mut self,
        expr: Option<&UnexpandedArithmeticExpr>,
        line: usize,
    ) -> Result<(), Error> {
        let Some(expr) = expr else {
            return Ok(());
        };
        self.check_word_substitutions(&expr.value, self.line_of(line))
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
            .try_for_each(|text| self.walk_substitution_text(text, line));
        self.sub_depth -= 1;
        self.outer_line = previous_line;
        result
    }

    fn walk_substitution_text(&mut self, text: &str, line: usize) -> Result<(), Error> {
        let options = ParserOptions::default();
        let program = Parser::new(BufReader::new(text.as_bytes()), &options)
            .parse_program()
            .map_err(|_| {
                Error::at(
                    line,
                    "command substitution could not be parsed for the Bash target",
                )
            })?;
        self.program(&program)
    }
}
