//! Inner-loop redeclarations must invalidate outer text-loop names.

#![cfg(unix)]

#[cfg(test)]
mod tests {
    use std::{fs, process};

    const ERASE: &[&str] = &["--target", "bash", "--erase-types"];
    const STRICT: &[&str] = &["--target", "bash"];

    fn compile(source: &str, flags: &[&str]) -> process::Output {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("test.lsh"), source).unwrap();
        process::Command::new(assert_cmd::cargo::cargo_bin!("lsc"))
            .current_dir(directory.path())
            .env_remove("LUCASH_LEVEL")
            .args(flags)
            .arg("test.lsh")
            .output()
            .unwrap()
    }

    fn rejects(source: &str) {
        assert!(!compile(source, STRICT).status.success(), "{source}");
        assert!(!compile(source, ERASE).status.success(), "{source}");
    }

    #[test]
    fn inner_loop_redeclarations_do_not_keep_outer_text_loop_names() {
        for source in [
            "const hosts = [\"1\", \"2\"]\nhosts.each { |h|\n  for i in 1; do declare h: number = 7; done\n  if (h == \"7\") { echo text7; }\n}\n",
            "const hosts = [\"1\", \"2\"]\nhosts.each { |h|\n  for i in 1; do for j in 1; do declare h: number = 7; done; done\n  if (h == \"7\") { echo text7; }\n}\n",
            "const hosts = [\"1\", \"2\"]\nhosts.each { |h|\n  while false; do declare h: number = 7; done\n  if (h == \"7\") { echo text7; }\n}\n",
            "const hosts = [\"1\", \"2\"]\nhosts.each { |h|\n  true && for i in 1; do declare h: number = 7; done\n  if (h == \"7\") { echo text7; }\n}\n",
            "const hosts = [\"1\", \"2\"]\nhosts.each { |h|\n  [ \"$h\" = 1 ] && declare h: number = 7\n  if (h == \"7\") { echo text7; }\n}\n",
            "const hosts = [\"1\", \"2\"]\nhosts.each { |h|\n  for h in 7; do declare h: number = 7; done\n  if (h == \"7\") { echo text7; }\n}\n",
        ] {
            rejects(source);
        }
    }

    fn run_strict(source: &str, expected: &[u8]) {
        let compiled = compile(source, STRICT);
        assert!(compiled.status.success(), "{compiled:?}");
        let script = String::from_utf8(compiled.stdout).unwrap();
        let output = process::Command::new("bash")
            .args(["--noprofile", "--norc", "-c", &script])
            .env_remove("BASH_ENV")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, expected);
        assert_eq!(output.stderr, b"");
    }

    #[test]
    fn inner_loops_that_compiled_on_main_still_compile_in_strict_mode() {
        run_strict(
            "const hosts = [\"1\", \"2\"]\nconst nums = [1, 2]\nhosts.each { |h|\n  for (const h of nums) {\n    echo \"$h\"\n  }\n  if (h == \"1\") { echo text1; }\n}\n",
            b"1\n2\n1\n2\n",
        );
        run_strict(
            "const hosts = [\"1\", \"2\"]\nhosts.each { |h|\n  for i in 1; do echo i; done; for h in 1; do echo inner; done\n  if (h == \"1\") { echo text1; }\n}\n",
            b"i\ninner\ntext1\ni\ninner\ntext1\n",
        );
        run_strict(
            "const hosts = [\"1\", \"2\"]\nhosts.each { |h|\n  for i in 1; do declare h=1; done\n  if (h == \"1\") { echo text1; }\n}\n",
            b"text1\ntext1\n",
        );
        let erased = compile(
            "const hosts = [\"1\", \"2\"]\nhosts.each { |h|\n  for i in 1; do declare h=1; done\n  if (h == \"1\") { echo text1; }\n}\n",
            ERASE,
        );
        assert!(erased.status.success(), "{erased:?}");
    }
}
