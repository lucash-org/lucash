#!/usr/bin/env bash
#
# Checks each copy of a third-party crate that lucash keeps. The folder
# lucash/vendor/NAME holds vendor.ini and patch.diff for one copy:
#   - The copy at the path of vendor.ini, with patch.diff taken out, must be the
#     tree of vendor.ini: the crate as crates.io serves it, and nothing else.
#   - When the cargo cache holds the archive of the crate, its sha256 must be the
#     checksum of vendor.ini, and its files must make that tree.
#   - Git must keep the bytes of the copy: its path has the attribute -text.
#   - Cargo.lock must take the crate from the copy, and from no registry.
#   - patch.diff can add no more than patch_limit lines.
# Each path of vendored_paths in compat-lib.sh must have one such folder.

set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

# shellcheck source=scripts/lucash/compat-lib.sh
source scripts/lucash/compat-lib.sh

readonly vendor_dir=lucash/vendor
readonly patch_limit=50

failures=0
count=0

report_error() {
  echo "error: $*" >&2
  failures=$((failures + 1))
}

sha256_of() {
  if command -v sha256sum >/dev/null; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

lines() {
  if (($1 == 1)); then
    echo "1 line"
  else
    echo "$1 lines"
  fi
}

# Prints the git tree of the files under PATH in the repository at DIR, with the
# files that git ignores. With PATCH, it takes the patch out first.
tree_of() {
  local dir=$1 path=$2 patch=${3:-}
  local index="${scratch}/index.${RANDOM}${RANDOM}"
  GIT_INDEX_FILE=${index} git -C "${dir}" -c core.autocrlf=false add --force -- "${path}" || return 1
  if [[ -n "${patch}" ]]; then
    GIT_INDEX_FILE=${index} git -C "${dir}" apply --cached -R "${patch}" 2>/dev/null || return 1
  fi
  GIT_INDEX_FILE=${index} git -C "${dir}" write-tree --prefix="${path}/"
}

ini_value() {
  git config -f "$1" "vendor.$2" || true
}

check_archive() {
  local crate=$1 version=$2 checksum=$3 tree=$4 path=$5
  local cache="${CARGO_HOME:-${HOME}/.cargo}/registry/cache"
  local archive=""
  if [[ -d "${cache}" ]]; then
    archive=$(find "${cache}" -maxdepth 2 -name "${crate}-${version}.crate" -print -quit)
  fi
  if [[ -z "${archive}" ]]; then
    echo "note: the archive of ${crate} ${version} is not in the cargo cache, so its checksum is not checked here."
    return
  fi
  local actual
  actual=$(sha256_of "${archive}")
  if [[ "${actual}" != "${checksum}" ]]; then
    report_error "${archive} has the sha256 ${actual}, not the checksum ${checksum} of vendor.ini."
    return
  fi
  local repo="${scratch}/archive-${crate}"
  rm -rf "${repo}"
  git -c init.defaultBranch=main init -q "${repo}"
  mkdir -p "${repo}/${path%/*}"
  tar -xzf "${archive}" -C "${repo}/${path%/*}"
  mv "${repo}/${path%/*}/${crate}-${version}" "${repo}/${path}"
  local from_archive
  from_archive=$(tree_of "${repo}" "${path}") || from_archive="(none)"
  if [[ "${from_archive}" != "${tree}" ]]; then
    report_error "the archive ${archive} does not hold the tree ${tree} of vendor.ini, but ${from_archive}."
  fi
}

# Prints "VERSION local", "VERSION registry", or "VERSION unused" for each entry of
# CRATE in Cargo.lock.
lock_entries() {
  awk -v crate="$1" '
    function flush() { if (name == crate) print version " " kind }
    /^\[\[package\]\]/ { flush(); name = ""; version = ""; kind = "local"; next }
    /^\[\[patch\.unused\]\]/ { flush(); name = ""; version = ""; kind = "unused"; next }
    /^\[/ { flush(); name = ""; next }
    /^name = / { name = $3; gsub(/"/, "", name) }
    /^version = / { version = $3; gsub(/"/, "", version) }
    /^source = / { kind = "registry" }
    END { flush() }
  ' Cargo.lock
}

check_lock() {
  local crate=$1 version=$2 path=$3
  local entries
  entries=$(lock_entries "${crate}")
  if grep -q ' unused$' <<<"${entries}"; then
    report_error "Cargo does not use the copy at ${path}: Cargo.lock lists ${crate} under patch.unused."
  fi
  if grep -q ' registry$' <<<"${entries}"; then
    report_error "Cargo.lock takes ${crate} from a registry, so a crate builds without the copy at ${path}."
  fi
  if ! grep -qx "${version} local" <<<"${entries}"; then
    report_error "Cargo.lock has no ${crate} ${version} from the copy at ${path}."
  fi
}

check_copy() {
  local folder=$1
  local ini="${folder}/vendor.ini" patch="${folder}/patch.diff"
  local crate version path checksum tree
  crate=$(ini_value "${ini}" crate)
  version=$(ini_value "${ini}" version)
  path=$(ini_value "${ini}" path)
  checksum=$(ini_value "${ini}" checksum)
  tree=$(ini_value "${ini}" tree)
  if [[ -z "${crate}" || -z "${version}" || -z "${path}" || -z "${checksum}" || -z "${tree}" ]]; then
    report_error "${ini} needs vendor.crate, vendor.version, vendor.path, vendor.checksum, and vendor.tree."
    return
  fi
  if [[ " ${vendored_paths[*]} " != *" ${path} "* ]]; then
    report_error "the path ${path} of ${ini} is not in vendored_paths of compat-lib.sh."
    return
  fi
  if [[ ! -d "${path}" || ! -f "${patch}" ]]; then
    report_error "${path} or ${patch} is missing."
    return
  fi
  count=$((count + 1))
  if [[ "$(git check-attr text -- "${path}/Cargo.toml")" != *": text: unset" ]]; then
    report_error "git can change the line ends of ${path}. Give it the attribute -text in .gitattributes: ${path}/** -text"
  fi
  local pristine
  if ! pristine=$(tree_of "$(pwd)" "${path}" "$(pwd)/${patch}"); then
    report_error "${patch} does not apply in reverse to ${path}."
    return
  fi
  if [[ "${pristine}" != "${tree}" ]]; then
    report_error "${path} is not ${crate} ${version} with its patch: without ${patch}, its tree is ${pristine}, not ${tree}."
  fi
  check_archive "${crate}" "${version}" "${checksum}" "${tree}" "${path}"
  check_lock "${crate}" "${version}" "${path}"
  local added
  added=$(grep -E '^\+' "${patch}" | grep -cvE '^\+\+\+ ') || true
  if ((added > patch_limit)); then
    report_error "${patch} adds ${added} lines. The limit for the patch of a copy is ${patch_limit}."
  fi
  echo "vendored ${crate} ${version} at ${path}: the copy is its crates.io source with its patch, and its patch adds $(lines "${added}") (limit ${patch_limit})."
}

for vendored_path in "${vendored_paths[@]}"; do
  found=0
  for ini in "${vendor_dir}"/*/vendor.ini; do
    [[ -f "${ini}" ]] || continue
    if [[ "$(ini_value "${ini}" path)" == "${vendored_path}" ]]; then
      found=$((found + 1))
    fi
  done
  if ((found != 1)); then
    report_error "${vendored_path} has no folder in ${vendor_dir} with a vendor.ini for it, or has more than one."
  fi
done

for ini in "${vendor_dir}"/*/vendor.ini; do
  [[ -f "${ini}" ]] || continue
  check_copy "${ini%/vendor.ini}"
done

if ((failures > 0)); then
  exit 1
fi

echo "vendored crates: ${count} checked."
