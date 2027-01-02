#!/usr/bin/env bash
#
# Gets the crates.io index entry and the archive of each copied crate of lucash/vendor,
# into LUCASH_VENDOR_SOURCES (target/vendor-sources by default). It checks nothing:
# scripts/lucash/check-vendor.sh compares them with vendor.ini and with the copy.

set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

# shellcheck source=scripts/lucash/compat-lib.sh
source scripts/lucash/compat-lib.sh

fetch() {
  curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 \
    --connect-timeout 30 --max-time 300 --output "$2" "$1"
}

mkdir -p "${vendor_sources_dir}/index"
for ini in lucash/vendor/*/vendor.ini; do
  [[ -f "${ini}" ]] || continue
  crate=$(git config -f "${ini}" vendor.crate || true)
  version=$(git config -f "${ini}" vendor.version || true)
  valid_crate_name "${crate}" || die "${ini}: vendor.crate ${crate} is not a crates.io crate name."
  valid_crate_version "${version}" || die "${ini}: vendor.version ${version} is not a semantic version."
  fetch "https://index.crates.io/$(crates_io_index_path "${crate}")" "${vendor_sources_dir}/index/${crate}"
  fetch "https://static.crates.io/crates/${crate}/${crate}-${version}.crate" \
    "${vendor_sources_dir}/${crate}-${version}.crate"
  echo "fetched the crates.io index entry and the archive of ${crate} ${version} into ${vendor_sources_dir}"
done
