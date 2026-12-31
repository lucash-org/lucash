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
        ] {
            rejects(source);
        }
    }
}
