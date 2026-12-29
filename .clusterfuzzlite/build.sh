#!/bin/bash -eu

cd "$SRC/lucash"

# rust-toolchain.toml pins stable; cargo-fuzz and sanitizers need nightly.
export RUSTUP_TOOLCHAIN=nightly
# Fat LTO drops the SanitizerCoverage symbols libFuzzer needs at link time.
export CARGO_PROFILE_RELEASE_LTO=off
export CARGO_PROFILE_RELEASE_STRIP=false
export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only

cargo fuzz build -O --debug-assertions

host=$(rustc +nightly -vV | sed -n 's/^host: //p')
target_dir=""
for candidate in \
  "fuzz/target/${host}/release" \
  "target/${host}/release"
do
  if [[ -x "${candidate}/parser" && -x "${candidate}/lsc" ]]; then
    target_dir="${candidate}"
    break
  fi
done

if [[ -z "${target_dir}" ]]; then
  echo "error: parser and lsc fuzz binaries were not found" >&2
  exit 1
fi

cp "${target_dir}/parser" "${target_dir}/lsc" "$OUT/"
