"""Runs coding tasks through Goose with a real model and writes one line for each run.

  python3 run.py --goose <program> --model-url http://127.0.0.1:8091/v1 --libs <folder> --public <polyglot-benchmark>
                 --arm bare,all --tasks java,kotlin,spring --out results.jsonl

Arms, each has what the one before it has:
  bare    Goose as it comes: all its default tools and prompts
  set     only its developer tools, a short prompt, no naming of sessions
  tools   our tools in place of its own
  check   and the compiler's errors after each edit
  all     and it may not stop while the project's tests fail
  look    and when they pass it is sent back once to compare the task with its code
A run that is in the file already is left out, so the script can be started again.
"""
import argparse
import json
import os
import shutil
import tempfile
import subprocess
import threading
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from acp import Agent
from home import environment, our_server
from tasks import java_public

HERE = Path(__file__).resolve().parent
OWN = HERE / "tasks" / "own"
ARMS = ["bare", "set", "tools", "check", "all", "look"]


class Counter:
    """Passes requests on to the model and counts what its side reports."""

    def __init__(self, target):
        self.calls, outer = [], self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *_):
                pass

            def _pass(self, body=None):
                request = urllib.request.Request(target.rstrip("/").removesuffix("/v1") + self.path, body, {"Content-Type": "application/json"})
                try:
                    answer = urllib.request.urlopen(request, timeout=1800)
                except urllib.error.HTTPError as error:
                    answer = error
                self.send_response(answer.status)
                self.send_header("Content-Type", answer.headers.get("Content-Type", "application/json"))
                self.send_header("Connection", "close")
                self.end_headers()
                for line in answer:
                    text = line.decode(errors="replace").removeprefix("data: ").strip()
                    if '"timings"' in text:
                        try:
                            outer.calls.append(json.loads(text)["timings"])
                        except (ValueError, KeyError):
                            pass
                    self.wfile.write(line)
                    self.wfile.flush()
                if answer.status >= 400:
                    outer.calls.append({"error": answer.status})
                self.close_connection = True

            def do_GET(self):
                self._pass()

            def do_POST(self):
                try:
                    self._pass(self.rfile.read(int(self.headers["Content-Length"])))
                except (BrokenPipeError, ConnectionResetError):
                    pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}/v1"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()


def lay_out(task, project, libs, public):
    """Puts the task into a fresh folder. Gives the words for the agent and a function that judges the result."""
    kind = task.split("-")[0]
    script = (HERE / "tasks" / f"test-{kind}.sh").read_text().replace('"$LIBS"', f'"{libs}"').replace("$LIBS", str(libs))
    kept = Path(tempfile.mkdtemp(prefix="hidden-"))
    if kind == "java":
        words, seen, every = java_public.make(public, task.removeprefix("java-"), project, kept)
        first = None
    else:
        if kind == "spring":
            shutil.copytree(OWN / "spring-base", project, dirs_exist_ok=True)
        shutil.copytree(OWN / task / "start", project, dirs_exist_ok=True)
        words = (OWN / task / "task.md").read_text()
        for tests in list(project.rglob("src/test")):
            shutil.copytree(tests, kept / tests.relative_to(project), dirs_exist_ok=True)
        shutil.copytree(OWN / task / "hidden", kept, dirs_exist_ok=True)
    (project / "test.sh").write_text(script)
    (project / "test.sh").chmod(0o755)
    words += "\n\nThe project is in the current folder. ./test.sh compiles it and runs its tests. More tests than you see will judge the result."

    def judge():
        copy = Path(tempfile.mkdtemp(prefix="judge-"))
        shutil.copytree(project, copy, dirs_exist_ok=True, ignore=shutil.ignore_patterns(".out", ".git", ".agents"))
        for tests in list(copy.rglob("src/test")):
            shutil.rmtree(tests)
        shutil.copytree(kept, copy, dirs_exist_ok=True)
        (copy / "test.sh").write_text(script)
        try:
            done = subprocess.run(["bash", "test.sh"], cwd=copy, capture_output=True, text=True, timeout=200)
            code, output = done.returncode, done.stdout
        except subprocess.TimeoutExpired:
            code, output = 1, "tests did not end"
        seen = subprocess.run(["bash", "test.sh"], cwd=project, capture_output=True, text=True, timeout=300).returncode
        shutil.rmtree(copy)
        return code == 0, seen == 0, output[-1500:]

    return words, judge


def one(options, arm, task, number):
    level = ARMS.index(arm)
    project, home = Path(tempfile.mkdtemp(prefix="task-")), Path(tempfile.mkdtemp(prefix="home-"))
    words, judge = lay_out(task, project, options.libs, options.public)
    counter = Counter(options.model_url)
    env = environment(home, counter.url, options.model, bare=arm == "bare", ours=level >= 2, gate=level >= 4, project=project,
                      GOOSE_MAX_TURNS=options.turns, GOOSE_CONTEXT_LIMIT=options.context,
                      **({"IDE_TEST": "./test.sh", "GOOSE_STOP_HOOK_BLOCK_CAP": 5} if level >= 4 else {}),
                      **({"IDE_LOOK": words} if arm == "look" else {}))
    env.pop("JAVA_TOOL_OPTIONS", None)
    layers = "tools,check" if level >= 3 else "tools"
    agent = Agent([options.goose, "acp"], env, project)
    agent.open(project, [our_server(project, layers, "./test.sh check")] if level >= 2 else [])
    started, end = time.time(), None
    turn = agent.send("session/prompt", {"sessionId": agent.session, "prompt": [{"type": "text", "text": words}]})
    memory = 0
    while time.time() - started < options.minutes * 60:
        try:
            reply = agent.wait(turn, 5)
            end = reply.get("result", {}).get("stopReason") or json.dumps(reply.get("error"))[:300]
            break
        except TimeoutError:
            try:
                rollup = Path(f"/proc/{agent.process.pid}/smaps_rollup").read_text()
                memory = max(memory, int(rollup.split("Pss:")[1].split()[0]) // 1024)
            except (OSError, IndexError):
                pass
    if end is None:
        end = "time"
        agent.notify("session/cancel", {"sessionId": agent.session})
        time.sleep(2)
    seconds = time.time() - started
    agent.close()
    counter.server.shutdown()
    solved, seen, output = judge()
    calls = [c for c in counter.calls if "prompt_n" in c]
    tools = [u for u in agent.updates if u.get("sessionUpdate") == "tool_call"]
    failed = [u for u in agent.updates if u.get("sessionUpdate") == "tool_call_update" and u.get("status") == "failed"]
    said = "".join(u["content"].get("text", "") for u in agent.updates if u.get("sessionUpdate") == "agent_message_chunk")
    line = {"arm": arm, "task": task, "run": number, "model": options.model, "solved": solved, "visible_pass": seen, "end": end,
            "seconds": round(seconds), "turns": len(calls), "tools": len(tools), "tools_failed": len(failed),
            "in_new": sum(c["prompt_n"] for c in calls), "in_cached": sum(c.get("cache_n", 0) for c in calls),
            "out": sum(c["predicted_n"] for c in calls), "largest": max((c["prompt_n"] + c.get("cache_n", 0) for c in calls), default=0),
            "goose_mb": memory, "model_errors": len(counter.calls) - len(calls), "last_words": said[-400:], "judge": "" if solved else output[-600:]}
    kept = Path(options.out).with_suffix("") / f"{options.model}-{arm}-{task}-{number}"
    kept.mkdir(parents=True, exist_ok=True)
    (kept / "talk.json").write_text(json.dumps(agent.updates, indent=1))
    shutil.copytree(project, kept / "project", dirs_exist_ok=True, ignore=shutil.ignore_patterns(".out", ".git"))
    with open(options.out, "a") as file:
        file.write(json.dumps(line) + "\n")
    print({k: line[k] for k in ("arm", "task", "run", "solved", "visible_pass", "end", "seconds", "turns", "in_new", "out")}, flush=True)
    shutil.rmtree(project, ignore_errors=True)
    shutil.rmtree(home, ignore_errors=True)


def main(whole=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--goose", required=True)
    parser.add_argument("--model-url", required=True)
    parser.add_argument("--model", default="local")
    parser.add_argument("--libs", required=True)
    parser.add_argument("--public", required=True)
    parser.add_argument("--arm", default="bare,all")
    parser.add_argument("--tasks", default="java,kotlin,spring", help="kinds or full names")
    parser.add_argument("--runs", type=int, default=1)
    parser.add_argument("--minutes", type=float, default=20)
    parser.add_argument("--turns", type=int, default=40)
    parser.add_argument("--context", type=int, default=32768)
    parser.add_argument("--out", default="results.jsonl")
    options = parser.parse_args()
    if whole:
        for number in range(1, options.runs + 1):
            for arm in options.arm.split(","):
                whole(options, arm, number)
        return
    every = [f"java-{n}" for n in java_public.chosen(options.public)] + sorted(
        p.name for p in OWN.iterdir() if (p / "task.md").exists())
    asked = options.tasks.split(",")
    tasks = [t for t in every if t in asked or t.split("-")[0] in asked] or asked
    done = set()
    if Path(options.out).exists():
        done = {(r["model"], r["arm"], r["task"], r["run"]) for r in map(json.loads, open(options.out))}
    for number in range(1, options.runs + 1):
        for task in tasks:
            for arm in options.arm.split(","):
                if (options.model, arm, task, number) not in done:
                    one(options, arm, task, number)


if __name__ == "__main__":
    main()
