"""Read-only, Git-index-based shell discovery and CI reporting."""

import fnmatch
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import stat
import subprocess
import sys

SHELLS = {"bash": "bash", "sh": "sh", "dash": "dash", "lucash": "lucash"}
SUFFIXES = {".sh", ".bash", ".lsh"}


def command(args, root):
    return subprocess.run(
        args, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        text=True, encoding="utf-8", errors="replace", check=False, timeout=120,
    )


def escape(value, property_value=False):
    text = str(value).replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
    if property_value:
        text = text.replace(":", "%3A").replace(",", "%2C")
    return text


def annotation(kind, message, path=None, line=None, column=None):
    props = {}
    if path is not None:
        props["file"] = path
    if line is not None:
        props["line"] = line
    if column is not None:
        props["col"] = column
    prefix = ",".join(f"{key}={escape(value, True)}" for key, value in props.items())
    print(f"::{kind}{' ' + prefix if prefix else ''}::{escape(message)}")


def shebang(first):
    if not first.startswith("#!"):
        return None
    try:
        words = shlex.split(first[2:].strip())
    except ValueError:
        return ""
    if not words:
        return ""
    interpreter = Path(words[0]).name
    if interpreter == "env":
        i = 1
        while i < len(words):
            word = words[i]
            if word in {"-u", "--unset", "-C", "--chdir"}:
                i += 2
                continue
            if word.startswith("-") or "=" in word:
                i += 1
                continue
            interpreter = Path(word).name
            break
        else:
            return ""
    return SHELLS.get(interpreter, "")


def candidate(path):
    with path.open("rb") as stream:
        first = stream.readline(4096).decode("utf-8", errors="replace")
    dialect = shebang(first)
    if dialect == "":
        return None
    if dialect:
        return dialect
    if path.suffix.lower() in SUFFIXES:
        return "lucash" if path.suffix.lower() == ".lsh" else "bash"
    return None


def discover(root, excludes):
    result = subprocess.run(
        ["git", "ls-files", "--cached", "-z"], cwd=root,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True, timeout=30,
    )
    for name in sorted(set(result.stdout.split(b"\0")) - {b""}):
        relative = os.fsdecode(name)
        path = root / relative
        if any(fnmatch.fnmatchcase(relative, pattern) for pattern in excludes):
            continue
        try:
            if not stat.S_ISREG(path.lstat().st_mode) or not path.resolve().is_relative_to(root):
                continue
        except FileNotFoundError:
            continue
        dialect = candidate(path)
        if dialect:
            relative.encode("utf-8", errors="strict")
            yield relative, dialect


def lsc_findings(result, relative, verify):
    unavailable = False
    pattern = re.compile(r"(?:(\d+):(\d+): )?(error|note): (.*)", re.DOTALL)
    for line in result.stdout.splitlines():
        prefix = relative + ":"
        if line.startswith(prefix):
            match = pattern.fullmatch(line[len(prefix):].lstrip())
            if match:
                row, column, kind, message = match.groups()
                if verify and "verification skipped: z3 not found or unavailable" in message:
                    unavailable = True
                    kind = "error"
                annotation("error" if kind == "error" else "notice", message, relative, row, column)
                continue
        annotation("notice", line, relative)
    if result.stderr:
        annotation("error" if result.returncode else "notice", result.stderr.strip(), relative)
    if result.returncode and not (result.stdout or result.stderr):
        annotation("error", f"lsc exited with status {result.returncode}", relative)
    return result.returncode != 0 or unavailable


def shellcheck_file(root, relative, dialect):
    result = command(
        ["shellcheck", "--norc", "--format=json", f"--shell={dialect}", "--", relative], root,
    )
    try:
        items = json.loads(result.stdout)
        if not isinstance(items, list):
            raise ValueError("expected a list of findings")
        for item in items:
            annotation(
                "error" if item["level"] == "error" else "warning",
                f'SC{item["code"]}: {item["message"]}', relative, item["line"], item["column"],
            )
    except (ValueError, TypeError, KeyError):
        annotation("error", "ShellCheck returned an invalid diagnostic report", relative)
        return True
    if result.stderr:
        annotation("error" if result.returncode else "notice", result.stderr.strip(), relative)
    if result.returncode not in (0, 1):
        annotation("error", f"ShellCheck exited with status {result.returncode}", relative)
    return result.returncode != 0


def audit(root, binary, excludes, verify, shellcheck, level):
    files = list(discover(root, excludes))
    failed = False
    shellchecked = 0
    for relative, shebang_dialect in files:
        flags = ["--ci", "--level", level]
        if verify:
            flags.append("--verify")
        result = command([binary, *flags, "--", relative], root)
        failed |= lsc_findings(result, relative, verify)
        if shellcheck and shebang_dialect != "lucash":
            classified = command([binary, "--dialect", "--", relative], root)
            if classified.returncode or classified.stdout.strip() not in ("bash", "lucash"):
                annotation("error", "lsc could not classify script for ShellCheck", relative)
                failed = True
            elif classified.stdout.strip() == "bash":
                shellchecked += 1
                failed |= shellcheck_file(root, relative, shebang_dialect)
    print(f"Lucash checked {len(files)} tracked shell file(s); ShellCheck checked {shellchecked}.")
    return int(failed)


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
    excludes = [line.strip() for line in os.environ.get("AUDIT_EXCLUDE", "").splitlines() if line.strip()]
    return audit(root, binary, excludes, verify, shellcheck, level)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, UnicodeError, subprocess.SubprocessError) as error:
        annotation("error", str(error))
        sys.exit(1)
