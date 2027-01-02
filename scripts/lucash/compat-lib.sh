#!/usr/bin/env bash
#
# Shared functions of the compat patch queue. compat-queue.sh, compat-measure.sh,
# and check-fork-diff.sh source this file from the top of the repository.
#
# Two environment variables replace the slow steps, for the tests:
#   COMPAT_BUILD SOURCE OUT        builds the brush of SOURCE and prints its path.
#   COMPAT_RUN_CASES FOLDER SHELL  runs the case files of FOLDER on SHELL.

# shellcheck disable=SC2034

readonly queue_dir=lucash/compat
readonly queue_file=${queue_dir}/queue.ini
readonly series_file=${queue_dir}/series
readonly patches_dir=${queue_dir}/patches
readonly retired_dir=${queue_dir}/retired
readonly compat_cases_dir=brush-shell/tests/cases/compat
readonly compat_work=target/compat
readonly lucash_paths=(
  lucash
  scripts/lucash
  docs/lucash
  justfile
  CLAUDE.md
  README.md
  .github/workflows
  .github/actionlint.yaml
  fuzz
  .clusterfuzzlite
  SECURITY.md
  Cargo.lock
)

# The copies of third-party crates, each at an exact path. Their files are neither
# brush files nor lucash files: no compat patch and no glue changes them.
# scripts/lucash/check-vendor.sh checks each copy against its crates.io source and
# its patch in lucash/vendor.
readonly vendored_paths=(
  vendor/crossterm
)

# The downloads of fetch-vendor-sources.sh: the crates.io index entry and the archive of
# each copied crate.
readonly vendor_sources_dir=${LUCASH_VENDOR_SOURCES:-target/vendor-sources}

# Returns whether NAME is a crates.io crate name, which holds no `/` and no `..`.
valid_crate_name() {
  [[ $1 =~ ^[a-z0-9][a-z0-9_-]{0,63}$ ]]
}

# Returns whether VERSION is a semantic version, which holds no `/`.
valid_crate_version() {
  [[ $1 =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$ ]]
}

# Prints the path of CRATE in the crates.io index, as index.crates.io and cargo use it.
crates_io_index_path() {
  local crate=$1
  case ${#crate} in
    1) echo "1/${crate}" ;;
    2) echo "2/${crate}" ;;
    3) echo "3/${crate:0:1}/${crate}" ;;
    *) echo "${crate:0:2}/${crate:2:2}/${crate}" ;;
  esac
}

brush_pathspec=(.)
for lucash_path in "${lucash_paths[@]}" "${vendored_paths[@]}"; do
  brush_pathspec+=(":(exclude)${lucash_path}")
done
readonly brush_pathspec

scratch=$(mktemp -d "${TMPDIR:-/tmp}/compat.XXXXXX")
readonly scratch
trap 'rm -rf "${scratch}"' EXIT

die() {
  echo "error: $*" >&2
  exit 1
}

short() {
  git rev-parse --short=8 "$1"
}

queue_get() {
  git config -f "${queue_file}" --get "$1" || die "${queue_file} has no value for $1"
}

pin_commit() {
  queue_get upstream.commit
}

upstream_ref() {
  echo "${COMPAT_UPSTREAM_REF:-upstream/main}"
}

series_ids() {
  if [[ ! -f "${series_file}" ]]; then
    return 0
  fi
  grep -v '^[[:space:]]*$' "${series_file}" || true
}

patch_get() {
  git config -f "${patches_dir}/$1/patch.ini" --get "patch.$2" || true
}

patch_get_all() {
  git config -f "${patches_dir}/$1/patch.ini" --get-all "patch.$2" || true
}

working_tree() {
  local index="${scratch}/working-index"
  cp "$(git rev-parse --git-path index)" "${index}"
  GIT_INDEX_FILE=${index} git add -A
  GIT_INDEX_FILE=${index} git write-tree
}

series_prefix() {
  local count=$1
  if [[ -z "${count}" ]]; then
    series_ids
    return
  fi
  series_ids | awk -v count="${count}" 'NR <= count'
}

queue_tree() {
  local count=${1:-}
  local index="${scratch}/queue-index"
  local id
  rm -f "${index}"
  GIT_INDEX_FILE=${index} git read-tree "$(pin_commit)"
  while IFS= read -r id; do
    if ! GIT_INDEX_FILE=${index} git apply --cached --whitespace=nowarn \
      "${patches_dir}/${id}/patch.diff" 2>"${scratch}/apply.err"; then
      die "the patch ${id} does not apply to the pin and the patches before it: $(cat "${scratch}/apply.err")"
    fi
  done < <(series_prefix "${count}")
  GIT_INDEX_FILE=${index} git write-tree
}

queue_tree_at() {
  local revision=$1
  local index="${scratch}/queue-at-index"
  local diff="${scratch}/queue-at.diff"
  local id
  rm -f "${index}"
  GIT_INDEX_FILE=${index} git read-tree "$(git config --blob "${revision}:${queue_file}" --get upstream.commit)"
  while IFS= read -r id; do
    git show "${revision}:${patches_dir}/${id}/patch.diff" >"${diff}"
    if ! GIT_INDEX_FILE=${index} git apply --cached --whitespace=nowarn "${diff}" 2>"${scratch}/apply.err"; then
      die "the patch ${id} at ${revision} does not apply: $(cat "${scratch}/apply.err")"
    fi
  done < <(git show "${revision}:${series_file}" 2>/dev/null | grep -v '^[[:space:]]*$' || true)
  GIT_INDEX_FILE=${index} git write-tree
}

marked_cases() {
  awk '
    function value(line) {
      sub(/^[ \t-]*name:[ \t]*/, "", line)
      if (line ~ /^"/) { sub(/^"/, "", line); sub(/".*$/, "", line); return line }
      if (line ~ /^\047/) { sub(/^\047/, "", line); sub(/\047.*$/, "", line); return line }
      sub(/[ \t]+#.*$/, "", line)
      return line
    }
    /^name:/ { set = value($0) }
    /^  - name:/ { name = value($0) }
    /^    known_failure:[ \t]*true/ { print set "::" name }
  '
}

# Prints the package name of the brush shell in SOURCE.
compat_package() {
  local source=$1
  awk -F'"' '/^name = / { print $2; exit }' "${source}/brush-shell/Cargo.toml"
}

compat_build() {
  local source=$1
  local out=$2
  if [[ -n "${COMPAT_BUILD:-}" ]]; then
    "${COMPAT_BUILD}" "${source}" "${out}"
    return
  fi
  local package
  package=$(compat_package "${source}")
  (cd "${source}" && env -u RUSTUP_TOOLCHAIN CARGO_TARGET_DIR="${out}" cargo build -q -p "${package}" >&2) ||
    return 1
  echo "${out}/debug/brush"
}

# Prints the target folder of cargo builds: CARGO_TARGET_DIR when it is set, or the target
# folder of this tree.
compat_target_dir() {
  echo "${CARGO_TARGET_DIR:-${PWD}/target}"
}

compat_tree_shell() {
  if [[ -n "${COMPAT_BUILD:-}" ]]; then
    "${COMPAT_BUILD}" "${PWD}" "${PWD}/${compat_work}/tree"
    return
  fi
  local target
  target=$(compat_target_dir)
  env -u RUSTUP_TOOLCHAIN CARGO_TARGET_DIR="${target}" cargo build -q -p lucash-brush-shell -p lucash >&2 ||
    return 1
  echo "${target}/debug/brush"
}

compat_pristine() {
  local commit
  commit=$(git rev-parse "$1^{commit}")
  local cache="${PWD}/${compat_work}/pristine/${commit}"
  if [[ -x "${cache}/brush" ]]; then
    echo "${cache}/brush"
    return
  fi
  local source="${PWD}/${compat_work}/worktrees/${commit}"
  git worktree remove --force "${source}" >/dev/null 2>&1 || true
  git worktree add -q --detach "${source}" "${commit}" >&2
  local built
  if ! built=$(compat_build "${source}" "${PWD}/${compat_work}/pristine-build"); then
    git worktree remove --force "${source}" >/dev/null 2>&1 || true
    die "the build of pristine brush at ${commit} failed"
  fi
  mkdir -p "${cache}"
  cp "${built}" "${cache}/brush"
  git worktree remove --force "${source}"
  echo "${cache}/brush"
}

compat_oracle() {
  local bash_path=${BASH_PATH:-}
  if [[ -z "${bash_path}" ]] && command -v brew >/dev/null; then
    bash_path="$(brew --prefix bash)/bin/bash"
  fi
  bash_path=${bash_path:-$(command -v bash)}
  local version pinned
  version=$("${bash_path}" --version | sed -nE '1s/.*version ([0-9]+\.[0-9]+\.[0-9]+).*/\1/p')
  pinned=$(queue_get oracle.bash)
  if [[ "${version}" != "${pinned}" && "${version}" != "${pinned}".* ]]; then
    die "the oracle ${bash_path} is bash ${version}, but ${queue_file} pins bash ${pinned}. Set BASH_PATH to bash ${pinned}."
  fi
  echo "${bash_path}"
}

compat_harness() {
  local cached="${scratch}/harness"
  if [[ -s "${cached}" ]]; then
    cat "${cached}"
    return
  fi
  env -u RUSTUP_TOOLCHAIN cargo test -q --test brush-compat-tests --no-run --message-format=json 2>/dev/null |
    grep '"name":"brush-compat-tests"' | grep -o '"executable":"[^"]*"' | tail -1 | cut -d'"' -f4 >"${cached}"
  if [[ ! -s "${cached}" ]]; then
    die "the build of the compat harness failed. Run: cargo test --test brush-compat-tests --no-run"
  fi
  cat "${cached}"
}

absolute() {
  if [[ "$1" == /* ]]; then
    echo "$1"
    return
  fi
  echo "${PWD}/$1"
}

# Checks that the cases can run: the oracle is the pinned bash, and the harness builds. A fake
# runner of the tests needs neither.
compat_check_runner() {
  if [[ -n "${COMPAT_RUN_CASES:-}" ]]; then
    return
  fi
  compat_oracle >/dev/null || return 1
  compat_harness >/dev/null || return 1
}

compat_run_cases() {
  local folder=$1
  local shell=$2
  shift 2
  if [[ -n "${COMPAT_RUN_CASES:-}" ]]; then
    "${COMPAT_RUN_CASES}" "${folder}" "${shell}"
    return
  fi
  "$(compat_harness)" --bash-path "$(compat_oracle)" --test-cases-path "$(absolute "${folder}")" \
    --brush-path "$(absolute "${shell}")" "$@"
}
