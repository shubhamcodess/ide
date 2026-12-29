"""Our own tools for the agent, as an MCP server over stdio. Stands in for the tools of the IDE.

What differs from the harness's own tools, each switched by LAYERS in the environment:
  tools   answers are cut to about 2,000 tokens, commands have a time limit, `edit` says what is
          there when a text does not fit, `write` refuses to replace a long file, `search` finds
          definitions first
  check   after each edit the compiler's errors for the project come back with the answer
"""
import difflib
import json
import os
import re
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(os.environ.get("PROJECT", os.getcwd())).resolve()
LAYERS = set(os.environ.get("LAYERS", "tools").split(","))
LIMIT = 8000  # letters, about 2,000 tokens
CODE = {".java", ".kt", ".kts", ".xml", ".yml", ".yaml", ".properties", ".sql", ".md", ".gradle", ".sh", ".json"}
SKIP = {".git", "build", "out", "target", "node_modules", ".gradle", ".idea"}


RUNNING = {}  # id of a call -> the process it started, so that a stop reaches it
CALL = threading.local()
OUT = threading.Lock()


class Refused(Exception):
    pass


def inside(path):
    full = (ROOT / path).resolve()
    if full != ROOT and ROOT not in full.parents:
        raise Refused(f"{path} is outside of the project.")
    return full


def cut(text, limit=LIMIT):
    if len(text) <= limit:
        return text
    head, tail = text[: limit // 3], text[-(limit * 2 // 3):]
    return f"{head}\n... {len(text) - limit} letters left out, narrow the question to see them ...\n{tail}"


def files():
    for folder, names, found in os.walk(ROOT):
        names[:] = sorted(n for n in names if n not in SKIP)
        for name in sorted(found):
            yield Path(folder) / name


def numbered(lines, first):
    return "\n".join(f"{first + i}: {line}" for i, line in enumerate(lines))


def read(path, start=1, end=None):
    full = inside(path)
    if full.is_dir():
        return "\n".join(str(f.relative_to(ROOT)) for f in files() if full in f.parents) or "(empty)"
    if not full.exists():
        near = difflib.get_close_matches(full.name, [f.name for f in files()], 3, 0.5)
        raise Refused(f"No file {path}." + (f" There are: {', '.join(str(f.relative_to(ROOT)) for f in files() if f.name in near)}" if near else ""))
    lines = full.read_text(errors="replace").splitlines()
    start = max(1, int(start))
    end = min(len(lines), int(end) if end else len(lines))
    return cut(numbered(lines[start - 1:end], start)) or "(empty)"


def search(text):
    try:
        wanted = re.compile(text)
    except re.error:
        wanted = re.compile(re.escape(text))
    defines = re.compile(r"\b(class|interface|enum|record|object|fun|void|static|public|private|protected)\b[^;=]*\b(?:" + wanted.pattern + r")\b")
    first, rest = [], []
    for file in files():
        name = str(file.relative_to(ROOT))
        if wanted.search(name):
            first.append(name)
        if file.suffix in CODE and file.stat().st_size < 400_000:
            for number, line in enumerate(file.read_text(errors="replace").splitlines(), 1):
                if wanted.search(line):
                    (first if defines.search(line) else rest).append(f"{name}:{number}: {line.strip()[:160]}")
    found = first + rest
    more = f"\n... {len(found) - 60} more, use a narrower text" if len(found) > 60 else ""
    return "\n".join(found[:60]) + more or "Nothing found."


def group_run(command, seconds):
    started = time.time()
    process = subprocess.Popen(["bash", "-c", command], cwd=ROOT, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                               stderr=subprocess.STDOUT, text=True, errors="replace", start_new_session=True)
    RUNNING[getattr(CALL, "id", None)] = process
    try:
        output, _ = process.communicate(timeout=seconds)
        return process.returncode, output, time.time() - started
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)
        output, _ = process.communicate()
        return None, output, time.time() - started


def run(command, seconds=60):
    seconds = min(int(seconds), 180)
    code, output, _ = group_run(command, seconds)
    end = f"[stopped after {seconds} s]" if code is None else f"[exit {code}]"
    return f"{cut(output.strip())}\n{end}".strip()


def check():
    """Errors of the compiler, when the project says how (IDE_CHECK)."""
    command = os.environ.get("IDE_CHECK")
    if "check" not in LAYERS or not command:
        return ""
    code, output, _ = group_run(command, 60)
    if code == 0:
        return "\nThe project compiles."
    return "\nThe project does NOT compile now:\n" + cut(output.strip(), 3000)


def loose(line):
    return re.sub(r"\s+", " ", re.sub(r"^\s*\d+: ", "", line)).strip()


def edit(path, old, new):
    full = inside(path)
    if not full.exists():
        raise Refused(f"No file {path}.")
    text = full.read_text()
    if old == new:
        raise Refused("old and new are the same, nothing to change.")
    if old and text.count(old) == 1:
        full.write_text(text.replace(old, new))
        return f"Changed {path}." + check()
    if old and text.count(old) > 1:
        raise Refused(f"old is there {text.count(old)} times. Give more lines around it so that it fits once.")
    lines, wanted = text.splitlines(), [loose(l) for l in old.strip("\n").splitlines()]
    if not any(wanted):
        raise Refused("old is empty. Give the text to replace.")
    plain = [loose(l) for l in lines]
    fits = [i for i in range(len(lines) - len(wanted) + 1) if plain[i:i + len(wanted)] == wanted]
    if len(fits) == 1:  # the same words with other spaces: keep the file's own indentation
        at = fits[0]
        fresh = [re.sub(r"^\s*\d+: ", "", l) if re.match(r"^\s*\d+: ", l) else l for l in new.strip("\n").splitlines()]
        have = len(lines[at]) - len(lines[at].lstrip())
        gave = len(fresh[0]) - len(fresh[0].lstrip()) if fresh else 0
        shift = have - gave
        fresh = [(" " * shift + l if shift > 0 else l[min(-shift, len(l) - len(l.lstrip())):]) if l.strip() else "" for l in fresh]
        lines[at:at + len(wanted)] = fresh
        full.write_text("\n".join(lines) + "\n")
        return f"Changed {path} (spaces differed, the rest was the same)." + check()
    best = max(range(len(lines)), default=0, key=lambda i: difflib.SequenceMatcher(None, plain[i], wanted[0]).ratio())
    first = max(0, best - 3)
    raise Refused(f"old is not in {path}. The nearest place is:\n{numbered(lines[first:best + len(wanted) + 3], first + 1)}")


def write(path, content):
    full = inside(path)
    if full.exists() and len(full.read_text(errors="replace").splitlines()) > 150:
        raise Refused(f"{path} is long. Change it with edit.")
    full.parent.mkdir(parents=True, exist_ok=True)
    full.write_text(content if content.endswith("\n") else content + "\n")
    return f"Wrote {path}." + check()


def schema(needed, **fields):
    kinds = {k: {"type": t, "description": d} for k, (t, d) in fields.items()}
    return {"type": "object", "properties": kinds, "required": needed}


TOOLS = {
    "read": (read, "Read a file with line numbers, or list a folder.", True, schema(["path"],
        path=("string", "Path in the project"), start=("integer", "First line"), end=("integer", "Last line"))),
    "search": (search, "Find files, definitions and uses by a text or regular expression.", True, schema(["text"],
        text=("string", "Text or regular expression"))),
    "edit": (edit, "Replace one piece of a file.", False, schema(["path", "old", "new"],
        path=("string", "Path in the project"), old=("string", "The text there now, whole lines, without line numbers"), new=("string", "The text to put there"))),
    "write": (write, "Write a new or short file.", False, schema(["path", "content"],
        path=("string", "Path in the project"), content=("string", "The whole file"))),
    "run": (run, "Run a shell command in the project folder.", False, schema(["command"],
        command=("string", "The command"), seconds=("integer", "Time limit, 60 when left out"))),
}


def answer(method, params):
    if method == "initialize":
        return {"protocolVersion": params.get("protocolVersion", "2025-06-18"), "capabilities": {"tools": {}},
                "serverInfo": {"name": "ide", "version": "0"}}
    if method == "tools/list":
        return {"tools": [{"name": n, "description": d, "inputSchema": s, "annotations": {"readOnlyHint": r}}
                          for n, (_, d, r, s) in TOOLS.items()]}
    if method == "tools/call":
        name, arguments = params["name"], params.get("arguments") or {}
        try:
            text, wrong = TOOLS[name][0](**arguments), False
        except Refused as reason:
            text, wrong = str(reason), True
        except (TypeError, ValueError, OSError, KeyError) as reason:
            text, wrong = f"{type(reason).__name__}: {reason}", True
        return {"content": [{"type": "text", "text": text}], "isError": wrong}
    if method == "ping":
        return {}
    return None


def serve(body):
    CALL.id = body["id"]
    result = answer(body["method"], body.get("params") or {})
    RUNNING.pop(body["id"], None)
    reply = {"result": result} if result is not None else {"error": {"code": -32601, "message": "not here"}}
    with OUT:
        print(json.dumps({"jsonrpc": "2.0", "id": body["id"], **reply}), flush=True)


def main():
    for line in sys.stdin:
        body = json.loads(line)
        if "id" in body:
            threading.Thread(target=serve, args=(body,), daemon=True).start()
        elif body.get("method") == "notifications/cancelled":
            process = RUNNING.get(body.get("params", {}).get("requestId"))
            if process:
                os.killpg(process.pid, signal.SIGKILL)


if __name__ == "__main__":
    main()
