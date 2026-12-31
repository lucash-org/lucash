"""Find Git-tracked shell files without following symlinks or executing shebangs."""

import fnmatch
import os
from pathlib import Path
import shlex
import stat
import subprocess

from reporting import annotation

SHELLS = {"bash": "bash", "sh": "sh", "dash": "dash", "ash": "dash", "lucash": "lucash"}
SUFFIXES = {".sh", ".bash", ".lsh"}


def env_command(words):
    """Extract the common env shebang forms, including -S and --split-string."""
    i = 0
    splits = 0
    while i < len(words):
        word = words[i]
        if word in {"-u", "--unset", "-C", "--chdir"}:
            i += 2
            continue
        split = None
        if word in {"-S", "--split-string"}:
            i += 1
            if i == len(words):
                return []
            split = words[i]
        elif word.startswith("-S") and len(word) > 2:
            split = word[2:]
        elif word.startswith("--split-string="):
            split = word.partition("=")[2]
        if split is not None:
            splits += 1
            if splits > 64:
                return []
            words = shlex.split(split) + words[i + 1:]
            i = 0
            continue
        if word == "--":
            return words[i + 1:]
        if word.startswith("-") or "=" in word:
            i += 1
            continue
        return words[i:]
    return []


def shebang(first):
    # None means absent or malformed; "" means an explicit unsupported shell.
    if not first.startswith("#!"):
        return None
    try:
        words = shlex.split(first[2:].strip())
        if words and Path(words[0]).name == "env":
            words = env_command(words[1:])
        if words and Path(words[0]).name == "busybox":
            return "busybox" if len(words) > 1 and words[1] in {"sh", "ash"} else ""
        if words and Path(words[0]).name == "with-contenv":
            words = words[1:]
    except ValueError:
        return None
    if not words:
        return None
    return SHELLS.get(Path(words[0]).name, "")


def candidate(path, relative):
    suffix = path.suffix.lower()
    with path.open("rb") as stream:
        first = stream.readline(4096).decode("utf-8", errors="replace")
    dialect = shebang(first)
    if dialect == "":
        if suffix in SUFFIXES:
            annotation("notice", "Skipping file with an explicit unsupported interpreter", relative)
        return None
    if dialect:
        return dialect
    if suffix in SUFFIXES:
        if first.startswith("#!"):
            annotation("notice", "Malformed shebang; auditing by shell file extension", relative)
        return "lucash" if suffix == ".lsh" else "bash"
    if first.startswith("#!"):
        annotation("notice", "Malformed shebang without a shell extension; cannot identify interpreter", relative)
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
        try:
            dialect = candidate(path, relative)
            if not dialect:
                continue
            relative.encode("utf-8", errors="strict")
            yield relative, dialect
        except (OSError, UnicodeError) as error:
            annotation("error", f"Cannot read or represent shell file: {error}", relative)
            yield relative, None
