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
YAML_SUFFIXES = {".yml", ".yaml"}
ACTION_FILENAMES = {"action.yml", "action.yaml"}


def is_yaml_target(relative):
    """Identify GitHub Actions workflow files and action manifests by path."""
    normalized = relative.replace("\\", "/")
    parts = normalized.split("/")
    if len(parts) == 3 and parts[0] == ".github" and parts[1] == "workflows":
        return Path(parts[2]).suffix.lower() in YAML_SUFFIXES
    return Path(normalized).name.lower() in ACTION_FILENAMES


def env_command(words):
    """Extract the common env shebang forms, including -S and --split-string."""
    i = 0
    splits = 0
    options = True
    while i < len(words):
        word = words[i]
        if options and word in {"-u", "--unset", "-C", "--chdir", "-P"}:
            i += 2
            continue
        split = None
        if options and word in {"-S", "--split-string"}:
            i += 1
            if i == len(words):
                return []
            # The shebang has already been tokenized. Do not split a quoted
            # assignment or option argument a second time. A single quoted
            # payload is also accepted for conservative discovery.
            if i + 1 < len(words):
                continue
            split = words[i]
        elif options and word.startswith("-S") and len(word) > 2:
            split = word[2:]
        elif options and word.startswith("--split-string="):
            split = word.partition("=")[2]
        if split is not None:
            splits += 1
            if splits > 64:
                return []
            # An attached assignment may already be a quoted token; only
            # split a standalone payload or one that is not an assignment.
            key, separator, _ = split.partition("=")
            already_tokenized = bool(i + 1 < len(words) and separator and key and not any(c.isspace() for c in key) and not key.startswith("-"))
            words = ([split] if already_tokenized else shlex.split(split)) + words[i + 1:]
            i = 0
            continue
        if options and word == "--":
            options = False
        elif not ((options and word.startswith("-")) or "=" in word):
            return words[i:]
        i += 1
    return []


def shebang(first):
    # None means absent or malformed; "" means an explicit unsupported shell.
    if not first.startswith("#!"):
        return None
    try:
        words = shlex.split(first[2:].strip())
        for _ in range(16):
            if not words:
                return None
            name = Path(words[0]).name
            if name == "env":
                words = env_command(words[1:])
            elif name == "busybox":
                return "busybox" if len(words) > 1 and words[1] in {"sh", "ash"} else ""
            elif name == "with-contenv":
                words = words[1:]
            else:
                return SHELLS.get(name, "")
    except ValueError:
        return None
    return None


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


def discover(root, excludes, scan_yaml=True):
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
        except (OSError, RuntimeError) as error:
            annotation("error", f"Cannot inspect tracked file: {error}", relative)
            yield relative, None
            continue
        try:
            if scan_yaml and is_yaml_target(relative):
                relative.encode("utf-8", errors="strict")
                yield relative, "yaml"
                continue
            dialect = candidate(path, relative)
            if not dialect:
                continue
            relative.encode("utf-8", errors="strict")
            yield relative, dialect
        except (OSError, UnicodeError) as error:
            annotation("error", f"Cannot read or represent shell file: {error}", relative)
            yield relative, None
