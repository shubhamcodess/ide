"""One long talk: four tasks one after the other in the same session and the same Spring project, with a small window.

Shows whether the harness shortens the talk in time and still knows what it is doing afterwards. Same options as run.py.
"""
import json
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

import run
from acp import Agent
from home import environment, our_server

TASKS = ["spring-total", "spring-validation", "spring-reference-field", "spring-idempotency"]


def one(options, arm, number):
    level = run.ARMS.index(arm)
    project, home = Path(tempfile.mkdtemp(prefix="long-")), Path(tempfile.mkdtemp(prefix="home-"))
    shutil.copytree(run.OWN / "spring-base", project, dirs_exist_ok=True)
    script = (run.HERE / "tasks" / "test-spring.sh").read_text().replace('"$LIBS"', f'"{options.libs}"')
    (project / "test.sh").write_text(script)
    (project / "test.sh").chmod(0o755)
    counter = run.Counter(options.model_url)
    env = environment(home, counter.url, options.model, bare=arm == "bare", ours=level >= 2, gate=level >= 4, project=project,
                      GOOSE_MAX_TURNS=options.turns, GOOSE_CONTEXT_LIMIT=options.context,
                      **({"IDE_TEST": "./test.sh", "GOOSE_STOP_HOOK_BLOCK_CAP": 5} if level >= 4 else {}))
    env.pop("JAVA_TOOL_OPTIONS", None)
    agent = Agent([options.goose, "acp"], env, project)
    agent.open(project, [our_server(project, "tools,check" if level >= 3 else "tools", "./test.sh check")] if level >= 2 else [])
    parts, hidden = [], Path(tempfile.mkdtemp(prefix="hidden-"))
    for tests in project.rglob("src/test"):
        shutil.copytree(tests, hidden / tests.relative_to(project), dirs_exist_ok=True)
    for task in TASKS:
        for place in (project, hidden):
            shutil.copytree(run.OWN / task / "start", place, dirs_exist_ok=True)
        shutil.copytree(run.OWN / task / "hidden", hidden, dirs_exist_ok=True)
        words = (run.OWN / task / "task.md").read_text() + (
            "\n\nThe project is in the current folder. ./test.sh compiles it and runs its tests. More tests than you see will judge the result.")
        before, started = len(counter.calls), time.time()
        turn = agent.send("session/prompt", {"sessionId": agent.session, "prompt": [{"type": "text", "text": words}]})
        try:
            reply = agent.wait(turn, options.minutes * 60)
            end = reply.get("result", {}).get("stopReason") or json.dumps(reply.get("error"))[:200]
        except TimeoutError:
            end = "time"
            agent.notify("session/cancel", {"sessionId": agent.session})
            time.sleep(3)
        copy = Path(tempfile.mkdtemp(prefix="judge-"))
        shutil.copytree(project, copy, dirs_exist_ok=True, ignore=shutil.ignore_patterns(".out"))
        for tests in list(copy.rglob("src/test")):
            shutil.rmtree(tests)
        shutil.copytree(hidden, copy, dirs_exist_ok=True)
        output = subprocess.run(["bash", "test.sh"], cwd=copy, capture_output=True, text=True).stdout
        broken = sorted({l.strip().split(":")[1] for l in output.splitlines() if "MethodSource [className" in l} |
                        {l.split("className = '")[1].split("'")[0].split(".")[-1] for l in output.splitlines() if "className = '" in l})
        calls = [c for c in counter.calls[before:] if "prompt_n" in c]
        sizes = [c["prompt_n"] + c.get("cache_n", 0) for c in calls]
        parts.append({"task": task, "end": end, "seconds": round(time.time() - started), "all_tests_pass": "All tests pass." in output, "failing_classes": broken,
                      "compiles": "tests found" in output or "All tests pass." in output, "turns": len(calls), "in_new": sum(c["prompt_n"] for c in calls),
                      "out": sum(c["predicted_n"] for c in calls), "largest": max(sizes, default=0),
                      "shortened": sum(1 for a, b in zip(sizes, sizes[1:]) if b < a * 0.6), "errors": len(counter.calls) - before - len(calls)})
        print(arm, number, parts[-1], flush=True)
    kept = Path(options.out).with_suffix("") / f"long-{options.model}-{arm}-{number}"
    kept.mkdir(parents=True, exist_ok=True)
    (kept / "talk.json").write_text(json.dumps(agent.updates, indent=1))
    agent.close()
    with open(Path(options.out).with_name("long.jsonl"), "a") as file:
        file.write(json.dumps({"arm": arm, "run": number, "model": options.model, "window": options.context, "parts": parts}) + "\n")


if __name__ == "__main__":
    run.main(lambda options, arm, number: one(options, arm, number))
