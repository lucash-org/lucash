use std::{fs, path::Path};

use crate::{Level, Mode, Script, check, check_script};

fn at(level: &str, body: &str) -> Vec<String> {
    check("deploy.lsh", &format!("# typed: {level}\n{body}"))
        .iter()
        .map(ToString::to_string)
        .filter(|message| message.contains("is not set in this file"))
        .collect()
}

fn advice(line: usize, column: usize, read: &str, name: &str) -> String {
    advice_in("deploy.lsh", (line, column), read, name)
}

fn advice_in(file: &str, place: (usize, usize), read: &str, name: &str) -> String {
    let (line, column) = place;
    format!(
        "{file}:{line}:{column}: error: `{read}` is not set in this file; read an input from the environment with `${{{name}:?}}` or `${{{name}:-default}}`"
    )
}

#[test]
fn an_assignment_before_a_command_sets_the_name_only_for_that_command() {
    assert_eq!(
        at("strong", "token=1 env\necho \"$token\"\n"),
        [advice(3, 7, "$token", "token")]
    );
}

#[test]
fn a_quoted_command_name_is_the_same_command() {
    let source = "'read' -r token\n\"local\" -a files\n'mapfile' -t lines\necho \"$token ${files[0]} ${lines[0]}\"\n";

    assert_eq!(at("strong", source), Vec::<String>::new());
}

#[test]
fn a_quoted_source_or_eval_turns_the_rule_off_at_strict() {
    for command in ["'source' ./lib.sh", "'.' ./lib.sh", "\"eval\" \"$code\""] {
        let source = format!("{command}\nconst host: string = \"web1\"\necho \"$hots\"\n");
        assert_eq!(at("strict", &source), Vec::<String>::new(), "{command}");
    }
}

#[test]
fn eval_in_a_command_substitution_turns_the_rule_off_at_strict() {
    let source = "const host: string = \"web1\"\necho \"$(eval \"$code\")\"\necho \"$hots\"\n";

    assert_eq!(at("strict", source), Vec::<String>::new());
}

#[test]
fn a_name_that_an_expansion_builds_in_arithmetic_turns_the_rule_off() {
    assert_eq!(
        at(
            "strong",
            "read -r i\necho $(( total_$i + 1 ))\necho \"$unset_value\"\n"
        ),
        Vec::<String>::new()
    );
}

#[test]
fn an_increment_or_a_compound_assignment_reads_the_old_value() {
    assert_eq!(
        at(
            "strong",
            "(( counter++ ))\n(( total += 1 ))\n(( ready = 1 ))\necho \"$ready\"\n"
        ),
        [
            advice(2, 4, "counter", "counter"),
            advice(3, 4, "total", "total")
        ]
    );
}

#[test]
fn an_indirect_read_reads_its_reference() {
    assert_eq!(
        at("strong", "echo \"${!ref}\"\n"),
        [advice(2, 7, "$ref", "ref")]
    );
}

#[test]
fn two_reads_in_the_parts_of_one_expansion_are_two_errors() {
    assert_eq!(
        at(
            "strong",
            "read -r value\necho \"${value/$missing/$missing}\"\n"
        ),
        [
            advice(3, 15, "$missing", "missing"),
            advice(3, 24, "$missing", "missing")
        ]
    );
}

#[test]
fn a_bare_operand_of_a_number_test_is_arithmetic() {
    assert_eq!(
        at(
            "strong",
            "read -r count\nif [[ $count -gt limitt ]]; then\n  echo many\nfi\n"
        ),
        [advice(3, 18, "limitt", "limitt")]
    );
}

#[test]
fn each_command_of_a_template_is_at_its_column() {
    assert_eq!(
        at(
            "strong",
            "const up: string = \"$(ping \"$target\") $(ping \"$target\")\"\n"
        ),
        [
            advice(2, 29, "$target", "target"),
            advice(2, 47, "$target", "target")
        ]
    );
}

#[test]
fn the_names_of_the_modules_of_a_standard_module_are_set() {
    assert_eq!(
        at(
            "strong",
            "import \"std:cli\"\necho \"${__cli_names[@]} $width\"\n"
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_const_value_in_a_subshell_reads_its_names_in_the_subshell() {
    let source = "const hosts: string = \"web1\"\n(\n  read -r host\n  const url: string = \"http://$host\"\n  echo \"$url\"\n)\n";

    for level in ["strict", "strong"] {
        assert_eq!(at(level, source), Vec::<String>::new(), "{level}");
    }
}

#[test]
fn a_condition_in_a_subshell_reads_its_names_in_the_subshell() {
    let source = "const names: string = \"web1\"\n(\n  read -r name\n  if (name == \"x\") {\n    echo \"$name\"\n  }\n)\n";

    for level in ["strict", "strong"] {
        assert_eq!(at(level, source), Vec::<String>::new(), "{level}");
    }
}

#[test]
fn a_const_value_in_a_piped_while_read_loop_reads_its_names_in_the_subshell() {
    let source = "const hosts: string = \"web1\"\nprintf '%s\\n' web1 | while read -r host; do\n  const url: string = \"http://$host\"\n  echo \"$url\"\ndone\n";

    for level in ["strict", "strong"] {
        assert_eq!(at(level, source), Vec::<String>::new(), "{level}");
    }
}

#[test]
fn a_condition_in_a_piped_while_read_loop_reads_its_names_in_the_subshell() {
    let source = "const names: string = \"web1\"\nprintf '%s\\n' web1 | while read -r name; do\n  if (name == \"web1\") {\n    echo \"$name\"\n  }\ndone\n";

    for level in ["strict", "strong"] {
        assert_eq!(at(level, source), Vec::<String>::new(), "{level}");
    }
}

#[test]
fn an_unset_name_in_an_expression_of_a_subshell_is_still_an_error() {
    let value = "const host: string = \"web1\"\n(\n  read -r url\n  const link: string = \"http://$missing\"\n  echo \"$link\"\n)\n";
    assert_eq!(at("strong", value), [advice(5, 32, "$missing", "missing")]);

    let condition = "const host: string = \"web1\"\n(\n  read -r name\n  if (missing == \"web1\") {\n    echo \"$name\"\n  }\n)\n";
    assert_eq!(
        at("strong", condition),
        [advice(5, 7, "missing", "missing")]
    );
}

fn strong_in(directory: &Path, source: &str) -> Vec<String> {
    let path = directory.join("main.lsh");
    let text = format!("# typed: strong\n{source}");
    check_script(&Script {
        name: "main.lsh",
        path: &path,
        source: &text,
        floor: Level::Off,
        packages: Mode::ReadOnly,
    })
    .iter()
    .map(ToString::to_string)
    .collect()
}

#[test]
fn an_associative_array_key_in_arithmetic_is_not_a_read() {
    let source = "declare -A hits=([web]=0)\n(( hits[web] += 1 ))\necho \"${hits[web]}\"\n";

    for level in ["strict", "strong"] {
        assert_eq!(at(level, source), Vec::<String>::new(), "{level}");
    }
}

#[test]
fn a_key_near_a_set_name_in_arithmetic_is_not_a_read_at_strict() {
    let source = "const web: string = \"web1\"\ndeclare -A hits=([wbe]=0)\n(( hits[wbe] += 1 ))\n";

    assert_eq!(at("strict", source), Vec::<String>::new());
}

#[test]
fn a_read_after_a_key_of_the_same_name_keeps_its_column() {
    let source = "declare -A hits=([web]=0)\n(( hits[web] = web + 1 ))\n";

    assert_eq!(at("strong", source), [advice(3, 16, "web", "web")]);
}

#[test]
fn a_typed_read_of_an_environment_variable_in_a_subshell_of_a_module_declares_it_only_for_its_subshell()
 {
    let directory = tempfile::tempdir().unwrap();
    fs::write(
        directory.path().join("lib.lsh"),
        "# typed: strong\n(\n  const token: string = \"$API_TOKEN\"\n)\n",
    )
    .unwrap();

    assert_eq!(
        strong_in(
            directory.path(),
            "import \"./lib.lsh\"\necho \"$API_TOKEN\"\n"
        )
        .into_iter()
        .filter(|message| message.contains("is not set"))
        .collect::<Vec<_>>(),
        [advice_in("main.lsh", (3, 7), "$API_TOKEN", "API_TOKEN")]
    );
}

#[test]
fn an_import_in_a_subshell_of_a_module_does_not_set_names_for_the_file() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(
        directory.path().join("lib.lsh"),
        "# typed: strong\n(\n  import \"./state.lsh\"\n)\n",
    )
    .unwrap();
    fs::write(
        directory.path().join("state.lsh"),
        "# typed: strong\nvar output: string = \"\"\n",
    )
    .unwrap();

    assert_eq!(
        strong_in(directory.path(), "import \"./lib.lsh\"\necho \"$output\"\n"),
        [advice_in("main.lsh", (3, 7), "$output", "output")]
    );
}

#[test]
fn an_import_in_a_subshell_does_not_set_names_for_the_file() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(
        directory.path().join("state.lsh"),
        "# typed: strong\nvar secret: string = \"\"\n",
    )
    .unwrap();

    assert_eq!(
        strong_in(
            directory.path(),
            "(\n  import \"./state.lsh\"\n)\necho \"$secret\"\n"
        ),
        [advice_in("main.lsh", (5, 7), "$secret", "secret")]
    );
}
