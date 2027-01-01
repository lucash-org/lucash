//! Unit tests for YAML parsing, shell classification, expressions, remapping, and triggers.

use super::{
    check, classify,
    expressions::scrub,
    extract_json,
    parse::{self, parse},
    shell::{self, Dialect, ImplicitShell, Resolution, StepGuard, StepKind, StepShell},
    trigger_rules, triggers,
};
use crate::Level;

#[test]
fn shell_resolution_covers_supported_custom_wrappers_and_exe() {
    for (spec, dialect, errexit) in [
        ("bash", Dialect::Bash, shell::Errexit::DefaultOn),
        ("sh", Dialect::Sh, shell::Errexit::DefaultOn),
        (
            "/usr/bin/env dash -e {0}",
            Dialect::Dash,
            shell::Errexit::DefaultOn,
        ),
        (
            "/bin/busybox ash {0}",
            Dialect::Busybox,
            shell::Errexit::Custom,
        ),
        (
            "/usr/bin/with-contenv env lucash --strict {0}",
            Dialect::Lucash,
            shell::Errexit::Custom,
        ),
        (
            "sudo bash -euo pipefail {0}",
            Dialect::Bash,
            shell::Errexit::DefaultOn,
        ),
        ("bash.exe {0}", Dialect::Bash, shell::Errexit::Custom),
    ] {
        assert_eq!(
            shell::resolve(spec),
            Resolution::Supported(dialect, errexit),
            "{spec}"
        );
    }
}

#[test]
fn shell_resolution_rejects_unsupported_and_invalid_specs() {
    assert_eq!(
        shell::resolve("pwsh"),
        Resolution::Unsupported("pwsh".to_owned())
    );
    assert_eq!(
        shell::resolve("/bin/busybox awk {0}"),
        Resolution::Unsupported("/bin/busybox awk {0}".to_owned())
    );
    assert_eq!(
        shell::resolve("${{ matrix.shell }}"),
        Resolution::Unsupported("${{ matrix.shell }}".to_owned())
    );
    assert!(matches!(shell::resolve("   "), Resolution::Invalid(_)));
    assert!(matches!(
        shell::resolve("bash 'unterminated"),
        Resolution::Invalid(_)
    ));
}

#[test]
fn implicit_runs_on_detects_windows_unix_array_mapping_and_dynamic() {
    let win = parse("my-windows-runner").unwrap().unwrap();
    assert_eq!(
        classify::implicit_from_runs_on(Some(&win), shell::JobHost::Runner),
        ImplicitShell::WindowsPwsh
    );
    let dyn_matrix = parse("${{ matrix.os }}").unwrap().unwrap();
    assert_eq!(
        classify::implicit_from_runs_on(Some(&dyn_matrix), shell::JobHost::Runner),
        ImplicitShell::AmbiguousBash
    );
    let mapped = parse("labels: [self-hosted, linux]").unwrap().unwrap();
    assert_eq!(
        classify::implicit_from_runs_on(Some(&mapped), shell::JobHost::Runner),
        ImplicitShell::Bash
    );
    assert_eq!(
        classify::implicit_from_runs_on(Some(&mapped), shell::JobHost::Container),
        ImplicitShell::Sh
    );
    assert_eq!(
        shell::resolve_step(
            None,
            ImplicitShell::WindowsPwsh,
            StepKind::Workflow,
            StepGuard::default()
        ),
        StepShell::Skip("skipping run step with default Windows shell `pwsh`".into())
    );
    assert!(matches!(
        shell::resolve_step(
            None,
            ImplicitShell::Bash,
            StepKind::Composite,
            StepGuard::default()
        ),
        StepShell::Error(_)
    ));
}

#[test]
fn expression_scrubber_handles_literals_unclosed_and_escaped_quotes() {
    let empty = std::collections::BTreeSet::new();
    let safe = scrub(
        "echo ${{ true }} ${{ false }} ${{ 42 }} ${{ -3.14 }}",
        &empty,
    );
    assert_eq!(safe.findings, Vec::new());
    assert_eq!(safe.lines.len(), 1);

    let escaped = scrub("echo ${{ 'it''s }}' || github.head_ref }}", &empty);
    assert_eq!(escaped.findings.len(), 1);
    assert_eq!(
        escaped.findings[0].expression,
        "'it''s }}' || github.head_ref"
    );

    let unclosed = scrub("echo ${{ unclosed", &empty);
    assert_eq!(unclosed.findings, Vec::new());
    assert_eq!(unclosed.text, "echo ${{ unclosed");
}

#[test]
fn parser_rejects_deep_nesting_multi_doc_and_unknown_alias() {
    let deep = format!("{}{}", "[".repeat(70), "]".repeat(70));
    assert!(parse(&deep).unwrap_err().message.contains("64 levels"));

    let multi = "---\na: 1\n---\nb: 2\n";
    assert!(
        parse(multi)
            .unwrap_err()
            .message
            .contains("multiple documents")
    );

    let bad_alias = "a: *missing\n";
    assert!(parse(bad_alias).unwrap_err().message.contains("YAML"));

    let valid_alias = "a: &x [1, 2]\nb: *x\n";
    let root = parse(valid_alias).unwrap().unwrap();
    assert_eq!(
        root.get("b").and_then(parse::Node::as_seq).map(<[_]>::len),
        Some(2)
    );
}

#[test]
fn github_extractor_handles_empty_reusable_and_malformed_steps() {
    let empty = check(".github/workflows/empty.yml", "", Level::Basic, None);
    assert!(
        empty
            .iter()
            .any(|diag| diag.to_string().contains("empty workflow"))
    );
    let non_wf = check("data.yml", "foo: bar\n", Level::Basic, None);
    assert!(
        non_wf
            .iter()
            .any(|diag| diag.to_string().contains("not a recognized"))
    );
    let reusable =
        "on: push\njobs:\n  call:\n    uses: org/repo/.github/workflows/shared.yml@main\n";
    assert_eq!(
        check(".github/workflows/call.yml", reusable, Level::Basic, None),
        Vec::new()
    );
    let bad_run =
        "on: push\njobs:\n  b:\n    runs-on: ubuntu-latest\n    steps:\n      - run: [1, 2]\n";
    let bad_diags = check(".github/workflows/bad.yml", bad_run, Level::Basic, None);
    assert!(
        bad_diags
            .iter()
            .any(|diag| diag.to_string().contains("`run` must be a string"))
    );
    assert_eq!(
        extract_json(".github/workflows/bad.yml", bad_run).unwrap(),
        "{\"scripts\":[]}"
    );
}

#[test]
fn workflow_run_gh_run_download_and_dawidd6_trigger_diagnostic() {
    for yaml in [
        "on: [workflow_run]\njobs:\n  dl:\n    runs-on: ubuntu-latest\n    steps:\n      - run: gh run download\n",
        "on: workflow_run\njobs:\n  dl:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: dawidd6/action-download-artifact@v3\n        with:\n          pr: ${{ github.event.workflow_run.pull_requests[0].number }}\n      - run: echo ok\n",
    ] {
        let root = parse(yaml).unwrap().unwrap();
        let trigger_diags = triggers::check(".github/workflows/dl.yml", &root);
        assert!(
            trigger_diags
                .iter()
                .any(|diag| diag.to_string().contains("[gha-dangerous-trigger]")),
            "{yaml}"
        );
    }
}

#[test]
fn windows_only_condition_handles_nested_negated_and_or_groups() {
    for (expr, expected) in [
        ("(runner.os == 'Windows' && matrix.x)", true),
        ("((matrix.x && (runner.os == 'Windows' && matrix.y)))", true),
        ("(matrix.a) && (runner.os == 'Windows')", true),
        ("!(runner.os == 'Windows' && matrix.x)", false),
        ("(runner.os == 'Windows' && matrix.x) || matrix.y", false),
        ("runner.os == 'Windows' && (a || b)", false),
    ] {
        assert_eq!(
            classify::is_windows_only_condition(Some(expr), Some("matrix.os")),
            expected,
            "{expr}"
        );
    }
}

#[test]
fn untrusted_var_tracking_preserves_taint_across_transforms_fallbacks_and_copies() {
    let env = std::collections::BTreeSet::from(["ref".to_owned()]);
    for script in [
        "REF=\"${REF#refs/heads/}\"\ngit checkout \"$REF\"",
        "if [ -z \"$REF\" ]; then\n  REF=main\nfi\ngit checkout \"$REF\"",
        "REF=main git status\ngit checkout \"$REF\"",
        "B=\"$REF\"\ngit checkout \"$B\"",
    ] {
        assert!(
            trigger_rules::run_checks_out_untrusted(script, &env),
            "{script}"
        );
    }
    let empty = std::collections::BTreeSet::new();
    assert!(!trigger_rules::run_checks_out_untrusted(
        "REF=main\ngit checkout \"$REF\"\nREF=\"${{ github.event.pull_request.head.sha }}\"\necho \"$REF\"",
        &empty
    ));
}
