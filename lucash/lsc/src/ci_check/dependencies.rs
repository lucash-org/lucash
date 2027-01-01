//! In CI, verify that every reachable script import can actually be read.

use super::sources;
use crate::{Diagnostic, Script, calls, modules, parse, read_source};
use lucash_lv::{resolve::ResolvedModule, std_library};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

const MAX_DEPTH: usize = 64;
const MAX_MODULES: usize = 1024;

#[derive(Default)]
struct Walker {
    visited: BTreeSet<PathBuf>,
}

pub(super) fn check(script: &Script<'_>, lowered: &str) -> Vec<Diagnostic> {
    let mut walker = Walker::default();
    walker.visited.insert(key(script.path));
    walker.program(script, lowered, 0)
}

fn key(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

impl Walker {
    fn program(&mut self, script: &Script<'_>, lowered: &str, depth: usize) -> Vec<Diagnostic> {
        if depth >= MAX_DEPTH {
            return vec![Diagnostic::in_file(
                script.name,
                "CI dependency traversal exceeds 64 levels".into(),
            )];
        }
        let program = match parse(lowered) {
            Ok(program) => program,
            Err(error) => return vec![Diagnostic::in_file(script.name, error.to_string())],
        };
        let found = calls::walk(&program);
        let mut findings = Vec::new();
        for import in modules::imports(&found) {
            findings.extend(self.import(script, &import, depth));
        }
        for source in sources::substitutions(&found) {
            let nested = lucash_syntax::translate(&source.text);
            findings.extend(
                self.program(script, &nested, depth + 1)
                    .into_iter()
                    .map(|error| source.relocate(script.name, error)),
            );
        }
        findings
    }

    fn import(
        &mut self,
        script: &Script<'_>,
        import: &modules::Import<'_>,
        depth: usize,
    ) -> Vec<Diagnostic> {
        let error = |reason: &str| import_error(script, import, reason);
        if std_library::is_std(&import.specifier) {
            return std_library::module_name(&import.specifier)
                .err()
                .map_or_else(Vec::new, |reason| error(&reason));
        }
        let path = match modules::resolved_module(script, &import.specifier) {
            Ok(ResolvedModule::Script(path)) => path,
            Ok(ResolvedModule::Wasm { .. }) => return Vec::new(),
            Err(reason) => return error(&reason),
        };
        let canonical = key(&path);
        if self.visited.contains(&canonical) {
            return Vec::new();
        }
        if self.visited.len() >= MAX_MODULES {
            return error("CI dependency traversal exceeds 1024 modules");
        }
        self.visited.insert(canonical);
        let source = match read_source::regular(&path) {
            Ok(text) => text,
            Err(reason) => {
                let message = if reason.kind() == std::io::ErrorKind::NotFound {
                    "the file does not exist".to_owned()
                } else {
                    reason.to_string()
                };
                return error(&message);
            }
        };
        let name = path.to_string_lossy();
        let module = Script {
            name: &name,
            path: &path,
            source: &source,
            ..*script
        };
        self.program(&module, &lucash_syntax::translate(&source), depth + 1)
    }
}

fn import_error(
    script: &Script<'_>,
    import: &modules::Import<'_>,
    reason: &str,
) -> Vec<Diagnostic> {
    crate::strong::at_word(
        script.name,
        import.word,
        format!("cannot import \"{}\": {reason}", import.specifier),
    )
    .into_iter()
    .collect()
}
