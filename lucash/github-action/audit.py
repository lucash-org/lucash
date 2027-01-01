"""Read-only, Git-index-based shell discovery and CI reporting."""

import json
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys

from discovery import discover
from reporting import annotation, lsc_findings


def command(args, root, timeout=120, input_text=None):
    # Every POSIX checker owns a separate process group, including any solver
    # or other child it starts. Killing only its leader can leave work running.
    own_group = os.name == "posix"
    with subprocess.Popen(
        args, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        stdin=subprocess.PIPE if input_text is not None else subprocess.DEVNULL,
        text=True, encoding="utf-8", errors="replace", start_new_session=own_group,
    ) as process:
        try:
            out, err = process.communicate(input=input_text, timeout=timeout)
        except subprocess.TimeoutExpired:
            try:
                if own_group:
                    os.killpg(process.pid, signal.SIGKILL)
                else:
                    process.kill()
            except ProcessLookupError:
                # The checker exited between the timeout and kill; no process remains.
                pass
            # The timeout is a hard failure; do not drain pipes after it.
            # Context-manager cleanup closes the pipes and reaps the leader.
            raise
        return subprocess.CompletedProcess(args, process.returncode, out, err)


def shellcheck_file(root, relative, dialect):
    if dialect == "busybox":
        version = command(["shellcheck", "--version"], root)
        match = re.search(r"(?m)^version:\s*(\d+)\.(\d+)", version.stdout)
        if not version.returncode and match and tuple(map(int, match.groups())) < (0, 10):
            annotation("notice", "ShellCheck before 0.10 lacks BusyBox support; using dash dialect", relative)
            dialect = "dash"
    result = command(
        ["shellcheck", "--norc", "--format=json1", f"--shell={dialect}", "--", relative], root,
    )
    blocking = False
    try:
        items = json.loads(result.stdout)["comments"]
        if not isinstance(items, list):
            raise ValueError("expected a list of findings")
        for item in items:
            code = item["code"]
            if code == 1091:
                # Reporting a source we deliberately did not follow is a
                # coverage notice; tracked files are audited independently.
                kind = "notice"
            else:
                blocking = True
                kind = "error" if item["level"] == "error" else "warning"
            annotation(kind, f'SC{code}: {item["message"]}', relative, item["line"], item["column"])
    except (ValueError, TypeError, KeyError):
        annotation("error", f"ShellCheck returned an invalid diagnostic report (status {result.returncode})", relative)
        if result.stderr:
            annotation("error", result.stderr.strip(), relative)
        return True
    if result.stderr:
        annotation("error" if result.returncode else "notice", result.stderr.strip(), relative)
    if result.returncode not in (0, 1) or (result.returncode and not items):
        annotation("error", f"ShellCheck exited with status {result.returncode}", relative)
        return True
    return blocking or bool(result.returncode and result.stderr)


def audit_file(root, binary, relative, dialect, flags, verify, shellcheck):
    result = command([binary, *flags, "--", relative], root)
    failed = lsc_findings(result, relative, verify)
    if not shellcheck:
        return failed, 0
    classified = command([binary, "--dialect", "--", relative], root)
    actual = classified.stdout.strip()
    if classified.returncode or actual not in ("bash", "lucash"):
        annotation("error", "lsc could not classify script for ShellCheck", relative)
        return True, 0
    if actual == "lucash" or dialect == "lucash":
        annotation("notice", "ShellCheck skipped: Lucash-only dialect; lsc checked source", relative)
        return failed, 0
    return shellcheck_file(root, relative, dialect) or failed, 1


def audit(root, binary, excludes, verify, shellcheck, level):
    files = list(discover(root, excludes))
    flags = ["--ci", "--level", level]
    if verify:
        flags.append("--verify")
    failed = False
    shellchecked = 0
    processed = 0
    for relative, dialect in files:
        if dialect is None:
            failed = True
            continue
        try:
            file_failed, checked = audit_file(root, binary, relative, dialect, flags, verify, shellcheck)
            failed |= file_failed
            shellchecked += checked
            processed += 1
        except subprocess.TimeoutExpired:
            annotation("error", "Static checker timed out; continuing with remaining files", relative)
            failed = True
        except OSError as error:
            annotation("error", f"Static checker could not run: {error}", relative)
            failed = True
    print(f"Lucash checked {processed} tracked shell file(s) ({len(files)} discovered); ShellCheck checked {shellchecked}.")
    return int(failed)


def check_solver(root):
    result = command(["z3", "-in", "-smt2"], root, timeout=10, input_text="(check-sat)\n")
    if result.returncode or result.stdout.strip() != "sat":
        raise ValueError("Z3 verification requested but solver health check failed")


def boolean(name):
    value = os.environ.get(name, "false")
    if value not in ("true", "false"):
        raise ValueError(f"{name} must be true or false")
    return value == "true"


def main():
    workspace = Path(os.environ["GITHUB_WORKSPACE"]).resolve()
    root = (workspace / os.environ.get("AUDIT_DIRECTORY", ".")).resolve()
    if not root.is_relative_to(workspace):
        raise ValueError("working-directory must be inside GITHUB_WORKSPACE")
    actual = command(["git", "rev-parse", "--show-toplevel"], root)
    if actual.returncode or Path(actual.stdout.strip()).resolve() != root:
        raise ValueError("working-directory must be a Git checkout root")
    binary = os.environ["LSC_BINARY"]
    level = os.environ.get("AUDIT_LEVEL", "basic")
    if level not in ("basic", "strict", "strong"):
        raise ValueError("level must be basic, strict, or strong")
    verify, shellcheck = boolean("AUDIT_VERIFY"), boolean("AUDIT_SHELLCHECK")
    for requested, tool in [(verify, "z3"), (shellcheck, "shellcheck")]:
        if requested and not shutil.which(tool):
            raise ValueError(f"{tool} was requested but is not installed on PATH")
    if verify:
        check_solver(root)
    excludes = [line.strip() for line in os.environ.get("AUDIT_EXCLUDE", "").splitlines() if line.strip()]
    return audit(root, binary, excludes, verify, shellcheck, level)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, UnicodeError, subprocess.SubprocessError) as error:
        annotation("error", str(error))
        sys.exit(1)
