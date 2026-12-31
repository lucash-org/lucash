"""Escape untrusted diagnostic data and retain locations in the log."""

import re


def escape(value, property_value=False):
    text = str(value).encode("utf-8", "backslashreplace").decode("utf-8")
    text = text.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
    if property_value:
        text = text.replace(":", "%3A").replace(",", "%2C")
    return text


def annotation(kind, message, path=None, line=None, column=None):
    props = {}
    if path is not None:
        props["file"] = path
        location = str(path)
        if line is not None:
            location += f":{line}"
        if column is not None:
            location += f":{column}"
        message = f"{location}: {message}"
    if line is not None:
        props["line"] = line
    if column is not None:
        props["col"] = column
    prefix = ",".join(f"{key}={escape(value, True)}" for key, value in props.items())
    print(f"::{kind}{' ' + prefix if prefix else ''}::{escape(message)}")


def verification_failed(message, verify):
    if not verify:
        return False
    # Verification messages can name imported files. Match the diagnostic
    # payload, not a path that happens to contain the word "inconclusive".
    for line in message.splitlines():
        payload = re.split(r": (?:error|note): ", line, maxsplit=1)[-1]
        if "z3 not found or unavailable" in payload or "inconclusive" in payload:
            return True
    return False


def lsc_findings(result, relative, verify):
    failed = bool(result.returncode)
    emitted_error = False
    prefix = relative + ":"
    # An exact filename can itself contain line breaks. Keep the full prefix
    # intact and treat the remaining text as data, never as workflow commands.
    chunks = re.split(r"(?m)^(?=" + re.escape(prefix) + r")", result.stdout)
    pattern = re.compile(r"(?:(\d+):(\d+): )?(error|note): (.*)", re.DOTALL)
    for chunk in filter(None, chunks):
        if chunk.startswith(prefix):
            match = pattern.fullmatch(chunk[len(prefix):].strip())
            if match:
                row, column, kind, message = match.groups()
                if verification_failed(message, verify):
                    failed = True
                    kind = "error"
                emitted_error |= kind == "error"
                failed |= kind == "error"
                annotation("error" if kind == "error" else "notice", message, relative, row, column)
                continue
        blocked = verification_failed(chunk, verify)
        failed |= blocked
        emitted_error |= blocked
        annotation("error" if blocked else "notice", chunk.rstrip("\n"), relative)
    if result.stderr:
        blocked = bool(result.returncode) or verification_failed(result.stderr, verify)
        failed |= blocked
        emitted_error |= blocked
        annotation("error" if blocked else "notice", result.stderr.strip(), relative)
    if failed and not emitted_error:
        annotation("error", f"lsc exited with status {result.returncode}", relative)
    return failed
