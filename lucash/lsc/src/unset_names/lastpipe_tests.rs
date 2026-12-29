#![expect(
    clippy::literal_string_with_formatting_args,
    reason = "the tests hold bash, where `${name:?}` is an expansion"
)]

use std::{fs, path::Path};

use crate::{Level, Script, check, check_script};

fn names(level: &str, body: &str) -> Vec<String> {
    check("deploy.lsh", &format!("# typed: {level}\n{body}"))
        .iter()
        .map(ToString::to_string)
        .filter(|message| message.contains("is not set in this file"))
        .filter_map(|message| message.split('`').nth(1).map(str::to_owned))
        .collect()
}

fn errors_in(directory: &Path, source: &str) -> Vec<String> {
    let path = directory.join("main.lsh");
    let text = format!("# typed: strong\n{source}");
    check_script(&Script {
        name: "main.lsh",
        path: &path,
        source: &text,
        floor: Level::Off,
        packages: crate::Mode::ReadOnly,
    })
    .iter()
    .map(ToString::to_string)
    .collect()
}

#[test]
fn lastpipe_in_a_subshell_does_not_count_for_the_file() {
    let source = "( shopt -s lastpipe )\nprintf 'a\\n' | read -r first\necho \"$first\"\n";

    assert_eq!(names("strong", source), ["$first"]);
}

#[test]
fn a_query_of_lastpipe_does_not_count_for_the_file() {
    for query in ["shopt -q lastpipe", "shopt -p lastpipe", "shopt lastpipe"] {
        let source = format!("{query}\nprintf 'a\\n' | read -r first\necho \"$first\"\n");

        assert_eq!(names("strong", &source), ["$first"], "{query}");
    }
}

#[test]
fn monitor_mode_turns_lastpipe_off() {
    for monitor in ["set -m", "set -o monitor"] {
        let source = format!(
            "shopt -s lastpipe\n{monitor}\nprintf 'a\\n' | read -r first\necho \"$first\"\n"
        );

        assert_eq!(names("strong", &source), ["$first"], "{monitor}");
    }
}

#[test]
fn monitor_mode_off_keeps_lastpipe_on() {
    for unset in ["set +m", "set +o monitor"] {
        let source = format!(
            "shopt -s lastpipe\nset -m\n{unset}\nprintf 'a\\n' | read -r first\necho \"$first\"\n"
        );

        assert_eq!(names("strong", &source), Vec::<String>::new(), "{unset}");
    }
}

#[test]
fn lastpipe_in_a_command_substitution_counts_within_it() {
    let source = "result=\"$(shopt -s lastpipe\nprintf 'a\\n' | read -r first\necho \"$first\")\"\necho \"$result\"\n";

    assert_eq!(names("strong", source), Vec::<String>::new());
}

#[test]
fn monitor_mode_in_a_command_substitution_turns_lastpipe_off() {
    let source = "shopt -s lastpipe\nresult=\"$(set -m\nprintf 'a\\n' | read -r first\necho \"$first\")\"\necho \"$result\"\n";

    assert_eq!(names("strong", source), ["$first"]);
}

#[test]
fn monitor_mode_in_a_module_turns_lastpipe_off_for_the_file_that_imports_it() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(
        directory.path().join("lib.lsh"),
        "# typed: strong\nset -m\n",
    )
    .unwrap();

    let unset: Vec<String> = errors_in(
        directory.path(),
        "shopt -s lastpipe\nimport \"./lib.lsh\"\nprintf 'a\\n' | read -r first\necho \"$first\"\n",
    )
    .into_iter()
    .filter(|message| message.contains("is not set"))
    .collect();

    assert_eq!(
        unset,
        [
            "main.lsh:5:7: error: `$first` is not set in this file; read an input from the environment with `${first:?}` or `${first:-default}`"
        ]
    );
}
