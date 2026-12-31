//! High-signal dangerous trigger checks for GitHub Actions workflows.

use std::collections::BTreeMap;

use super::{
    parse::Node,
    trigger_rules::{
        EnvTaint, expr_inner, is_untrusted_ref, is_untrusted_repository, merge_env_taint,
        normalize_context_access, run_checks_out_untrusted, run_downloads_artifact,
        untrusted_names,
    },
};
use crate::Diagnostic;

const MAX_TRIGGER_SCRIPTS: usize = 512;
const MAX_TRIGGER_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TriggerRisk {
    None,
    PullRequestTarget,
    WorkflowRun,
    Both,
}

impl TriggerRisk {
    const fn has_any(self) -> bool {
        !matches!(self, Self::None)
    }

    const fn has_workflow_run(self) -> bool {
        matches!(self, Self::WorkflowRun | Self::Both)
    }

    const fn label(self) -> &'static str {
        match self {
            Self::None => "",
            Self::PullRequestTarget => "pull_request_target",
            Self::WorkflowRun => "workflow_run",
            Self::Both => "pull_request_target/workflow_run",
        }
    }
}

#[derive(Default)]
struct TriggerBudget {
    scripts: usize,
    bytes: usize,
    exhausted: bool,
}

impl TriggerBudget {
    const fn consume(&mut self, byte_len: usize) -> bool {
        if self.exhausted || self.scripts >= MAX_TRIGGER_SCRIPTS {
            self.exhausted = true;
            return false;
        }
        self.scripts = self.scripts.saturating_add(1);
        self.bytes = self.bytes.saturating_add(byte_len);
        if self.bytes > MAX_TRIGGER_BYTES {
            self.exhausted = true;
            return false;
        }
        true
    }
}

/// Inspects a GitHub Actions workflow root for pwn-request trigger patterns.
pub(super) fn check(file: &str, root: &Node) -> Vec<Diagnostic> {
    let risk = detect_triggers(root.get("on"));
    if !risk.has_any() {
        return Vec::new();
    }
    let Some(jobs) = root.get("jobs").and_then(Node::as_map) else {
        return Vec::new();
    };
    let workflow_env = merge_env_taint(&BTreeMap::new(), root.get("env"));
    let mut diagnostics = Vec::new();
    let mut budget = TriggerBudget::default();
    for (_, job) in jobs {
        if budget.exhausted {
            break;
        }
        let mut checker = JobChecker {
            file,
            risk,
            workflow_env: &workflow_env,
            diagnostics: &mut diagnostics,
            budget: &mut budget,
            untrusted_checkout: None,
            untrusted_artifact: None,
            reported_checkout: false,
            reported_artifact: false,
        };
        checker.check_job(job);
    }
    diagnostics
}

fn detect_triggers(on_node: Option<&Node>) -> TriggerRisk {
    let Some(node) = on_node else {
        return TriggerRisk::None;
    };
    let mut has_prt = false;
    let mut has_wrun = false;
    if let Some(name) = node.as_str() {
        mark_trigger(name, &mut has_prt, &mut has_wrun);
    } else if let Some(items) = node.as_seq() {
        for item in items {
            if let Some(name) = item.as_str() {
                mark_trigger(name, &mut has_prt, &mut has_wrun);
            }
        }
    } else if let Some(entries) = node.as_map() {
        for (key, _) in entries {
            if let Some(name) = key.as_str() {
                mark_trigger(name, &mut has_prt, &mut has_wrun);
            }
        }
    }
    match (has_prt, has_wrun) {
        (true, true) => TriggerRisk::Both,
        (true, false) => TriggerRisk::PullRequestTarget,
        (false, true) => TriggerRisk::WorkflowRun,
        (false, false) => TriggerRisk::None,
    }
}

fn mark_trigger(name: &str, has_prt: &mut bool, has_wrun: &mut bool) {
    match name.trim().to_ascii_lowercase().as_str() {
        "pull_request_target" => *has_prt = true,
        "workflow_run" => *has_wrun = true,
        _ => {}
    }
}

struct JobChecker<'ctx> {
    file: &'ctx str,
    risk: TriggerRisk,
    workflow_env: &'ctx BTreeMap<String, EnvTaint>,
    diagnostics: &'ctx mut Vec<Diagnostic>,
    budget: &'ctx mut TriggerBudget,
    untrusted_checkout: Option<(usize, usize)>,
    untrusted_artifact: Option<(usize, usize)>,
    reported_checkout: bool,
    reported_artifact: bool,
}

impl JobChecker<'_> {
    fn check_job(&mut self, job: &Node) {
        let Some(steps) = job.get("steps").and_then(Node::as_seq) else {
            return;
        };
        let job_env = merge_env_taint(self.workflow_env, job.get("env"));
        for step in steps {
            if let Some(uses_node) = step.get("uses")
                && let Some(uses) = uses_node.as_str()
            {
                self.inspect_uses(step, uses_node, uses.trim());
            }
            if let Some(run_node) = step.get("run")
                && !self.inspect_run(step, run_node, &job_env)
            {
                return;
            }
        }
    }

    fn inspect_uses(&mut self, step: &Node, uses_node: &Node, uses: &str) {
        let lower = uses.to_ascii_lowercase();
        if is_action(&lower, "actions/checkout") {
            self.inspect_checkout(step);
            return;
        }
        if self.risk.has_workflow_run()
            && (is_action(&lower, "actions/download-artifact")
                || is_action(&lower, "dawidd6/action-download-artifact"))
        {
            if has_external_run_target(step) {
                self.untrusted_artifact = Some((uses_node.line(), uses_node.column()));
            }
            return;
        }
        if self.risk.has_workflow_run() && is_action(&lower, "actions/github-script") {
            if script_downloads_artifact(step) {
                self.untrusted_artifact = Some((uses_node.line(), uses_node.column()));
            }
            return;
        }
        if uses.starts_with("./") {
            self.report_checkout(format!(
                "[gha-dangerous-trigger] `{}` checks out an untrusted ref and then runs local action `{uses}` in a privileged context",
                self.risk.label()
            ));
            self.report_artifact();
        }
    }

    fn inspect_checkout(&mut self, step: &Node) {
        let Some(with) = step.get("with") else {
            return;
        };
        if let Some(ref_node) = with.get_ci("ref")
            && ref_node.as_str().is_some_and(is_untrusted_ref)
        {
            self.untrusted_checkout = Some((ref_node.line(), ref_node.column()));
            return;
        }
        if let Some(repo_node) = with.get_ci("repository")
            && repo_node.as_str().is_some_and(is_untrusted_repository)
        {
            self.untrusted_checkout = Some((repo_node.line(), repo_node.column()));
        }
    }

    fn inspect_run(
        &mut self,
        step: &Node,
        run_node: &Node,
        job_env: &BTreeMap<String, EnvTaint>,
    ) -> bool {
        if let Some(text) = run_node.as_str() {
            if !self.budget.consume(text.len()) {
                return false;
            }
            let step_env = merge_env_taint(job_env, step.get("env"));
            let untrusted = untrusted_names(&step_env);
            if self.untrusted_checkout.is_none() && run_checks_out_untrusted(text, &untrusted) {
                self.untrusted_checkout = Some((run_node.line(), run_node.column()));
            }
            if self.risk.has_workflow_run()
                && self.untrusted_artifact.is_none()
                && run_downloads_artifact(text)
            {
                self.untrusted_artifact = Some((run_node.line(), run_node.column()));
            }
        }
        self.report_checkout(format!(
            "[gha-dangerous-trigger] `{}` checks out an untrusted ref and then executes `run:` in a privileged context",
            self.risk.label()
        ));
        self.report_artifact();
        true
    }

    fn report_checkout(&mut self, message: String) {
        if let Some((line, col)) = self.untrusted_checkout
            && !self.reported_checkout
        {
            self.reported_checkout = true;
            self.diagnostics
                .push(Diagnostic::at(self.file, line, col, message));
        }
    }

    fn report_artifact(&mut self) {
        if let Some((line, col)) = self.untrusted_artifact
            && !self.reported_artifact
        {
            self.reported_artifact = true;
            let message = "[gha-dangerous-trigger] `workflow_run` downloads artifacts from an untrusted workflow and executes commands or a local action in a privileged context".to_owned();
            self.diagnostics
                .push(Diagnostic::at(self.file, line, col, message));
        }
    }
}

fn is_action(lower: &str, name: &str) -> bool {
    lower == name || lower.starts_with(&format!("{name}@"))
}

fn has_external_run_target(step: &Node) -> bool {
    let Some(with) = step.get("with") else {
        return false;
    };
    if let Some(run_id) = with.get_ci("run-id").or_else(|| with.get_ci("run_id")) {
        return run_id.as_str().is_none_or(|val| {
            let norm = normalize_context_access(&val.to_ascii_lowercase());
            expr_inner(&norm) != Some("github.run_id")
        });
    }
    ["workflow", "commit", "pr", "branch"]
        .iter()
        .any(|key| with.get_ci(key).is_some())
}

fn script_downloads_artifact(step: &Node) -> bool {
    step.get("with")
        .and_then(|with| with.get_ci("script"))
        .and_then(Node::as_str)
        .is_some_and(|script| script.to_ascii_lowercase().contains("downloadartifact"))
}
