use std::{fs, path::Path};

use crate::{Level, Script, check_script};

const UNTYPED: &str = "check() {\n  echo checked\n}\n";

const STRICT_PROJECT: &str = "[types]\nlevel = \"strict\"\n";

fn project_with(files: &[(&str, &str)]) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    for (name, contents) in files {
        let path = directory.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    directory
}

fn messages_for(directory: &Path, name: &str) -> Vec<String> {
    let path = directory.join(name);
    let source = fs::read_to_string(&path).unwrap();
    check_script(&Script {
        name,
        path: &path,
        source: &source,
        floor: Level::Off,
        packages: crate::Mode::ReadOnly,
    })
    .iter()
    .map(ToString::to_string)
    .collect()
}

const STRICT_ERROR: &str = "error: function `check` has no typed signature";

#[test]
fn a_file_in_a_project_gets_the_level_of_lucash_toml() {
    let project = project_with(&[("lucash.toml", STRICT_PROJECT), ("deploy.lsh", UNTYPED)]);

    assert_eq!(
        messages_for(project.path(), "deploy.lsh"),
        [format!("deploy.lsh:1:1: {STRICT_ERROR}")]
    );
}

#[test]
fn a_file_in_a_folder_of_a_project_gets_the_level_of_lucash_toml() {
    let project = project_with(&[("lucash.toml", STRICT_PROJECT), ("bin/deploy.lsh", UNTYPED)]);

    assert_eq!(
        messages_for(project.path(), "bin/deploy.lsh"),
        [format!("bin/deploy.lsh:1:1: {STRICT_ERROR}")]
    );
}

#[test]
fn the_nearest_lucash_toml_is_the_project() {
    let project = project_with(&[
        ("lucash.toml", STRICT_PROJECT),
        ("tools/lucash.toml", "[package]\nname = \"tools\"\n"),
        ("tools/deploy.lsh", UNTYPED),
    ]);

    assert_eq!(
        messages_for(project.path(), "tools/deploy.lsh"),
        Vec::<String>::new()
    );
}

#[test]
fn a_directive_below_the_project_level_does_not_lower_it() {
    let project = project_with(&[
        ("lucash.toml", STRICT_PROJECT),
        ("deploy.lsh", &format!("# typed: off\n{UNTYPED}")),
    ]);

    assert_eq!(
        messages_for(project.path(), "deploy.lsh"),
        [format!("deploy.lsh:2:1: {STRICT_ERROR}")]
    );
}

#[test]
fn an_unknown_level_or_a_level_that_is_not_text_is_an_error() {
    for (toml, problem) in [
        (
            "[types]\nlevel = \"loud\"\n",
            "unknown level \"loud\"; use off, basic, strict, or strong",
        ),
        (
            "[types]\nlevel = 3\n",
            "`level` in the [types] table must be text",
        ),
    ] {
        let project = project_with(&[("lucash.toml", toml), ("deploy.lsh", UNTYPED)]);
        let config = project.path().join("lucash.toml");

        assert_eq!(
            messages_for(project.path(), "deploy.lsh"),
            [format!(
                "deploy.lsh: error: {}: {problem}",
                config.display()
            )]
        );
    }
}

#[test]
fn a_lucash_toml_that_is_not_valid_is_an_error() {
    let project = project_with(&[("lucash.toml", "[types\n"), ("deploy.lsh", UNTYPED)]);
    let prefix = format!(
        "deploy.lsh: error: {}: ",
        project.path().join("lucash.toml").display()
    );

    let messages = messages_for(project.path(), "deploy.lsh");

    assert_eq!(messages.len(), 1);
    assert!(messages[0].starts_with(&prefix), "{messages:?}");
}

const EXPECTED_ERROR: &str = "# lsc-expect-error: an old helper\ncheck() {\n  echo checked\n}\n";

const FORBIDDEN_COMMENT: &str = "error: `# lsc-expect-error` is not allowed in this project \
                                 (`allow-expect-error = false`); fix the error on the next line";

#[test]
fn a_project_that_forbids_the_comment_reports_the_comment_and_the_error() {
    let project = project_with(&[
        (
            "lucash.toml",
            "[types]\nlevel = \"strict\"\nallow-expect-error = false\n",
        ),
        ("deploy.lsh", EXPECTED_ERROR),
    ]);

    assert_eq!(
        messages_for(project.path(), "deploy.lsh"),
        [
            format!("deploy.lsh:1:1: {FORBIDDEN_COMMENT}"),
            format!("deploy.lsh:2:1: {STRICT_ERROR}"),
        ]
    );
}

#[test]
fn a_project_that_allows_the_comment_keeps_its_effect() {
    let project = project_with(&[
        (
            "lucash.toml",
            "[types]\nlevel = \"strict\"\nallow-expect-error = true\n",
        ),
        ("deploy.lsh", EXPECTED_ERROR),
    ]);

    assert_eq!(
        messages_for(project.path(), "deploy.lsh"),
        Vec::<String>::new()
    );
}

#[test]
fn a_suppressed_contract_error_still_reports_the_parse_error() {
    let project = project_with(&[
        ("lucash.toml", "[types]\nlevel = \"strong\"\n"),
        (
            "deploy.lsh",
            "# typed: strong\nfunction deploy(host: string): boolean\n  requires host != \"\"\n  # lsc-expect-error: whatever\n  echo next\n",
        ),
    ]);

    assert_eq!(
        messages_for(project.path(), "deploy.lsh"),
        ["deploy.lsh: error: syntax error at line 2 col 30"]
    );
}

#[test]
fn a_parse_error_keeps_a_forbidden_expect_error() {
    let project = project_with(&[
        (
            "lucash.toml",
            "[types]\nlevel = \"strong\"\nallow-expect-error = false\n",
        ),
        (
            "deploy.lsh",
            "# typed: strong\n# lsc-expect-error: no error\necho ok\nfunction broken(:\n",
        ),
    ]);

    assert_eq!(
        messages_for(project.path(), "deploy.lsh"),
        [
            "deploy.lsh: error: syntax error at end of input".to_owned(),
            format!("deploy.lsh:2:1: {FORBIDDEN_COMMENT}"),
        ]
    );
}

#[test]
fn allow_expect_error_that_is_not_true_or_false_is_an_error() {
    let project = project_with(&[
        ("lucash.toml", "[types]\nallow-expect-error = \"no\"\n"),
        ("deploy.lsh", EXPECTED_ERROR),
    ]);
    let config = project.path().join("lucash.toml");

    assert_eq!(
        messages_for(project.path(), "deploy.lsh"),
        [format!(
            "deploy.lsh: error: {}: `allow-expect-error` in the [types] table must be true or false",
            config.display()
        )]
    );
}

#[test]
fn the_files_of_a_check_include_the_lucash_toml_of_the_project() {
    let project = project_with(&[("lucash.toml", STRICT_PROJECT), ("bin/deploy.lsh", UNTYPED)]);
    let path = project.path().join("bin/deploy.lsh");

    let files = crate::dependencies(&Script {
        name: "bin/deploy.lsh",
        path: &path,
        source: UNTYPED,
        floor: Level::Off,
        packages: crate::Mode::ReadOnly,
    });

    assert!(
        files.contains(&project.path().join("lucash.toml")),
        "{files:?}"
    );
}
