"""One long talk: four tasks one after the other in the same session and the same Spring project, with a small window.

Shows whether the harness shortens the talk in time and still knows what it is doing afterwards.
"""
import json
import shutil
from pathlib import Path

import box
import run

TASKS = ["spring-total", "spring-validation", "spring-reference-field", "spring-idempotency"]
WINDOW = 16384


def one(setting, arm, number, talks=None):
    place = setting.fresh("{}-long-{}-{}".format(setting.model, arm, number))
    project, hidden, script = place / "project", place / "hidden", setting.script("spring")
    run.copy_into(run.OWN / "spring-base", project)
    (project / "test.sh").write_text(script)
    (project / "test.sh").chmod(0o755)
    for tests in list(project.rglob("src/test")):
        run.copy_into(tests, hidden / tests.relative_to(project))
    counter, agent, parts = run.Counter(setting.model_url), None, []
    whole = setting.context
    setting.context = WINDOW
    try:
        agent = setting.start(arm, place, counter)
        for task in TASKS:
            for target in (project, hidden):
                run.copy_into(run.OWN / task / "start", target)
            run.copy_into(run.OWN / task / "hidden", hidden)
            before = len(counter.calls)
            words = (run.OWN / task / "task.md").read_text() + run.ASK
            turn = agent.send("session/prompt", {"sessionId": agent.session, "prompt": [{"type": "text", "text": words}]})
            end, seconds, _ = run.follow(agent, turn, setting.minutes, counter)
            good, output = run.judge(setting, place, script)
            broken = sorted({l.split("className = '")[1].split("'")[0].split(".")[-1] for l in output.splitlines() if "className = '" in l})
            part = {"task": task, "end": end, "seconds": round(seconds), "all_tests_pass": good, "failing_classes": broken,
                    "compiles": "tests found" in output or good}
            part.update(run.numbers(counter.calls[before:]))
            parts.append(part)
            if end not in ("end_turn", "time", "max_turn_requests"):
                break
    finally:
        setting.context = whole
        if agent:
            box.end(agent.process)
        counter.close()
    if talks:
        kept = Path(talks) / "{}-long-{}-{}".format(setting.model, arm, number)
        kept.mkdir(parents=True, exist_ok=True)
        (kept / "talk.json").write_text(json.dumps(agent.updates, indent=1))
    shutil.rmtree(str(place), ignore_errors=True)
    return {"kind": "long", "arm": arm, "run": number, "model": setting.model, "window": WINDOW, "parts": parts}
