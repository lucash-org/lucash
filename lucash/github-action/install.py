"""Install an explicitly selected checker from trusted action code or a verified release."""

import hashlib
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile

from audit import annotation

REPOSITORY = "lucash-org/lucash"
WORKFLOW = f"{REPOSITORY}/.github/workflows/lucash-release.yml"


def run(*args, cwd=None, env=None):
    subprocess.run(args, cwd=cwd, env=env, check=True, timeout=1200)


def checker_environment():
    environment = os.environ.copy()
    environment.pop("GH_TOKEN", None)
    environment.pop("GITHUB_TOKEN", None)
    return environment


def target():
    arch = {"x86_64": "x86_64", "amd64": "x86_64", "arm64": "aarch64", "aarch64": "aarch64"}.get(
        platform.machine().lower()
    )
    os_name = {"Linux": "unknown-linux-gnu", "Darwin": "apple-darwin"}.get(platform.system())
    if not arch or not os_name:
        raise ValueError("Release installation supports Linux and macOS x86_64 or ARM64")
    return f"{arch}-{os_name}"


def extract_lsc(archive, destination):
    with tarfile.open(archive, "r:gz") as tar:
        members = [m for m in tar.getmembers() if Path(m.name).name == "lsc"]
        if len(members) != 1 or not members[0].isfile() or not 0 < members[0].size <= 128 * 1024 * 1024:
            raise ValueError("Archive must contain exactly one regular, bounded lsc executable")
        with tar.extractfile(members[0]) as source, destination.open("xb") as output:
            shutil.copyfileobj(source, output)
    destination.chmod(0o755)


def sha256_file(path):
    digest = hashlib.sha256()
    with path.open("rb") as data:
        for chunk in iter(lambda: data.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def release(version, temporary):
    if not re.fullmatch(r"v\d+\.\d+\.\d+(?:-[a-zA-Z0-9.-]+)?", version):
        raise ValueError("version must be source or an exact vMAJOR.MINOR.PATCH tag")
    stem = f"lucash-{target()}"
    archive = temporary / f"{stem}.tar.gz"
    checksum = temporary / f"{stem}.sha256"
    run("gh", "release", "download", version, "--repo", REPOSITORY,
        "--pattern", archive.name, "--pattern", checksum.name, "--dir", str(temporary))
    fields = checksum.read_text(encoding="ascii").split()
    if not fields or not re.fullmatch("[a-fA-F0-9]{64}", fields[0]):
        raise ValueError("Invalid published SHA-256")
    digest = sha256_file(archive)
    if digest.lower() != fields[0].lower():
        raise ValueError("Lucash release checksum mismatch")
    digest = subprocess.check_output(
        ["gh", "api", f"repos/{REPOSITORY}/commits/tags/{version}", "--jq", ".sha"],
        text=True, timeout=30,
    ).strip()
    if not re.fullmatch(r"[a-f0-9]{40}", digest):
        raise ValueError("Release tag did not resolve to a commit SHA")
    run("gh", "attestation", "verify", str(archive), "--repo", REPOSITORY,
        "--signer-workflow", WORKFLOW, "--source-ref", f"refs/tags/{version}",
        "--source-digest", digest, "--deny-self-hosted-runners")
    binary = temporary / "lsc"
    extract_lsc(archive, binary)
    actual = subprocess.check_output([binary, "--version"], text=True, timeout=30, env=checker_environment()).strip()
    if actual != f"lsc {version[1:]}":
        raise ValueError("Attested lsc version does not match the requested release tag")
    return binary


def source(temporary):
    repo = Path(__file__).resolve().parents[2]
    environment = checker_environment()
    environment["CARGO_TARGET_DIR"] = str(temporary / "target")
    environment.pop("RUSTUP_TOOLCHAIN", None)
    run("cargo", "build", "--locked", "--release", "-p", "lsc", cwd=repo, env=environment)
    return temporary / "target" / "release" / "lsc"


def main():
    override = os.environ.get("LSC_PATH", "")
    if override:
        binary = Path(override)
        if not binary.is_absolute() or not binary.is_file() or not os.access(binary, os.X_OK):
            raise ValueError("lsc-path must be an absolute executable file")
    else:
        temporary = Path(tempfile.mkdtemp(prefix="lucash-audit-", dir=os.environ["RUNNER_TEMP"]))
        version = os.environ.get("LSC_VERSION", "source")
        binary = source(temporary) if version == "source" else release(version, temporary)
    output = subprocess.check_output([binary, "--help"], text=True, timeout=30, env=checker_environment())
    scan_yaml = os.environ.get("AUDIT_SCAN_YAML", "true")
    if scan_yaml not in ("true", "false"):
        raise ValueError("AUDIT_SCAN_YAML must be true or false")
    if "--ci" not in output or "--dialect" not in output:
        raise ValueError("This lsc version does not support CI audit mode; use a newer release or source")
    if scan_yaml == "true" and "--extract-yaml" not in output:
        raise ValueError("This lsc version does not support YAML scanning; use a newer release, source, or set scan-yaml: false")
    path = str(binary)
    if "\r" in path or "\n" in path:
        raise ValueError("Invalid executable path")
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as file:
        file.write(f"binary={path}\n")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.SubprocessError, tarfile.TarError) as error:
        annotation("error", str(error))
        sys.exit(1)
