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


def shellcheck_dialect(root, relative, dialect):
    if dialect == "busybox":
        version = command(["shellcheck", "--version"], root)
        match = re.search(r"(?m)^version:\s*(\d+)\.(\d+)", version.stdout)
        if not version.returncode and match and tuple(map(int, match.groups())) < (0, 10):
            annotation("notice", "ShellCheck before 0.10 lacks BusyBox support; using dash dialect", relative)
            return "dash"
    return dialect


SCRUBBED_CONST_CODES = {2043, 2050, 2078, 2157, 2170, 2193, 2194, 2309}
GHA_PLACEHOLDER = "__lucash_gha_expr"


def in_scrubbed_clause(line_text, col, end_col, spans):
    boundaries = clause_boundaries(line_text)
    for start, end in spans:
        if col <= end and end_col >= start:
            return True
        gap_start, gap_end = (end, col) if end <= col else (end_col, start)
        if not any(gap_start <= pos < gap_end for pos in boundaries):
            return True
    return False


def clause_boundaries(line_text):
    boundaries = []
    quote = None
    escaped = False
    substitutions = []
    for index, ch in enumerate(line_text, start=1):
        if escaped:
            escaped = False
            continue
        if ch == "\\" and quote != "'":
            escaped = True
            continue
        if quote != "'" and ch == "$" and line_text[index:index + 1] == "(":
            boundaries.append(index)
            substitutions.append((quote, 0))
            quote = None
            continue
        if substitutions and quote is None and ch == "(":
            outer, depth = substitutions[-1]
            substitutions[-1] = (outer, depth + 1)
            continue
        if substitutions and quote is None and ch == ")":
            outer, depth = substitutions[-1]
            if depth <= 1:
                boundaries.append(index)
                substitutions.pop()
                quote = outer
            else:
                substitutions[-1] = (outer, depth - 1)
            continue
        if quote is None:
            if ch in ("'", '"'):
                quote = ch
            elif ch in (";", "&", "|", "]"):
                boundaries.append(index)
        elif ch == quote:
            quote = None
    return boundaries


def ignore_yaml_shellcheck(item, env_names, scrubbed_lines, scrubbed_spans=None, scrubbed_text=None):
    code = item["code"]
    if code in SCRUBBED_CONST_CODES:
        line_no = item["line"]
        if scrubbed_spans is not None:
            line_spans = scrubbed_spans.get(line_no)
            if line_spans:
                lines = scrubbed_text.split("\n") if scrubbed_text is not None else []
                line_text = lines[line_no - 1] if 1 <= line_no <= len(lines) else ""
                end_col = item.get("endColumn") or item["column"]
                if in_scrubbed_clause(line_text, item["column"], end_col, line_spans):
                    return True
        elif scrubbed_lines and line_no in scrubbed_lines:
            return True
    if code == 2154:
        match = re.match(r"^([A-Za-z_][A-Za-z0-9_]*) is referenced but not assigned\b", item["message"])
        if match and (match.group(1) == GHA_PLACEHOLDER or (env_names and match.group(1) in env_names)):
            return True
    return False


def parse_shellcheck(
    result,
    relative,
    line_map=None,
    column_offsets=None,
    env_names=None,
    scrubbed_lines=None,
    scrubbed_spans=None,
    scrubbed_text=None,
):
    blocking = False
    try:
        items = json.loads(result.stdout)["comments"]
        if not isinstance(items, list):
            raise ValueError("expected a list of findings")
        for item in items:
            if ignore_yaml_shellcheck(item, env_names, scrubbed_lines, scrubbed_spans, scrubbed_text):
                continue
            code = item["code"]
            if code == 1091:
                # Reporting a source we deliberately did not follow is a
                # coverage notice; tracked files are audited independently.
                kind = "notice"
            else:
                blocking = True
                kind = "error" if item["level"] == "error" else "warning"
            line = item["line"]
            column = item["column"]
            if line_map is not None:
                index = max(0, line - 1)
                line = line_map[index] if index < len(line_map) else (line_map[0] if line_map else 1)
                offset = column_offsets[index] if column_offsets and index < len(column_offsets) else None
                column = column + offset if offset is not None else None
            annotation(kind, f'SC{code}: {item["message"]}', relative, line, column)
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


def shellcheck_file(root, relative, dialect):
    selected = shellcheck_dialect(root, relative, dialect)
    result = command(
        ["shellcheck", "--norc", "--format=json1", f"--shell={selected}", "--", relative], root,
    )
    return parse_shellcheck(result, relative)


def shellcheck_yaml(root, binary, relative):
    extracted = command([binary, "--extract-yaml", "--", relative], root)
    if extracted.returncode:
        if extracted.stderr:
            annotation("error", extracted.stderr.strip(), relative)
        return True, 0
    try:
        scripts = json.loads(extracted.stdout)["scripts"]
        if not isinstance(scripts, list):
            raise ValueError("expected a list of embedded scripts")
    except (ValueError, TypeError, KeyError):
        annotation("error", "lsc --extract-yaml returned an invalid report", relative)
        return True, 0
    failed = False
    checked = 0
    for script in scripts:
        dialect = script["dialect"]
        line_map = script.get("line_map") or [1]
        column_offsets = script.get("column_offsets") or []
        if script.get("is_lucash") or dialect == "lucash":
            annotation(
                "notice",
                "ShellCheck skipped: Lucash-only dialect in embedded YAML script; lsc checked source",
                relative,
                line_map[0],
            )
            continue
        selected = shellcheck_dialect(root, relative, dialect)
        args = ["shellcheck", "--norc", "--format=json1", f"--shell={selected}"]
        if script.get("default_errexit"):
            args.append("--exclude=SC2164")
        args.append("-")
        result = command(args, root, input_text=script["scrubbed"])
        env_names = set(script.get("env_names") or [])
        scrubbed_lines = set(script.get("scrubbed_lines") or [])
        raw_spans = script.get("scrubbed_spans")
        scrubbed_spans = None
        if isinstance(raw_spans, list):
            scrubbed_spans = {}
            for span in raw_spans:
                if isinstance(span, list) and len(span) == 3:
                    scrubbed_spans.setdefault(span[0], []).append((span[1], span[2]))
        failed |= parse_shellcheck(
            result,
            relative,
            line_map,
            column_offsets,
            env_names,
            scrubbed_lines,
            scrubbed_spans,
            script["scrubbed"],
        )
        checked += 1
    return failed, checked


def audit_file(root, binary, relative, dialect, flags, verify, shellcheck):
    result = command([binary, *flags, "--", relative], root)
    failed = lsc_findings(result, relative, verify)
    if not shellcheck:
        return failed, 0
    if dialect == "yaml":
        sc_failed, checked = shellcheck_yaml(root, binary, relative)
        return sc_failed or failed, checked
    classified = command([binary, "--dialect", "--", relative], root)
    actual = classified.stdout.strip()
    if classified.returncode or actual not in ("bash", "lucash"):
        annotation("error", "lsc could not classify script for ShellCheck", relative)
        return True, 0
    if actual == "lucash" or dialect == "lucash":
        annotation("notice", "ShellCheck skipped: Lucash-only dialect; lsc checked source", relative)
        return failed, 0
    return shellcheck_file(root, relative, dialect) or failed, 1


def audit(root, binary, excludes, verify, shellcheck, level, scan_yaml=True):
    files = list(discover(root, excludes, scan_yaml=scan_yaml))
    flags = ["--ci", "--level", level]
    if verify:
        flags.append("--verify")
    failed = False
    shellchecked = 0
    processed = 0
    yaml_processed = 0
    shell_discovered = sum(1 for _, dialect in files if dialect != "yaml")
    for relative, dialect in files:
        if dialect is None:
            failed = True
            continue
        try:
            file_failed, checked = audit_file(root, binary, relative, dialect, flags, verify, shellcheck)
            failed |= file_failed
            shellchecked += checked
            if dialect == "yaml":
                yaml_processed += 1
            else:
                processed += 1
        except subprocess.TimeoutExpired:
            annotation("error", "Static checker timed out; continuing with remaining files", relative)
            failed = True
        except OSError as error:
            annotation("error", f"Static checker could not run: {error}", relative)
            failed = True
    if yaml_processed:
        print(
            f"Lucash checked {processed} tracked shell file(s) ({shell_discovered} discovered) "
            f"and {yaml_processed} YAML file(s); ShellCheck checked {shellchecked}."
        )
    else:
        print(f"Lucash checked {processed} tracked shell file(s) ({shell_discovered} discovered); ShellCheck checked {shellchecked}.")
    return int(failed)


def check_solver(root):
    result = command(["z3", "-in", "-smt2"], root, timeout=10, input_text="(check-sat)\n")
    if result.returncode or result.stdout.strip() != "sat":
        raise ValueError("Z3 verification requested but solver health check failed")


def boolean(name, default="false"):
    value = os.environ.get(name, default)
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
    scan_yaml = boolean("AUDIT_SCAN_YAML", "true")
    for requested, tool in [(verify, "z3"), (shellcheck, "shellcheck")]:
        if requested and not shutil.which(tool):
            raise ValueError(f"{tool} was requested but is not installed on PATH")
    if verify:
        check_solver(root)
    excludes = [line.strip() for line in os.environ.get("AUDIT_EXCLUDE", "").splitlines() if line.strip()]
    return audit(root, binary, excludes, verify, shellcheck, level, scan_yaml=scan_yaml)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, UnicodeError, subprocess.SubprocessError) as error:
        annotation("error", str(error))
        sys.exit(1)
