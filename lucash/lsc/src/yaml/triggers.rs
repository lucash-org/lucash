//! High-signal dangerous trigger checks for GitHub Actions workflows.

use super::parse::Node;
use crate::Diagnostic;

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

/// Inspects a GitHub Actions workflow root for pwn-request trigger patterns.
pub(super) fn check(file: &str, root: &Node) -> Vec<Diagnostic> {
    let risk = detect_triggers(root.get("on"));
    if !risk.has_any() {
        return Vec::new();
    }
    let Some(jobs) = root.get("jobs").and_then(Node::as_map) else {
        return Vec::new();
    };
    let mut diagnostics = Vec::new();
    for (_, job) in jobs {
        let mut checker = JobChecker::new(file, risk, &mut diagnostics);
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
    diagnostics: &'ctx mut Vec<Diagnostic>,
    untrusted_checkout: Option<(usize, usize)>,
    untrusted_artifact: Option<(usize, usize)>,
    reported_checkout: bool,
    reported_artifact: bool,
}

impl<'ctx> JobChecker<'ctx> {
    const fn new(
        file: &'ctx str,
        risk: TriggerRisk,
        diagnostics: &'ctx mut Vec<Diagnostic>,
    ) -> Self {
        Self {
            file,
            risk,
            diagnostics,
            untrusted_checkout: None,
            untrusted_artifact: None,
            reported_checkout: false,
            reported_artifact: false,
        }
    }

    fn check_job(&mut self, job: &Node) {
        let Some(steps) = job.get("steps").and_then(Node::as_seq) else {
            return;
        };
        for step in steps {
            if let Some(uses_node) = step.get("uses")
                && let Some(uses) = uses_node.as_str()
            {
                self.inspect_uses(step, uses_node, uses.trim());
            }
            if let Some(run_node) = step.get("run") {
                self.inspect_run(run_node);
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
        }
    }

    fn inspect_checkout(&mut self, step: &Node) {
        let Some(with) = step.get("with") else {
            return;
        };
        if let Some(ref_node) = with.get("ref")
            && ref_node.as_str().is_some_and(is_untrusted_ref)
        {
            self.untrusted_checkout = Some((ref_node.line(), ref_node.column()));
            return;
        }
        if let Some(repo_node) = with.get("repository")
            && repo_node.as_str().is_some_and(is_untrusted_repository)
        {
            self.untrusted_checkout = Some((repo_node.line(), repo_node.column()));
        }
    }

    fn inspect_run(&mut self, run_node: &Node) {
        if let Some(text) = run_node.as_str() {
            if self.untrusted_checkout.is_none() && run_checks_out_untrusted(text) {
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
            let message = "[gha-dangerous-trigger] `workflow_run` downloads artifacts from an untrusted workflow and executes `run:` in a privileged context".to_owned();
            self.diagnostics
                .push(Diagnostic::at(self.file, line, col, message));
        }
    }
}

fn is_action(lower: &str, name: &str) -> bool {
    lower == name || lower.starts_with(&format!("{name}@"))
}

fn has_external_run_target(step: &Node) -> bool {
    step.get("with").is_some_and(|with| {
        with.get("run-id").is_some()
            || with.get("run_id").is_some()
            || with.get("workflow").is_some()
    })
}

fn script_downloads_artifact(step: &Node) -> bool {
    step.get("with")
        .and_then(|with| with.get("script"))
        .and_then(Node::as_str)
        .is_some_and(|script| script.to_ascii_lowercase().contains("downloadartifact"))
}

fn run_checks_out_untrusted(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("gh pr checkout")
        || (lower.contains("git fetch") && lower.contains("pull/"))
        || (lower.contains("git checkout")
            && (lower.contains("pull_request.head")
                || lower.contains("head_ref")
                || lower.contains("workflow_run.head")
                || lower.contains("fetch_head")))
}

fn run_downloads_artifact(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("gh run download") || (lower.contains("gh api") && lower.contains("/artifacts"))
}

fn expr_inner(lower: &str) -> Option<&str> {
    lower
        .trim()
        .strip_prefix("${{")
        .and_then(|rest| rest.strip_suffix("}}"))
        .map(str::trim)
}

fn is_untrusted_ref(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if lower.contains("pull_request.head")
        || lower.contains("github.head_ref")
        || lower.contains("refs/pull/")
        || lower.contains("workflow_run.head")
    {
        return true;
    }
    if !lower.contains("${{") {
        return false;
    }
    !matches!(
        expr_inner(&lower),
        Some(
            "github.base_ref"
                | "github.event.pull_request.base.sha"
                | "github.event.pull_request.base.ref"
                | "github.event.repository.default_branch"
                | "github.sha"
                | "github.ref"
                | "github.ref_name"
        )
    )
}

fn is_untrusted_repository(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if lower.contains("pull_request.head") || lower.contains("workflow_run.head") {
        return true;
    }
    lower.contains("${{")
        && !matches!(
            expr_inner(&lower),
            Some("github.repository" | "github.event.repository.full_name")
        )
}
