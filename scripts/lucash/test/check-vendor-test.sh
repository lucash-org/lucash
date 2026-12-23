#!/usr/bin/env bash
#
# Tests for scripts/lucash/check-vendor.sh. Each test makes a small repository with a
# copy of a fake crossterm 0.29.0, the archive of that crate in a fake cargo cache, and
# a patch of the copy, then runs the check in the repository.

set -euo pipefail

repo_root=$(cd "$(dirname "$0")/../../.." && pwd)
readonly repo_root

# shellcheck source=scripts/lucash/test/assert.sh
source "${repo_root}/scripts/lucash/test/assert.sh"

work=""
archive=""

sha256() {
  if command -v sha256sum >/dev/null; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

make_source() {
  local crate="${work}/source/crossterm-0.29.0"
  mkdir -p "${crate}/src"
  printf '[package]\nname = "crossterm"\nversion = "0.29.0"\n' >"${crate}/Cargo.toml"
  printf 'line one\r\nline two\r\n' >"${crate}/src/unix.rs"
  printf 'Cargo.lock\n' >"${crate}/.gitignore"
  printf '# a lock file\n' >"${crate}/Cargo.lock"
  export CARGO_HOME="${work}/cargo"
  mkdir -p "${CARGO_HOME}/registry/cache/index.test"
  archive="${CARGO_HOME}/registry/cache/index.test/crossterm-0.29.0.crate"
  tar -czf "${archive}" -C "${work}/source" crossterm-0.29.0
}

write_lock() {
  printf '[[package]]\nname = "crossterm"\nversion = "0.29.0"\n' >Cargo.lock
}

make_repo() {
  git init -q -b main "${work}/repo"
  cd "${work}/repo"
  mkdir -p scripts lucash/vendor/crossterm vendor
  cp -R "${repo_root}/scripts/lucash" scripts/lucash
  printf 'vendor/crossterm/** -text\n' >.gitattributes
  cp -R "${work}/source/crossterm-0.29.0" vendor/crossterm
  git add -A -f
  git commit -qm "copy crossterm"
  local tree
  tree=$(git rev-parse HEAD:vendor/crossterm)
  printf 'line one\r\nline two, patched\r\n' >vendor/crossterm/src/unix.rs
  git diff -- vendor/crossterm >lucash/vendor/crossterm/patch.diff
  local ini=lucash/vendor/crossterm/vendor.ini
  git config -f "${ini}" vendor.crate crossterm
  git config -f "${ini}" vendor.version 0.29.0
  git config -f "${ini}" vendor.path vendor/crossterm
  git config -f "${ini}" vendor.checksum "$(sha256 "${archive}")"
  git config -f "${ini}" vendor.tree "${tree}"
  git config -f "${ini}" vendor.reason "a test needs a patched crossterm"
  write_lock
  git add -A -f
  git commit -qm "patch crossterm"
}

setup() {
  work=$(mktemp -d)
  export GIT_CONFIG_GLOBAL=/dev/null
  export GIT_CONFIG_NOSYSTEM=1
  export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@example.com
  export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@example.com
  make_source
  make_repo
}

teardown() {
  cd /
  rm -rf "${work}"
}

check() {
  scripts/lucash/check-vendor.sh
}

test_check_passes_for_a_copy_of_the_source_with_its_patch() {
  run check
  assert_status 0
  assert_contains "${output}" "crossterm 0.29.0"
  assert_contains "${output}" "its patch adds 1 line"
}

test_check_fails_when_a_copied_file_changes_outside_the_patch() {
  printf '[package]\nname = "crossterm"\nversion = "0.29.1"\n' >vendor/crossterm/Cargo.toml
  run check
  assert_status 1
  assert_contains "${output}" "vendor/crossterm is not crossterm 0.29.0 with its patch"
}

test_check_fails_when_a_file_is_added_to_the_copy() {
  echo "extra" >vendor/crossterm/src/extra.rs
  run check
  assert_status 1
  assert_contains "${output}" "vendor/crossterm is not crossterm 0.29.0 with its patch"
}

test_check_fails_when_the_patch_does_not_match_the_copy() {
  sed -i.bak 's/line two, patched/line two, changed/' lucash/vendor/crossterm/patch.diff
  rm lucash/vendor/crossterm/patch.diff.bak
  run check
  assert_status 1
  assert_contains "${output}" "patch.diff does not apply"
}

test_check_fails_when_the_archive_has_another_checksum() {
  git config -f lucash/vendor/crossterm/vendor.ini vendor.checksum 0000
  run check
  assert_status 1
  assert_contains "${output}" "has the sha256"
}

test_check_fails_when_the_archive_makes_another_tree() {
  printf 'line one\r\nline 2\r\n' >"${work}/source/crossterm-0.29.0/src/unix.rs"
  tar -czf "${archive}" -C "${work}/source" crossterm-0.29.0
  git config -f lucash/vendor/crossterm/vendor.ini vendor.checksum "$(sha256 "${archive}")"
  run check
  assert_status 1
  assert_contains "${output}" "does not hold the tree"
}

test_check_reports_a_missing_archive_and_checks_the_copy() {
  rm "${archive}"
  run check
  assert_status 0
  assert_contains "${output}" "not in the cargo cache"
}

test_check_fails_when_cargo_takes_the_crate_from_crates_io() {
  printf 'source = "registry+https://github.com/rust-lang/crates.io-index"\n' >>Cargo.lock
  run check
  assert_status 1
  assert_contains "${output}" "Cargo.lock takes crossterm from a registry"
}

test_check_fails_when_cargo_does_not_use_the_copy() {
  printf '\n[[patch.unused]]\nname = "crossterm"\nversion = "0.29.0"\n' >>Cargo.lock
  run check
  assert_status 1
  assert_contains "${output}" "does not use"
}

test_check_fails_when_the_patch_is_over_its_budget() {
  seq -f 'added line %g' 1 51 >>vendor/crossterm/src/unix.rs
  git diff "HEAD~1" -- vendor/crossterm >lucash/vendor/crossterm/patch.diff
  run check
  assert_status 1
  assert_contains "${output}" "adds 52 lines"
}

test_check_fails_for_a_vendored_path_without_its_folder() {
  git rm -q -r lucash/vendor/crossterm
  run check
  assert_status 1
  assert_contains "${output}" "vendor/crossterm has no folder in lucash/vendor"
}

test_check_fails_for_a_folder_whose_path_is_not_vendored() {
  git config -f lucash/vendor/crossterm/vendor.ini vendor.path vendor/other
  run check
  assert_status 1
  assert_contains "${output}" "the path vendor/other of"
}

test_check_fails_when_git_can_change_the_line_ends() {
  git rm -q .gitattributes
  run check
  assert_status 1
  assert_contains "${output}" "-text"
}

run_tests
