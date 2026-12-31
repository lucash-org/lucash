//! GitHub Actions workflow and composite action script extraction.

use std::collections::BTreeSet;

use super::{
    classify::{self, TargetKind},
    context::{self, ExtractedScript, Extraction, WorkingDir},
    expressions,
    parse::{self, Node},
    remap::LineMap,
    shell::{self, Dialect, Errexit, ImplicitShell, JobHost, StepGuard, StepKind, StepShell},
    triggers,
};
use crate::Diagnostic;

const MAX_SCRIPTS: usize = 512;
const MAX_EXTRACTED_BYTES: usize = 16 * 1024 * 1024;

/// Parses and extracts embedded shell scripts from a GitHub Actions YAML file.
pub(super) fn extract(file: &str, source: &str) -> Extraction {
    let root = match parse::parse(source) {
        Ok(Some(node)) => node,
        Ok(None) => return classify::empty_document(file),
        Err(error) => {
            return Extraction::fatal(Diagnostic::at(
                file,
                error.line,
                error.column,
                error.message,
            ));
        }
    };
    let mut state = Extractor {
        file,
        yaml_lines: LineMap::split_yaml_lines(source),
        scripts: Vec::new(),
        diagnostics: Vec::new(),
        fatal_error: None,
        run_steps: 0,
        total_bytes: 0,
        limit_hit: false,
    };
    match classify::classify(file, &root) {
        TargetKind::Workflow => state.extract_workflow(&root),
        TargetKind::CompositeAction => state.extract_composite(&root),
        TargetKind::NonCompositeAction => {}
        TargetKind::Unrecognized => {
            return Extraction::fatal(Diagnostic::in_file(
                file,
                "not a recognized GitHub Actions workflow or composite action".to_owned(),
            ));
        }
    }
    Extraction {
        scripts: state.scripts,
        diagnostics: state.diagnostics,
        fatal_error: state.fatal_error,
    }
}

struct Extractor<'src> {
    file: &'src str,
    yaml_lines: Vec<&'src str>,
    scripts: Vec<ExtractedScript>,
    diagnostics: Vec<Diagnostic>,
    fatal_error: Option<Diagnostic>,
    run_steps: usize,
    total_bytes: usize,
    limit_hit: bool,
}

struct WorkflowDefaults<'node> {
    shell: Option<&'node str>,
    working_dir: Option<&'node str>,
    env_names: BTreeSet<String>,
}

struct StepDefaults<'node> {
    shell: Option<&'node str>,
    working_dir: Option<&'node str>,
    implicit: ImplicitShell,
    runner_matrix: Option<String>,
    env_names: BTreeSet<String>,
    safe_matrix: BTreeSet<String>,
    origin: StepKind,
}

impl Extractor<'_> {
    fn extract_workflow(&mut self, root: &Node) {
        if root.as_map().is_none() {
            self.fatal(root, "invalid YAML: workflow root must be a mapping");
            return;
        }
        let Some(jobs_node) = root.get("jobs") else {
            self.fatal(root, "invalid YAML: workflow is missing `jobs`");
            return;
        };
        let Some(jobs) = jobs_node.as_map() else {
            self.fatal(jobs_node, "invalid YAML: `jobs` must be a mapping");
            return;
        };
        let mut env_names = context::default_runner_env();
        env_names.extend(context::collect_env(root.get("env")));
        let defaults = WorkflowDefaults {
            shell: context::default_run_field(root, "shell"),
            working_dir: context::default_run_field(root, "working-directory"),
            env_names,
        };
        for (_, job) in jobs {
            self.extract_job(job, &defaults);
        }
        if !self.limit_hit {
            self.diagnostics.extend(triggers::check(self.file, root));
        }
    }

    fn extract_job(&mut self, job: &Node, workflow: &WorkflowDefaults<'_>) {
        if job.get("uses").is_some() {
            return;
        }
        let Some(steps_node) = job.get("steps") else {
            return;
        };
        let Some(steps) = steps_node.as_seq() else {
            self.error(steps_node, "invalid YAML: `steps` must be a sequence");
            return;
        };
        let mut env_names = workflow.env_names.clone();
        env_names.extend(context::collect_env(job.get("env")));
        let host = if job.get("container").is_some() {
            JobHost::Container
        } else {
            JobHost::Runner
        };
        let runs_on = job.get("runs-on");
        let defaults = StepDefaults {
            shell: context::default_run_field(job, "shell").or(workflow.shell),
            working_dir: context::default_run_field(job, "working-directory")
                .or(workflow.working_dir),
            implicit: classify::implicit_from_runs_on(runs_on, host),
            runner_matrix: classify::runs_on_matrix_key(runs_on),
            env_names,
            safe_matrix: context::safe_matrix_keys(job),
            origin: StepKind::Workflow,
        };
        for step in steps {
            self.extract_step(step, &defaults);
        }
    }

    fn extract_composite(&mut self, root: &Node) {
        let Some(steps_node) = root.get("runs").and_then(|runs| runs.get("steps")) else {
            return;
        };
        let Some(steps) = steps_node.as_seq() else {
            self.fatal(
                steps_node,
                "invalid YAML: composite action `runs.steps` must be a sequence",
            );
            return;
        };
        let defaults = StepDefaults {
            shell: None,
            working_dir: None,
            implicit: ImplicitShell::Bash,
            runner_matrix: None,
            env_names: context::default_runner_env(),
            safe_matrix: BTreeSet::new(),
            origin: StepKind::Composite,
        };
        for step in steps {
            self.extract_step(step, &defaults);
        }
    }

    fn extract_step(&mut self, step: &Node, defaults: &StepDefaults<'_>) {
        if self.limit_hit {
            return;
        }
        let Some(run_node) = step.get("run") else {
            return;
        };
        let Some((raw_script, style)) = run_node.as_scalar() else {
            self.error(run_node, "invalid YAML: `run` must be a string");
            return;
        };
        if !self.check_limits(run_node, raw_script.len()) {
            return;
        }
        let line_map = LineMap::build(&self.yaml_lines, raw_script, style, run_node.span);
        let scrubbed = expressions::scrub(raw_script, &defaults.safe_matrix);
        self.diagnostics.extend(context::injection_diagnostics(
            self.file, &scrubbed, &line_map,
        ));
        let Some((dialect, errexit)) = self.resolve_step_shell(step, run_node, defaults) else {
            return;
        };
        let mut env_names = defaults.env_names.clone();
        env_names.extend(context::collect_env(step.get("env")));
        let working_dir = self.resolve_working_dir(step, run_node, defaults);
        self.scripts.push(ExtractedScript {
            dialect,
            errexit,
            scrubbed,
            line_map,
            env_names,
            working_dir,
        });
    }

    fn resolve_working_dir(
        &mut self,
        step: &Node,
        run_node: &Node,
        defaults: &StepDefaults<'_>,
    ) -> WorkingDir {
        let raw = step
            .get("working-directory")
            .and_then(Node::as_str)
            .or(defaults.working_dir);
        match raw {
            None => WorkingDir::WorkspaceRoot,
            Some(dir) if dir.contains("${{") => {
                self.note(
                    run_node,
                    "dynamic `working-directory` cannot be resolved statically".to_owned(),
                );
                WorkingDir::Dynamic
            }
            Some(dir) => WorkingDir::Static(dir.to_owned()),
        }
    }

    fn check_limits(&mut self, run_node: &Node, byte_len: usize) -> bool {
        if self.run_steps >= MAX_SCRIPTS {
            return self.hit_limit(
                run_node,
                "YAML file exceeds maximum of 512 embedded scripts",
            );
        }
        self.run_steps = self.run_steps.saturating_add(1);
        self.total_bytes = self.total_bytes.saturating_add(byte_len);
        if self.total_bytes > MAX_EXTRACTED_BYTES {
            return self.hit_limit(run_node, "embedded YAML scripts exceed 16 MiB");
        }
        true
    }

    fn hit_limit(&mut self, run_node: &Node, message: &str) -> bool {
        self.limit_hit = true;
        self.scripts.clear();
        self.fatal(run_node, message);
        false
    }

    fn resolve_step_shell(
        &mut self,
        step: &Node,
        run_node: &Node,
        defaults: &StepDefaults<'_>,
    ) -> Option<(Dialect, Errexit)> {
        let explicit = step.get("shell").and_then(Node::as_str).or(defaults.shell);
        let guard = StepGuard {
            step_if: step.get("if").and_then(Node::as_str),
            runner_matrix: defaults.runner_matrix.as_deref(),
        };
        match shell::resolve_step(explicit, defaults.implicit, defaults.origin, guard) {
            StepShell::Supported(dialect, errexit, note) => {
                if let Some(message) = note {
                    self.note(run_node, message);
                }
                Some((dialect, errexit))
            }
            StepShell::Skip(message) => {
                self.note(run_node, message);
                None
            }
            StepShell::Error(message) => {
                self.error(run_node, &message);
                None
            }
        }
    }

    fn fatal(&mut self, node: &Node, message: &str) {
        let diag = Diagnostic::at(self.file, node.line(), node.column(), message.to_owned());
        self.diagnostics.push(diag.clone());
        self.fatal_error = Some(diag);
    }

    fn error(&mut self, node: &Node, message: &str) {
        let diag = Diagnostic::at(self.file, node.line(), node.column(), message.to_owned());
        self.diagnostics.push(diag);
    }

    fn note(&mut self, node: &Node, message: String) {
        let diag = Diagnostic::at(self.file, node.line(), node.column(), message).into_note();
        self.diagnostics.push(diag);
    }
}
