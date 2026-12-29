#!/usr/bin/env bash
#
# Tests for scripts/lucash/check-vendor.sh and scripts/lucash/fetch-vendor-sources.sh.
# Each test makes a small repository with a copy of a fake crossterm 0.29.0, the archive
# of that crate and its crates.io index entry in a fake cargo cache, and a patch of the
# copy, then runs the check in the repository.

set -euo pipefail

repo_root=$(cd "$(dirname "$0")/../../.." && pwd)
readonly repo_root

# shellcheck source=scripts/lucash/test/assert.sh
source "${repo_root}/scripts/lucash/test/assert.sh"

work=""
archive=""
index_entry=""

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
  seq -f 'big line %g' 1 60 >"${crate}/src/big.rs"
  printf 'Cargo.lock\n' >"${crate}/.gitignore"
  printf '# a lock file\n' >"${crate}/Cargo.lock"
  if [[ -n "${crate_attributes:-}" ]]; then
    printf '%s\n' "${crate_attributes}" >"${crate}/.gitattributes"
  fi
  export CARGO_HOME="${work}/cargo"
  mkdir -p "${CARGO_HOME}/registry/cache/index.crates.io-0123456789abcdef"
  archive="${CARGO_HOME}/registry/cache/index.crates.io-0123456789abcdef/crossterm-0.29.0.crate"
  tar -czf "${archive}" -C "${work}/source" crossterm-0.29.0
  index_entry="${CARGO_HOME}/registry/index/index.crates.io-0123456789abcdef/.cache/cr/os/crossterm"
  mkdir -p "${index_entry%/*}"
  write_index "$(sha256 "${archive}")"
}

# Writes the crates.io index entry of crossterm, as cargo caches it: records split by NUL.
write_index() {
  printf 'header\0{"name":"crossterm","vers":"0.28.1","cksum":"%s"}\0{"name":"crossterm","vers":"0.29.0","deps":[],"cksum":"%s","yanked":false}\0' \
    "0000" "$1" >"${index_entry}"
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
  assert_contains "${output}" "crates.io gives the checksum"
  assert_contains "${output}" "its patch adds 1 line"
}

test_check_passes_with_the_sources_that_the_fetch_script_writes() {
  mkdir -p target/vendor-sources/index
  mv "${archive}" target/vendor-sources/
  LC_ALL=C tr '\0' '\n' <"${index_entry}" >target/vendor-sources/index/crossterm
  rm "${index_entry}"
  run check
  assert_status 0
  assert_contains "${output}" "crates.io gives the checksum"
}

test_fetch_script_gets_the_index_entry_and_the_archive_from_crates_io() {
  mkdir -p "${work}/bin"
  cat >"${work}/bin/curl" <<'EOF'
#!/usr/bin/env bash
out=""
url=""
echo "$*" >>"${CURL_LOG}.arguments"
while (($# > 0)); do
  case "$1" in
    --output) out=$2; shift 2 ;;
    https://*) url=$1; shift ;;
    *) shift ;;
  esac
done
echo "${url}" >>"${CURL_LOG}"
echo "body of ${url}" >"${out}"
EOF
  chmod +x "${work}/bin/curl"
  export CURL_LOG="${work}/curl.log"
  PATH="${work}/bin:${PATH}" run scripts/lucash/fetch-vendor-sources.sh
  assert_status 0
  assert_eq $'https://index.crates.io/cr/os/crossterm\nhttps://static.crates.io/crates/crossterm/crossterm-0.29.0.crate' "$(cat "${CURL_LOG}")"
  assert_contains "$(cat target/vendor-sources/index/crossterm)" "index.crates.io/cr/os/crossterm"
  assert_contains "$(cat target/vendor-sources/crossterm-0.29.0.crate)" "crossterm-0.29.0.crate"
  assert_eq 2 "$(grep -c -- '--connect-timeout 30 --max-time 300 ' "${CURL_LOG}.arguments")" "the curl calls with a time limit"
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

test_check_fails_when_vendor_ini_has_another_checksum_than_crates_io() {
  git config -f lucash/vendor/crossterm/vendor.ini vendor.checksum 0000000000000000000000000000000000000000000000000000000000000000
  run check
  assert_status 1
  assert_contains "${output}" "not the checksum 0000000000000000000000000000000000000000000000000000000000000000 of vendor.ini"
}

test_check_fails_when_the_archive_has_another_checksum_than_crates_io() {
  write_index 1111111111111111111111111111111111111111111111111111111111111111
  git config -f lucash/vendor/crossterm/vendor.ini vendor.checksum 1111111111111111111111111111111111111111111111111111111111111111
  run check
  assert_status 1
  assert_contains "${output}" "has the sha256"
}

test_check_fails_when_crates_io_has_no_checksum_for_the_version() {
  printf 'header\0{"name":"crossterm","vers":"0.28.1","cksum":"0000"}\0' >"${index_entry}"
  run check
  assert_status 1
  assert_contains "${output}" "no crates.io checksum for crossterm 0.29.0"
}

# Moves the index entry and the archive to the cargo folder of another registry.
move_to_another_registry() {
  local other=$1
  mkdir -p "${CARGO_HOME}/registry/index/${other}/.cache/cr/os" "${CARGO_HOME}/registry/cache/${other}"
  mv "${index_entry}" "${CARGO_HOME}/registry/index/${other}/.cache/cr/os/crossterm"
  mv "${archive}" "${CARGO_HOME}/registry/cache/${other}/crossterm-0.29.0.crate"
}

test_check_fails_when_only_another_registry_has_the_crate() {
  move_to_another_registry registry.example-fedcba9876543210
  run check
  assert_status 1
  assert_contains "${output}" "no crates.io checksum for crossterm 0.29.0"
}

test_check_takes_the_checksum_only_from_crates_io() {
  local other="${CARGO_HOME}/registry/index/a-registry.example-fedcba9876543210/.cache/cr/os"
  mkdir -p "${other}" "${CARGO_HOME}/registry/cache/a-registry.example-fedcba9876543210"
  printf '{"name":"crossterm","vers":"0.29.0","cksum":"%s"}\0' \
    1111111111111111111111111111111111111111111111111111111111111111 >"${other}/crossterm"
  printf 'another archive\n' >"${CARGO_HOME}/registry/cache/a-registry.example-fedcba9876543210/crossterm-0.29.0.crate"
  run check
  assert_status 0
}

test_check_fails_when_the_crates_io_caches_do_not_agree() {
  local older="${CARGO_HOME}/registry/index/index.crates.io-fedcba9876543210/.cache/cr/os"
  mkdir -p "${older}"
  printf '{"name":"crossterm","vers":"0.29.0","cksum":"%s"}\0' \
    1111111111111111111111111111111111111111111111111111111111111111 >"${older}/crossterm"
  run check
  assert_status 1
  assert_contains "${output}" "the crates.io caches of cargo give different checksums for crossterm 0.29.0"
}

test_check_fails_when_the_archive_makes_another_tree() {
  printf 'line one\r\nline 2\r\n' >"${work}/source/crossterm-0.29.0/src/unix.rs"
  tar -czf "${archive}" -C "${work}/source" crossterm-0.29.0
  write_index "$(sha256 "${archive}")"
  git config -f lucash/vendor/crossterm/vendor.ini vendor.checksum "$(sha256 "${archive}")"
  run check
  assert_status 1
  assert_contains "${output}" "does not hold the tree"
}

test_check_fails_when_the_archive_is_missing() {
  rm "${archive}"
  run check
  assert_status 1
  assert_contains "${output}" "no archive of crossterm 0.29.0"
  assert_contains "${output}" "fetch-vendor-sources.sh"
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
  rewrite_patch
  assert_eq 51 "$(grep -c '^+added line' lucash/vendor/crossterm/patch.diff)" "lines that the patch adds"
  run check
  assert_status 1
  assert_contains "${output}" "adds 52 lines and removes 1 line. The limit for the lines that the patch of a copy adds and removes together is 50"
  assert_not_contains "${output}" "does not apply"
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

test_check_fails_before_it_uses_a_crate_name_that_is_not_a_crates_io_name() {
  git config -f lucash/vendor/crossterm/vendor.ini vendor.crate "../escape"
  run check
  assert_status 1
  assert_contains "${output}" "vendor.crate ../escape is not a crates.io crate name"
  assert_not_contains "${output}" "archive"
}

test_check_fails_before_it_uses_a_version_that_is_not_a_semantic_version() {
  git config -f lucash/vendor/crossterm/vendor.ini vendor.version "0.29.0/../x"
  run check
  assert_status 1
  assert_contains "${output}" "vendor.version 0.29.0/../x is not a semantic version"
}

test_check_fails_for_a_checksum_or_tree_that_is_not_hex() {
  git config -f lucash/vendor/crossterm/vendor.ini vendor.checksum "zz"
  git config -f lucash/vendor/crossterm/vendor.ini vendor.tree "HEAD"
  run check
  assert_status 1
  assert_contains "${output}" "vendor.checksum zz is not 64 hexadecimal digits"
  assert_contains "${output}" "vendor.tree HEAD is not a git object ID"
}

test_fetch_script_refuses_a_crate_name_that_is_not_a_crates_io_name() {
  git config -f lucash/vendor/crossterm/vendor.ini vendor.crate "../escape"
  PATH="/nonexistent:${PATH}" run scripts/lucash/fetch-vendor-sources.sh
  assert_status 1
  assert_contains "${output}" "vendor.crate ../escape is not a crates.io crate name"
}

test_check_fails_for_a_path_that_is_not_a_folder_directly_under_vendor() {
  for bad in "vendor/../vendor/crossterm" "../vendor/crossterm" "/tmp/crossterm" "vendor/a/b" "vendor"; do
    git config -f lucash/vendor/crossterm/vendor.ini vendor.path "${bad}"
    run check
    assert_status 1
    assert_contains "${output}" "vendor.path ${bad} is not a folder directly under vendor/"
  done
}

test_check_fails_when_the_copy_is_a_symbolic_link() {
  mv vendor/crossterm vendor/real-crossterm
  ln -s real-crossterm vendor/crossterm
  run check
  assert_status 1
  assert_contains "${output}" "vendor/crossterm is a symbolic link"
}

test_check_fails_when_the_vendor_root_is_a_symbolic_link() {
  mv vendor real-vendor
  ln -s real-vendor vendor
  run check
  assert_status 1
  assert_contains "${output}" "vendor is a symbolic link"
}

test_check_fails_for_a_symbolic_link_inside_the_copy() {
  ln -s /etc/hosts vendor/crossterm/src/hosts
  run check
  assert_status 1
  assert_contains "${output}" "vendor/crossterm holds a path that is not a file or a folder: vendor/crossterm/src/hosts"
}

# Writes patch.diff again from the copy as it is now, as a vendor update does.
rewrite_patch() {
  git add -A -f vendor/crossterm
  git diff --cached --binary "$@" "HEAD~1" -- vendor/crossterm >lucash/vendor/crossterm/patch.diff
}

test_check_fails_when_the_patch_removes_too_many_lines() {
  rm vendor/crossterm/src/big.rs
  rewrite_patch
  assert_eq 60 "$(grep -c '^-big line' lucash/vendor/crossterm/patch.diff)" "lines of big.rs that the patch removes"
  run check
  assert_status 1
  assert_contains "${output}" "adds 1 line and removes 61 lines. The limit for the lines that the patch of a copy adds and removes together is 50"
  assert_not_contains "${output}" "does not apply"
  assert_not_contains "${output}" "is not crossterm 0.29.0"
}

test_check_counts_added_and_removed_lines_together() {
  head -n 35 vendor/crossterm/src/big.rs >"${work}/big.rs"
  mv "${work}/big.rs" vendor/crossterm/src/big.rs
  for i in $(seq 1 24); do printf 'added %d\r\n' "${i}" >>vendor/crossterm/src/unix.rs; done
  rewrite_patch
  assert_eq 25 "$(grep -c '^-big line' lucash/vendor/crossterm/patch.diff)" "lines of big.rs that the patch removes"
  assert_eq 24 "$(grep -c '^+added ' lucash/vendor/crossterm/patch.diff)" "lines that the patch adds to unix.rs"
  run check
  assert_status 1
  assert_contains "${output}" "adds 25 lines and removes 26 lines. The limit for the lines that the patch of a copy adds and removes together is 50"
  assert_not_contains "${output}" "does not apply"
  assert_not_contains "${output}" "is not crossterm 0.29.0"
}

test_check_fails_for_a_binary_change_in_the_patch() {
  printf 'a\0b\0' >vendor/crossterm/src/blob.bin
  rewrite_patch
  run check
  assert_status 1
  assert_contains "${output}" "changes vendor/crossterm/src/blob.bin in binary form"
  assert_not_contains "${output}" "does not apply"
}

test_check_fails_for_a_change_of_mode_in_the_patch() {
  chmod +x vendor/crossterm/src/big.rs
  rewrite_patch
  run check
  assert_status 1
  assert_contains "${output}" "mode change"
  assert_not_contains "${output}" "does not apply"
}

test_check_fails_for_a_new_empty_file_in_the_patch() {
  : >vendor/crossterm/src/empty.rs
  rewrite_patch
  run check
  assert_status 1
  assert_contains "${output}" "changes vendor/crossterm/src/empty.rs with no line"
  assert_not_contains "${output}" "does not apply"
}

test_check_fails_for_a_rename_in_the_patch() {
  mv vendor/crossterm/src/big.rs vendor/crossterm/src/large.rs
  rewrite_patch -M
  run check
  assert_status 1
  assert_contains "${output}" "rename"
  assert_not_contains "${output}" "does not apply"
}

test_check_fails_when_an_attribute_lets_git_change_one_file_of_the_copy() {
  printf 'vendor/crossterm/src/unix.rs eol=crlf\n' >>.gitattributes
  run check
  assert_status 1
  assert_contains "${output}" "git can change the bytes of files of vendor/crossterm"
  assert_contains "${output}" "vendor/crossterm/src/unix.rs (eol: crlf)"
}

test_check_fails_when_the_crate_brings_attributes_that_change_its_files() {
  cd /
  rm -rf "${work}/repo" "${work}/source" "${CARGO_HOME}"
  crate_attributes='*.rs text'
  make_source
  make_repo
  crate_attributes=''
  run check
  assert_status 1
  assert_contains "${output}" "vendor/crossterm/src/unix.rs (text: set)"
}

test_check_fails_when_git_can_change_the_line_ends() {
  git rm -q .gitattributes
  run check
  assert_status 1
  assert_contains "${output}" "-text"
}

run_tests
