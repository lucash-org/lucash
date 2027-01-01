//! Check each command substitution with the caller's CI level and solver.

use super::sources;
use crate::{
    Diagnostic, Level, Script, audit, calls, check_with_environment, level, parse, project_level,
    strict_reads, verify_solver::Solver,
};
use std::collections::BTreeSet;

const MAX_DEPTH: usize = 32;

pub(super) fn check(
    script: &Script<'_>,
    lowered: &str,
    inherited: &BTreeSet<String>,
    solver: Option<&mut Solver>,
) -> Vec<Diagnostic> {
    let floor = level::level(script.source)
        .max(script.floor)
        .max(project_level(script.path).unwrap_or(Level::Off));
    let effective = Script { floor, ..*script };
    Walker {
        solver,
        inherited: inherited.clone(),
    }
    .program(&effective, lowered, 0)
}

struct Walker<'solver> {
    solver: Option<&'solver mut Solver>,
    inherited: BTreeSet<String>,
}

impl Walker<'_> {
    fn program(&mut self, script: &Script<'_>, lowered: &str, depth: usize) -> Vec<Diagnostic> {
        let Ok(program) = parse(lowered) else {
            return Vec::new();
        };
        let found = calls::walk(&program);
        let previous = self.inherited.clone();
        self.inherited.extend(
            strict_reads::declared(&found)
                .into_iter()
                .map(str::to_owned),
        );
        let mut findings = Vec::new();
        for source in sources::substitutions(&found) {
            findings.extend(
                self.substitution(script, &source.text, depth)
                    .into_iter()
                    .map(|error| source.relocate(script.name, error)),
            );
        }
        self.inherited = previous;
        findings
    }

    fn substitution(&mut self, script: &Script<'_>, text: &str, depth: usize) -> Vec<Diagnostic> {
        if depth >= MAX_DEPTH {
            return vec![Diagnostic::in_file(
                script.name,
                "CI command substitution exceeds 32 nesting levels".into(),
            )];
        }
        let source = text.trim_start_matches('\n');
        let floor = level::level(source).max(script.floor);
        let nested = Script {
            source,
            floor,
            ..*script
        };
        let lowered = lucash_syntax::translate(source);
        let mut findings =
            check_with_environment(&nested, self.solver.as_deref_mut(), &self.inherited);
        findings.extend(audit::check_lowered(script.name, source, &lowered));
        findings.extend(self.program(&nested, &lowered, depth + 1));
        findings
    }
}
