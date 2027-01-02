//! Exact byte spans of `for` loops parsed from the Bash AST.

use std::{collections::BTreeMap, io::BufReader};

use brush_parser::{
    Parser, ParserOptions,
    ast::{AndOr, Command, CompoundCommand, CompoundList, CompoundListItem, Program},
};

/// Map each 1-based `for` header line to its `(start_byte, end_byte)` span.
pub(super) fn for_loops(bash: &str) -> Option<BTreeMap<usize, (usize, usize)>> {
    let program = Parser::new(BufReader::new(bash.as_bytes()), &ParserOptions::default())
        .parse_program()
        .ok()?;
    let mut spans = BTreeMap::new();
    walk_program(&program, &mut spans);
    Some(spans)
}

fn walk_program(program: &Program, spans: &mut BTreeMap<usize, (usize, usize)>) {
    for list in &program.complete_commands {
        walk_list(list, spans);
    }
}

fn walk_list(list: &CompoundList, spans: &mut BTreeMap<usize, (usize, usize)>) {
    for CompoundListItem(and_or, _) in &list.0 {
        for command in &and_or.first.seq {
            walk_command(command, spans);
        }
        for next in &and_or.additional {
            let (AndOr::And(pipeline) | AndOr::Or(pipeline)) = next;
            for command in &pipeline.seq {
                walk_command(command, spans);
            }
        }
    }
}

fn walk_command(command: &Command, spans: &mut BTreeMap<usize, (usize, usize)>) {
    match command {
        Command::Simple(_) => {}
        Command::Function(definition) => walk_compound(&definition.body.0, spans),
        Command::Compound(compound, _) => walk_compound(compound, spans),
    }
}

fn walk_compound(compound: &CompoundCommand, spans: &mut BTreeMap<usize, (usize, usize)>) {
    match compound {
        CompoundCommand::ForClause(clause) => {
            spans
                .entry(clause.loc.start.line)
                .or_insert((clause.loc.start.byte_offset, clause.loc.end.byte_offset));
            walk_list(&clause.body.list, spans);
        }
        CompoundCommand::BraceGroup(group) => walk_list(&group.list, spans),
        CompoundCommand::Subshell(subshell) => walk_list(&subshell.list, spans),
        CompoundCommand::ArithmeticForClause(clause) => walk_list(&clause.body.list, spans),
        CompoundCommand::WhileClause(clause) | CompoundCommand::UntilClause(clause) => {
            walk_list(&clause.0, spans);
            walk_list(&clause.1.list, spans);
        }
        CompoundCommand::IfClause(clause) => walk_if(clause, spans),
        CompoundCommand::CaseClause(clause) => {
            for list in clause.cases.iter().filter_map(|item| item.cmd.as_ref()) {
                walk_list(list, spans);
            }
        }
        CompoundCommand::Coprocess(coproc) => walk_command(&coproc.body, spans),
        CompoundCommand::ExtendedTest(_) | CompoundCommand::Arithmetic(_) => {}
    }
}

fn walk_if(
    clause: &brush_parser::ast::IfClauseCommand,
    spans: &mut BTreeMap<usize, (usize, usize)>,
) {
    walk_list(&clause.condition, spans);
    walk_list(&clause.then, spans);
    for other in clause.elses.iter().flatten() {
        if let Some(condition) = &other.condition {
            walk_list(condition, spans);
        }
        walk_list(&other.body, spans);
    }
}
