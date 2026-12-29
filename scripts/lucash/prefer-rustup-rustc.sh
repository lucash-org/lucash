#!/usr/bin/env bash
# Put the rustup toolchain's rustc ahead of any Homebrew rustc on PATH.
# Homebrew's rustc does not ship llvm-cov, and a silent empty `rustup which`
# would otherwise prepend "." to PATH.

set -euo pipefail

rustup_bin="$(command -v rustup || true)"
if [[ -x /usr/local/opt/rustup/bin/rustup ]]; then
  rustup_bin=/usr/local/opt/rustup/bin/rustup
elif [[ -x /opt/homebrew/opt/rustup/bin/rustup ]]; then
  rustup_bin=/opt/homebrew/opt/rustup/bin/rustup
fi

if [[ -z "${rustup_bin}" || ! -x "${rustup_bin}" ]]; then
  echo "rustup was not found" >&2
  exit 1
fi

rustc_path="$("${rustup_bin}" which rustc)"
if [[ -z "${rustc_path}" || ! -x "${rustc_path}" ]]; then
  echo "rustup which rustc did not return an executable path" >&2
  exit 1
fi

dirname "${rustc_path}" >> "${GITHUB_PATH}"
