"""Shows that the judge can say yes: a made-up model that copies our own solution, through every arm. try_solved.py <work folder of trial.py>"""
import json
import sys
from pathlib import Path

import box
import long
import run
from scripted_model import ScriptedModel, call, say

W = Path(sys.argv[1]).resolve()
OWN = Path(__file__).resolve().parent / "tasks" / "own"
box.OPEN = True
java = next((W / "programs" / "jdk").iterdir().__iter__()) if False else next(p for p in (W / "programs" / "jdk").iterdir() if p.is_dir())
CLEAN = "cp -r {0}/{1}/reference/. . 2>/dev/null; python3 {0}/../spring_reference.py {1} . 2>&1; ./test.sh"


def script(request, number):
    asked = [m for m in request["messages"] if m["role"] == "user"]
    words = json.dumps(asked[-1])
    since = len(request["messages"]) - 1 - max(i for i, m in enumerate(request["messages"]) if m["role"] == "user" and "The project is in the current folder" in json.dumps(m))
    if since or not request.get("tools"):
        return say("Done.")
    task = next((t for t in every if (OWN / t / "task.md").read_text().strip()[:60] in json.loads(words)["content"]), None)
    command = CLEAN.format(OWN, task)
    names = {t["function"]["name"] for t in request["tools"]}
    return call("ide__run", command=command, seconds=120) if "ide__run" in names else call("shell", command=command)


every = sorted(p.name for p in OWN.iterdir() if (p / "task.md").exists())
model = ScriptedModel(script)
setting = run.Setting(W / "programs/goose/goose", model.url, "copy", W / "lib", java, W, 5)
for arm, task in (("bare", "kotlin-paging"), ("set", "kotlin-retry"), ("tools", "spring-total"), ("check", "spring-paging-bug"), ("all", "spring-idempotency"), ("look", "kotlin-dedupe")):
    line = run.one(setting, arm, task, 9)
    print(arm, task, "solved" if line["solved"] else "NOT SOLVED " + line["judge"][-400:], line["visible_pass"], line["turns"], line["end"], line["goose_mb"])
