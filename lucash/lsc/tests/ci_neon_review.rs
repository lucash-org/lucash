//! Regression tests for false passes identified by independent review.

#[cfg(test)]
mod tests {
    use std::{fs, process::Command};

    fn check(dir: &tempfile::TempDir, args: &[&str]) -> (Option<i32>, String) {
        let result = Command::new(env!("CARGO_BIN_EXE_lsc"))
            .current_dir(dir.path())
            .env_remove("LUCASH_LEVEL")
            .args(args)
            .output()
            .unwrap();
        (
            result.status.code(),
            String::from_utf8_lossy(&result.stdout).into_owned()
                + &String::from_utf8_lossy(&result.stderr),
        )
    }

    #[test]
    fn substitution_inherits_strict_from_cli_and_outer_directive() {
        let dir = tempfile::tempdir().unwrap();
        let source = "echo \"$(\nfunction g() {\n  var y: number = 1\n  echo \"$y\"\n}\ng\n)\"\n";
        fs::write(dir.path().join("nested.lsh"), source).unwrap();
        let (status_1, output_1) = check(&dir, &["--ci", "--level", "strict", "nested.lsh"]);
        assert_eq!(status_1, Some(1), "{output_1}");
        assert!(
            output_1.contains("function `g` has no typed signature"),
            "{output_1}"
        );
        fs::write(
            dir.path().join("nested.lsh"),
            format!("# typed: strict\n{source}"),
        )
        .unwrap();
        let (directive_status, directive_output) = check(&dir, &["--ci", "nested.lsh"]);
        assert_eq!(directive_status, Some(1), "{directive_output}");
        assert!(
            directive_output.contains("function `g` has no typed signature"),
            "{directive_output}"
        );
        fs::write(
            dir.path().join("nested.lsh"),
            source.replace("g()", "g(): boolean"),
        )
        .unwrap();
        let (status_2, output_2) = check(&dir, &["--ci", "--level", "strict", "nested.lsh"]);
        assert_eq!(status_2, Some(0), "{output_2}");
    }

    #[test]
    fn nested_contracts_prove_and_refute_with_actual_solver() {
        if Command::new("z3").arg("-version").output().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = "# typed: strong\necho \"$(\nfunction check(n: integer): boolean\n  requires n >= 1\n  ensures n > 0\n{\n  return 0\n}\ncheck 1\n)\"\n";
        let path = dir.path().join("nested.lsh");
        fs::write(&path, source).unwrap();
        let (status_3, output_3) = check(&dir, &["--ci", "--verify", "nested.lsh"]);
        assert_eq!(status_3, Some(0), "{output_3}");
        assert!(output_3.contains("proven"), "{output_3}");
        fs::write(&path, source.replace("n >= 1", "n >= 0")).unwrap();
        let (status_4, output_4) = check(&dir, &["--ci", "--verify", "nested.lsh"]);
        assert_eq!(status_4, Some(1), "{output_4}");
        assert!(
            output_4.contains("counterexample") && output_4.contains("cannot prove"),
            "{output_4}"
        );
    }

    #[test]
    fn rejects_unreadable_nested_and_transitive_imports_but_accepts_valid_graph() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("bad.lsh"), [0xff]).unwrap();
        fs::write(
            root.join("mid.lsh"),
            "import { g } from \"./bad.lsh\"\nexport function f(): boolean { g; }\n",
        )
        .unwrap();
        fs::write(
            root.join("transitive.lsh"),
            "import { f } from \"./mid.lsh\"\nf\n",
        )
        .unwrap();
        fs::write(
            root.join("nested.lsh"),
            "out=$(\nimport { g } from \"./bad.lsh\"\ng\n)\n",
        )
        .unwrap();
        for name in ["nested.lsh", "transitive.lsh"] {
            let (status_5, output_5) = check(&dir, &["--ci", name]);
            assert_eq!(status_5, Some(1), "{output_5}");
            assert!(
                output_5.contains("cannot import \"./bad.lsh\""),
                "{output_5}"
            );
        }
        fs::write(
            root.join("bad.lsh"),
            "export function g(): boolean { echo ok; }\n",
        )
        .unwrap();
        for name in ["nested.lsh", "transitive.lsh"] {
            let (status_6, output_6) = check(&dir, &["--ci", name]);
            assert_eq!(status_6, Some(0), "{output_6}");
        }
    }

    #[test]
    fn helper_text_in_literals_and_comments_is_not_a_raw_declaration() {
        let dir = tempfile::tempdir().unwrap();
        for expression in ["\"__lucash_declare\"", "'__lucash_type'"] {
            let source = format!(
                "function f() {{\n  var label: string = {expression}\n  label=next\n  echo \"$label\"\n}}\nf\n"
            );
            fs::write(dir.path().join("literal.lsh"), source).unwrap();
            let (status_7, output_7) = check(&dir, &["--ci", "literal.lsh"]);
            assert_eq!(status_7, Some(0), "{output_7}");
        }
        fs::write(dir.path().join("literal.lsh"), "function f() {\n  local label: string = \"ordinary\" # __lucash_declare\n  label=next\n  echo \"$label\"\n}\nf\n").unwrap();
        let (status_8, output_8) = check(&dir, &["--ci", "literal.lsh"]);
        assert_eq!(status_8, Some(0), "{output_8}");
        fs::write(
            dir.path().join("literal.lsh"),
            "f() { __lucash_declare var x string a file 1; x=two; }\n",
        )
        .unwrap();
        let (status_9, output_9) = check(&dir, &["--ci", "literal.lsh"]);
        assert_eq!(status_9, Some(1), "{output_9}");
        assert!(output_9.contains("[missing-local] `x`"), "{output_9}");
    }

    #[test]
    fn dialect_recognizes_quoted_split_environment_and_wrapped_interpreters() {
        let dir = tempfile::tempdir().unwrap();
        for (shebang, expected) in [
            ("#!/usr/bin/env -SFOO=1 lucash", "lucash\n"),
            ("#!/usr/bin/env --split-string=\"-i lucash\"", "lucash\n"),
            ("#!/usr/bin/env -P /usr/local/bin lucash", "lucash\n"),
            ("#!/usr/bin/env -S FOO=\"a b\" lucash", "lucash\n"),
            ("#!/usr/bin/env -SFOO=\"a b\" lucash", "lucash\n"),
            (
                "#!/usr/bin/env --split-string=FOO=\"a b\" lucash",
                "lucash\n",
            ),
            (
                "#!/command/with-contenv env -S FOO=\"a b\" lucash",
                "lucash\n",
            ),
            ("#!/command/with-contenv env bash lucash", "bash\n"),
        ] {
            fs::write(dir.path().join("script"), format!("{shebang}\necho ok\n")).unwrap();
            let (status_10, output_10) = check(&dir, &["--dialect", "script"]);
            assert_eq!(status_10, Some(0), "{output_10}");
            assert_eq!(output_10, expected, "{shebang}");
        }
    }

    #[test]
    fn multiple_files_preserve_failure_and_reject_large_sources() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("good.sh"), "echo ok\n").unwrap();
        fs::write(dir.path().join("bad.sh"), "cp $src /tmp\n").unwrap();
        let (status_11, output_11) = check(&dir, &["--ci", "good.sh", "bad.sh"]);
        assert_eq!(status_11, Some(1), "{output_11}");
        assert!(
            output_11.contains("bad.sh:1:") && !output_11.contains("good.sh:"),
            "{output_11}"
        );
        fs::File::create(dir.path().join("large.sh"))
            .unwrap()
            .set_len(16 * 1024 * 1024 + 1)
            .unwrap();
        let (status_12, output_12) = check(&dir, &["--dialect", "large.sh"]);
        assert_eq!(status_12, Some(1), "{output_12}");
        assert!(output_12.contains("source exceeds 16 MiB"), "{output_12}");
        let (status_13, output_13) = check(&dir, &["--ci", "."]);
        assert_eq!(status_13, Some(1), "{output_13}");
        assert!(output_13.contains("not a regular file"), "{output_13}");
    }
    #[test]
    fn typed_expression_substitutions_are_audited_but_literals_are_not_executed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("typed.lsh");
        fs::write(&path, "var out: string = \"$(cp $src /tmp)\"\n").unwrap();
        let (bad_status, bad_output) = check(&dir, &["--ci", "typed.lsh"]);
        assert_eq!(bad_status, Some(1), "{bad_output}");
        assert!(bad_output.contains("[unsafe-split]"), "{bad_output}");
        fs::write(&path, "var out: string = \"$(printf x)\"\n").unwrap();
        let (safe_status, safe_output) = check(&dir, &["--ci", "typed.lsh"]);
        assert_eq!(safe_status, Some(0), "{safe_output}");
        fs::write(&path, "var out: string = '$(cp $src /tmp)'\n").unwrap();
        let (literal_status, literal_output) = check(&dir, &["--ci", "typed.lsh"]);
        assert_eq!(literal_status, Some(0), "{literal_output}");
    }

    #[test]
    fn nested_strict_keeps_declared_outer_environment_names() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("outer.lsh");
        let source = "# typed: strict\nvar NAME: string = \"ok\"\necho \"$(echo \"$NAME\")\"\n";
        fs::write(&path, source).unwrap();
        let (good_status, good_output) = check(&dir, &["--ci", "outer.lsh"]);
        assert_eq!(good_status, Some(0), "{good_output}");
        fs::write(&path, source.replace("$NAME", "$OTHER")).unwrap();
        let (bad_status, bad_output) = check(&dir, &["--ci", "outer.lsh"]);
        assert_eq!(bad_status, Some(1), "{bad_output}");
        assert!(
            bad_output.contains("`OTHER` comes from the environment"),
            "{bad_output}"
        );
    }

    #[test]
    fn recursive_dependency_graph_is_cycle_safe_and_reports_syntax_errors() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.lsh"), "import \"./b.lsh\"\n").unwrap();
        let other = dir.path().join("b.lsh");
        fs::write(&other, "import \"./a.lsh\"\n").unwrap();
        let (good_status, good_output) = check(&dir, &["--ci", "a.lsh"]);
        assert_eq!(good_status, Some(0), "{good_output}");
        fs::write(&other, "if then\n").unwrap();
        let (bad_status, bad_output) = check(&dir, &["--ci", "a.lsh"]);
        assert_eq!(bad_status, Some(1), "{bad_output}");
        assert!(
            bad_output.contains("b.lsh: error: syntax error"),
            "{bad_output}"
        );
    }
    #[test]
    fn nested_strict_respects_environment_floor() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("script"),
            "echo \"$(\nfunction g() { echo ok; }\ng\n)\"\n",
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_lsc"))
            .current_dir(dir.path())
            .env("LUCASH_LEVEL", "strict")
            .args(["--ci", "script"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("function `g` has no typed signature")
        );
    }
    #[test]
    fn portable_target_and_ci_modes_cannot_be_combined_in_either_order() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("script"), "echo ok\n").unwrap();
        for flag in ["--audit", "--ci", "--dialect"] {
            for args in [
                ["--target", "bash", flag, "script"],
                [flag, "--target", "bash", "script"],
            ] {
                let (status, output) = check(&dir, &args);
                assert_eq!(status, Some(2), "{output}");
                assert!(output.contains("cannot be combined"), "{output}");
            }
        }
    }
}
