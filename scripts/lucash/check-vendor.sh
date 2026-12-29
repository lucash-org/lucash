#!/usr/bin/env bash
#
# Checks each copy of a third-party crate that lucash keeps. The folder
# lucash/vendor/NAME holds vendor.ini and patch.diff for one copy:
#   - crates.io must give the checksum of vendor.ini for the crate and version, in
#     its index entry. The archive must have that sha256, and its files must make
#     the tree of vendor.ini.
#   - The copy at the path of vendor.ini, with patch.diff taken out, must be that
#     tree, and nothing else.
#   - The index entry and the archive come from fetch-vendor-sources.sh, or else
#     from a crates.io folder of the cargo cache, and from no other registry.
#     Without them, the check fails: no copy passes on data that only the change
#     gives.
#   - Git must keep the bytes of the copy: each of its files has the attribute -text,
#     and no eol, filter, ident, or working-tree-encoding attribute. The trees come
#     from the bytes of the files, with no attribute or filter of git applied.
#   - Cargo.lock must take the crate from the copy, and from no registry.
#   - patch.diff can add and remove no more than patch_limit lines together, as git
#     apply counts them. A record that it cannot count, such as a binary change, a
#     rename, or a change of mode, fails.
#   - vendor.path is a folder directly under vendor/, and no symbolic link is on its way.
#     The copy holds only files and folders.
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

# Prints the git tree of the bytes of the files under PATH in the repository at DIR, with
# no attribute or filter of git applied. With PATCH, it takes the patch out first. A path
# that is not a regular file or a folder, such as a symbolic link, gives no tree.
tree_of() {
  local dir=$1 path=$2 patch=${3:-}
  local index="${scratch}/index.${RANDOM}${RANDOM}" file mode
  [[ -z "$(cd "${dir}" && find "${path}" ! -type f ! -type d -print -quit)" ]] || return 1
  (cd "${dir}" && find "${path}" -type f | LC_ALL=C sort) | while IFS= read -r file; do
    mode=100644
    [[ -x "${dir}/${file}" ]] && mode=100755
    printf '%s %s\t%s\n' "${mode}" "$(git -C "${dir}" hash-object -w --no-filters -- "${file}")" "${file}"
  done | GIT_INDEX_FILE=${index} git -C "${dir}" update-index --add --index-info || return 1
  if [[ -n "${patch}" ]]; then
    GIT_INDEX_FILE=${index} git -C "${dir}" apply --cached -R "${patch}" 2>/dev/null || return 1
  fi
  GIT_INDEX_FILE=${index} git -C "${dir}" write-tree --prefix="${path}/"
}

# Prints each file under PATH that git can change when it adds or checks out the file, with
# the attribute that lets it: any text, eol, filter, ident, or working-tree-encoding
# attribute other than -text.
changing_attributes() {
  find "$1" -type f | LC_ALL=C sort | git check-attr --stdin text eol filter ident working-tree-encoding |
    awk -F': ' '($2 == "text" && $3 != "unset") || ($2 != "text" && $3 != "unspecified") { print $1 " (" $2 ": " $3 ")" }'
}

ini_value() {
  git config -f "$1" "vendor.$2" || true
}

# The cargo cache folders of crates.io. Cargo names each registry folder after the host of
# its index, so another registry cannot have one of these names.
crates_io_cache_folders() {
  local kind=$1 folder
  for folder in "${CARGO_HOME:-${HOME}/.cargo}/registry/${kind}"/index.crates.io-*; do
    [[ -d "${folder}" ]] && echo "${folder}"
  done
  return 0
}

# Prints the checksum of CRATE VERSION in the index entry FILE.
checksum_in_entry() {
  LC_ALL=C tr '\0' '\n' <"$1" | awk -v key="\"name\":\"$2\",\"vers\":\"$3\"" '
    index($0, key) && match($0, /"cksum":"[0-9a-f]+"/) { print substr($0, RSTART + 9, RLENGTH - 10); exit }
  ' || true
}

# Prints each checksum that crates.io gives for CRATE VERSION, one per line: from the index
# entry of fetch-vendor-sources.sh, or else from each crates.io index cache of cargo. Prints
# nothing if none. More than one line means that the cargo caches do not agree.
crates_io_checksum() {
  local crate=$1 version=$2
  local fetched="${vendor_sources_dir}/index/${crate}"
  if [[ -f "${fetched}" ]]; then
    checksum_in_entry "${fetched}" "${crate}" "${version}"
    return 0
  fi
  local folder entry
  crates_io_cache_folders index | while IFS= read -r folder; do
    entry="${folder}/.cache/$(crates_io_index_path "${crate}")"
    [[ -f "${entry}" ]] && checksum_in_entry "${entry}" "${crate}" "${version}"
  done | LC_ALL=C sort -u
}

# Prints the path of the archive of CRATE VERSION, from fetch-vendor-sources.sh or from
# a crates.io cache of cargo. Prints nothing if none.
archive_of() {
  local crate=$1 version=$2
  local fetched="${vendor_sources_dir}/${crate}-${version}.crate"
  if [[ -f "${fetched}" ]]; then
    echo "${fetched}"
    return 0
  fi
  local folder
  crates_io_cache_folders cache | while IFS= read -r folder; do
    [[ -f "${folder}/${crate}-${version}.crate" ]] && echo "${folder}/${crate}-${version}.crate"
  done | head -n 1
}

# Checks the checksum of vendor.ini against crates.io, and the archive against both.
# Returns non-zero after it reports an error.
check_archive() {
  local crate=$1 version=$2 checksum=$3 tree=$4 path=$5
  local from_crates_io archive actual
  from_crates_io=$(crates_io_checksum "${crate}" "${version}")
  if [[ -z "${from_crates_io}" ]]; then
    report_error "no crates.io checksum for ${crate} ${version}. Run scripts/lucash/fetch-vendor-sources.sh."
    return 1
  fi
  if [[ "${from_crates_io}" == *$'\n'* ]]; then
    report_error "the crates.io caches of cargo give different checksums for ${crate} ${version}: $(tr '\n' ' ' <<<"${from_crates_io}")"
    return 1
  fi
  if [[ "${from_crates_io}" != "${checksum}" ]]; then
    report_error "crates.io gives the checksum ${from_crates_io} for ${crate} ${version}, not the checksum ${checksum} of vendor.ini."
    return 1
  fi
  archive=$(archive_of "${crate}" "${version}")
  if [[ -z "${archive}" ]]; then
    report_error "no archive of ${crate} ${version} in ${vendor_sources_dir} or the cargo cache. Run scripts/lucash/fetch-vendor-sources.sh."
    return 1
  fi
  actual=$(sha256_of "${archive}")
  if [[ "${actual}" != "${checksum}" ]]; then
    report_error "${archive} has the sha256 ${actual}, not the checksum ${checksum} that crates.io gives."
    return 1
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
    return 1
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

# Checks the values of vendor.ini before any use of them. Returns non-zero after an error.
check_values() {
  local ini=$1 crate=$2 version=$3 path=$4 checksum=$5 tree=$6
  local before=${failures}
  valid_crate_name "${crate}" ||
    report_error "${ini}: vendor.crate ${crate} is not a crates.io crate name."
  valid_crate_version "${version}" ||
    report_error "${ini}: vendor.version ${version} is not a semantic version."
  [[ ${checksum} =~ ^[0-9a-f]{64}$ ]] ||
    report_error "${ini}: vendor.checksum ${checksum} is not 64 hexadecimal digits."
  [[ ${tree} =~ ^([0-9a-f]{40}|[0-9a-f]{64})$ ]] ||
    report_error "${ini}: vendor.tree ${tree} is not a git object ID."
  [[ ${path} =~ ^vendor/[a-z0-9][a-z0-9_-]*$ ]] ||
    report_error "${ini}: vendor.path ${path} is not a folder directly under vendor/."
  ((failures == before))
}

# Checks that PATH and the vendor root are real folders, not symbolic links, and that
# PATCH is there. Returns non-zero after an error.
check_folder() {
  local path=$1 patch=$2
  if [[ -L vendor ]]; then
    report_error "vendor is a symbolic link."
  elif [[ -L "${path}" ]]; then
    report_error "${path} is a symbolic link."
  elif [[ ! -d "${path}" || ! -f "${patch}" ]]; then
    report_error "${path} or ${patch} is missing."
  elif [[ -n "$(find "${path}" ! -type f ! -type d -print -quit)" ]]; then
    report_error "${path} holds a path that is not a file or a folder: $(find "${path}" ! -type f ! -type d -print -quit)"
  else
    return 0
  fi
  return 1
}

# Counts the lines that PATCH adds and removes into patch_added and patch_removed, with the
# parser of git apply. A record that the line limit cannot count fails: a binary change, a
# rename, a copy, a change of mode, or a file with no changed line. Returns non-zero after
# an error.
patch_counts() {
  local patch=$1 stats summary before=${failures} plus minus file record
  patch_added=0
  patch_removed=0
  if ! stats=$(git apply --numstat "${patch}" 2>&1) || ! summary=$(git apply --summary "${patch}" 2>&1); then
    report_error "git apply cannot read ${patch}."
    return 1
  fi
  while IFS=$'\t' read -r plus minus file; do
    [[ -n "${file}" ]] || continue
    if [[ "${plus}" == "-" || "${minus}" == "-" ]]; then
      report_error "${patch} changes ${file} in binary form, which the line limit cannot count."
    elif ((plus + minus == 0)); then
      report_error "${patch} changes ${file} with no line that the line limit can count."
    else
      patch_added=$((patch_added + plus))
      patch_removed=$((patch_removed + minus))
    fi
  done <<<"${stats}"
  while IFS= read -r record; do
    case "${record}" in
      " rename "* | " copy "* | " mode change "*)
        report_error "${patch} has a${record}, which the line limit cannot count." ;;
    esac
  done <<<"${summary}"
  ((failures == before))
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
  check_values "${ini}" "${crate}" "${version}" "${path}" "${checksum}" "${tree}" || return
  if [[ " ${vendored_paths[*]} " != *" ${path} "* ]]; then
    report_error "the path ${path} of ${ini} is not in vendored_paths of compat-lib.sh."
    return
  fi
  check_folder "${path}" "${patch}" || return
  count=$((count + 1))
  local before=${failures} pristine
  patch_counts "${patch}" || return
  if ((patch_added + patch_removed > patch_limit)); then
    report_error "${patch} adds $(lines "${patch_added}") and removes $(lines "${patch_removed}"). The limit for the lines that the patch of a copy adds and removes together is ${patch_limit}."
  fi
  local changing
  changing=$(changing_attributes "${path}")
  if [[ -n "${changing}" ]]; then
    report_error "git can change the bytes of files of ${path}. Give the copy only the attribute -text in .gitattributes, ${path}/** -text, and no other: $(head -n 5 <<<"${changing}" | tr '\n' ' ')"
  fi
  if ! pristine=$(tree_of "$(pwd)" "${path}" "$(pwd)/${patch}"); then
    report_error "${patch} does not apply in reverse to ${path}."
    return
  fi
  if [[ "${pristine}" != "${tree}" ]]; then
    report_error "${path} is not ${crate} ${version} with its patch: without ${patch}, its tree is ${pristine}, not ${tree}."
  fi
  check_archive "${crate}" "${version}" "${checksum}" "${tree}" "${path}" || true
  check_lock "${crate}" "${version}" "${path}"
  if ((failures == before)); then
    echo "vendored ${crate} ${version} at ${path}: crates.io gives the checksum ${checksum}, the archive has it and holds the tree ${tree}, the copy is that tree with its patch, and its patch adds $(lines "${patch_added}") and removes $(lines "${patch_removed}") (limit ${patch_limit} together)."
  fi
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
