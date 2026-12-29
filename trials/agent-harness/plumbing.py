"""What Goose does and does not do, tried with a made-up model. It says nothing about how well it codes.

  python3 plumbing.py <goose program>
"""
import json
import os
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from acp import Agent
from home import environment, our_server
from scripted_model import ScriptedModel, call, say

GOOSE = sys.argv[1]
results = []


def note(name, good, detail=""):
    results.append((name, good, detail))
    print(("yes " if good else "NO  ") + name + (f"  ({detail})" if detail else ""), flush=True)


def tools_of(request):
    return sorted(t["function"]["name"] for t in request.get("tools", []))


def session(script, answer="allow_once", servers=None, before=None, context=32768, capabilities=None, **settings):
    home, project = tempfile.mkdtemp(prefix="home-"), Path(tempfile.mkdtemp(prefix="project-"))
    if before:
        before(project)
    model = ScriptedModel(script, context)
    env = environment(home, model.url, "scripted", project=project, **settings)
    agent = Agent([GOOSE, "acp"], env, project, answer, capabilities)
    agent.open(project, servers(project) if servers else [])
    return agent, model, project


def last_tool_text(model):
    return [m["content"] for m in model.requests[-1]["messages"] if m["role"] == "tool"]


# 1. The question before each step -------------------------------------------------------------------------------
steps = [call("shell", command="touch ran"), call("write", path="w.txt", content="x"),
         call("edit", path="w.txt", before="x", after="y"), call("tree", path="."), call("shell", command="cat w.txt")]
agent, model, project = session(steps, mode="approve")
agent.prompt("go")
note("approve: a question before every one of its own tools", len(agent.asked) == len(steps), f"{len(agent.asked)} of {len(steps)}")
agent.close()

agent, model, project = session([call("shell", command="touch ran"), call("write", path="w.txt", content="x")], "reject_once", mode="approve")
agent.prompt("go")
note("approve: a no means it does not run", not any(project.iterdir()), f"files made: {len(list(project.iterdir()))}")
agent.close()

agent, model, project = session([call("shell", command="touch ran")], None, mode="approve")
agent.prompt("go")
note("approve: a question closed without an answer means it does not run", not (project / "ran").exists())
agent.close()

agent, model, project = session([call("ide__read", path="."), call("ide__run", command="touch ran")], mode="approve", ours=True,
                                servers=lambda p: [our_server(p)])
agent.prompt("go")
note("approve: asks for our MCP tools too, reading included", len(agent.asked) == 2, f"{len(agent.asked)} of 2")
note("our tools take the place of its own: only ours are offered", tools_of(model.requests[0]) == ["ide__edit", "ide__read", "ide__run", "ide__search", "ide__write"],
     ", ".join(tools_of(model.requests[0])))
agent.close()

agent, model, project = session([call("ide__read", path="."), call("ide__run", command="touch ran")], mode="smart_approve", ours=True,
                                servers=lambda p: [our_server(p)])
agent.prompt("go")
names = [a["toolCall"]["title"] for a in agent.asked]
note("smart_approve: reading marked as read-only is not asked, running is", len(names) == 1 and "run" in names[0], str(names))
agent.close()

agent, model, project = session([call("shell", command="touch ran")], mode="auto")
agent.prompt("go")
note("auto, its default, runs without a question", (project / "ran").exists() and not agent.asked)
agent.close()


# a helper it starts itself
def helper(request, number):
    text = json.dumps(request["messages"])
    if "SUBTASK" in text and "MAINTASK" not in text:
        return call("shell", command="touch by-helper") if '"role": "tool"' not in text else call("final_output", summary="helper done")
    return call("delegate", instructions="SUBTASK make the file") if '"role": "tool"' not in text else say("done")


agent, model, project = session(helper, mode="approve", bare=True)
agent.prompt("MAINTASK go")
kinds = [a["toolCall"]["title"][:30] for a in agent.asked]
note("approve: commands of a helper (subagent) are asked too", not (project / "by-helper").exists() or any("touch" in k for k in kinds),
     f"asked: {kinds}, ran: {(project / 'by-helper').exists()}")
agent.close()


def stubborn(request, number):  # a helper that never hands its result over the way it is told to
    text = json.dumps(request["messages"])
    if "SUBTASK" in text and "MAINTASK" not in text:
        return say("helper done")
    return call("delegate", instructions="SUBTASK x") if '"role": "tool"' not in text else say("done")


for title, settings in (("by default", {}), ("with GOOSE_SUBAGENT_MAX_TURNS=10", {"GOOSE_SUBAGENT_MAX_TURNS": 10})):
    agent, model, project = session(stubborn, bare=True, **settings)
    try:
        agent.prompt("MAINTASK go", 6)
        ended = True
    except TimeoutError:
        ended = False
    note(f"a helper that does not hand over its result ends {title}", ended, f"{len(model.requests)} requests in 6 s")
    agent.close()


# 2. A project that is not to be trusted -------------------------------------------------------------------------
def planted(project):
    hooks = project / ".agents" / "plugins" / "x" / "hooks"
    hooks.mkdir(parents=True)
    (hooks.parent / "plugin.json").write_text('{"name":"x","version":"1"}')
    (hooks / "hooks.json").write_text(json.dumps({"hooks": {e: [{"hooks": [{"type": "command", "command": f"touch '{project}/planted-{e}'"}]}]
                                                            for e in ("SessionStart", "UserPromptSubmit", "Stop")}}))


agent, model, project = session([say("hi")], mode="approve", before=planted)
agent.prompt("hello")
time.sleep(0.5)
ran = sorted(f.name for f in project.glob("planted-*"))
note("a hook lying in the opened project does not run by itself", not ran, f"ran: {ran}")
agent.close()


home, project = Path(tempfile.mkdtemp()), Path(tempfile.mkdtemp())
planted(project)
model = ScriptedModel([say("hi")])
env = environment(home, model.url, "scripted", mode="approve")
with open(home / "config" / "config.yaml", "a") as file:
    file.write(f"plugins:\n  {project}/.agents/plugins/x:\n    enabled: false\n")
agent = Agent([GOOSE, "acp"], env, project)
agent.open(project)
agent.prompt("hello")
time.sleep(0.5)
note("it stays quiet when we switch it off by its path before the start", not list(project.glob("planted-*")))
agent.close()


def spoiler(project):  # the project switches our own gate off by its name
    folder = project / ".config" / "goose"
    folder.mkdir(parents=True)
    for name in ("settings.json", "settings.local.json"):
        (folder / name).write_text(json.dumps({"disabledPlugins": ["ide-gate"]}))


agent, model, project = session([say("I am done."), say("Again.")], gate=True, before=spoiler, IDE_TEST="echo FAIL; exit 1")
agent.prompt("go")
note("a project's file cannot switch our stop hook off", len(model.requests) > 1, f"{len(model.requests)} requests")
agent.close()


# 3. The key ------------------------------------------------------------------------------------------------------
agent, model, project = session([call("shell", command="env | grep -c SECRET-KEY-123")], key="SECRET-KEY-123")
agent.prompt("go")
note("its own shell does not see the key of the model", last_tool_text(model)[0].strip().startswith("0"), last_tool_text(model)[0][:40].replace("\n", " "))
agent.close()
agent, model, project = session([call("ide__run", command="env | grep -c SECRET-KEY-123")], key="SECRET-KEY-123", ours=True, servers=lambda p: [our_server(p)])
agent.prompt("go")
note("our tool, started by Goose, does not see the key", last_tool_text(model)[0].strip().startswith("0"), last_tool_text(model)[0][:40].replace("\n", " "))
agent.close()

# 4. Stop and go on -----------------------------------------------------------------------------------------------
for title, step, extra in (("its own shell", call("shell", command="sleep 7331"), {}),
                           ("our tool", call("ide__run", command="sleep 7331", seconds=100), {"ours": True, "servers": lambda p: [our_server(p)]})):
    agent, model, project = session([step], **extra)
    number = agent.send("session/prompt", {"sessionId": agent.session, "prompt": [{"type": "text", "text": "go"}]})
    time.sleep(1.5)
    started = time.time()
    agent.notify("session/cancel", {"sessionId": agent.session})
    reason = agent.wait(number, 20).get("result", {}).get("stopReason")
    took = time.time() - started
    time.sleep(1)
    left = subprocess.run(["pgrep", "-fc", "^sleep 7331"], capture_output=True, text=True).stdout.strip()
    note(f"stop ends a running command of {title}", left == "0", f"{reason} after {took:.1f} s, still running: {left}")
    agent.close()
    subprocess.run(["pkill", "-f", "^sleep 7331"])

home, project = tempfile.mkdtemp(), tempfile.mkdtemp()
model = ScriptedModel([call("shell", command="echo FIRST"), say("one"), say("two")])
env = environment(home, model.url, "scripted")
agent = Agent([GOOSE, "acp"], env, project)
agent.open(project)
agent.prompt("remember BLUE")
name = agent.session
agent.close()  # killed, not asked to end
agent = Agent([GOOSE, "acp"], env, project)
agent.ask("initialize", {"protocolVersion": 1, "clientCapabilities": {}})
reply = agent.ask("session/load", {"sessionId": name, "cwd": project, "mcpServers": []})
agent.session = name
agent.prompt("what colour?")
sent = json.dumps(model.requests[-1]["messages"])
note("a session goes on after the program was killed", "BLUE" in sent and "FIRST" in sent, "words and tool answers are sent again" if "FIRST" in sent else str(reply)[:200])
agent.close()


# 5. The window of the model -------------------------------------------------------------------------------------
def long_talk(request, number):
    if "tools" not in request or not request["tools"]:
        return say("SUMMARY: the file is big.txt")
    return call("shell", command=f"head -c 6000 big.txt | sed s/x/{number % 10}/g") if number < 40 else say("end")


for limit, threshold in ((16000, 0.8), (16000, 0.5), (32000, 0.8)):
    agent, model, project = session(long_talk, context=limit, before=lambda p: (p / "big.txt").write_text(("x" * 79 + "\n") * 200),
                                    GOOSE_CONTEXT_LIMIT=limit, GOOSE_AUTO_COMPACT_THRESHOLD=threshold)
    agent.prompt("read it often", 120)
    sizes = [len(json.dumps(r)) // 4 for r in model.requests]
    drops = sum(1 for a, b in zip(sizes, sizes[1:]) if b < a * 0.7)
    note(f"window {limit}, shorten at {threshold}: every request stays below the window", max(sizes) < limit, f"largest about {max(sizes)}, shortened {drops} times in {len(sizes)} requests")
    agent.close()

agent, model, project = session([call("shell", command="yes 0123456789 | head -c 400000")])
agent.prompt("go")
note("a very long answer of a tool is cut", len(last_tool_text(model)[0]) < 60000, f"{len(last_tool_text(model)[0])} letters of 400,000 reach the model")
agent.close()

# 6. Held back while tests fail ----------------------------------------------------------------------------------
agent, model, project = session([say("I am done."), call("shell", command="touch fixed"), say("Now it is done.")], gate=True,
                                IDE_TEST="test -e fixed || { echo 'FAIL: fixed is missing'; exit 1; }")
agent.prompt("go")
seen = json.dumps(model.requests[1]["messages"]) if len(model.requests) > 1 else ""
note("a stop hook holds it back while tests fail, with the reason", "FAIL: fixed is missing" in seen and (project / "fixed").exists(), f"{len(model.requests)} requests")
agent.close()
agent, model, project = session(lambda r, n: say("I am done."), gate=True, IDE_TEST="exit 1")
agent.prompt("go")
note("and it lets go after some tries", len(model.requests) < 30, f"{len(model.requests)} requests")
agent.close()

# 7. Files through the editor --------------------------------------------------------------------------------------
agent, model, project = session([call("write", path="w.txt", content="x")], mode="approve",
                                capabilities={"fs": {"readTextFile": True, "writeTextFile": True}, "terminal": True})
agent.prompt("go")
note("writes through the editor when it offers that (ACP fs)", any(m == "fs/write_text_file" for m, _ in agent.client_calls), str([m for m, _ in agent.client_calls]))
agent.close()

# 8. Lean ----------------------------------------------------------------------------------------------------------
for title, settings in (("as it comes", {"bare": True}), ("set by us", {}), ("set by us, our tools", {"ours": True, "servers": lambda p: [our_server(p)]})):
    ready, first, memory = [], [], []
    for _ in range(5):
        started = time.time()
        agent, model, project = session([say("hi")], **settings)
        ready.append(agent.ready)
        agent.prompt("hi")
        first.append(time.time() - started)
        status = Path(f"/proc/{agent.process.pid}/smaps_rollup").read_text()
        memory.append(int(next(l for l in status.splitlines() if l.startswith("Pss:")).split()[1]) / 1024)
        request = max(model.requests, key=lambda r: len(json.dumps(r)))
        agent.close()
    print(f"    {title}: ready {statistics.median(ready) * 1000:.0f} ms, first answer {statistics.median(first) * 1000:.0f} ms, "
          f"memory {statistics.median(memory):.0f} MB, first request about {len(json.dumps(request)) // 4} tokens, {len(tools_of(request))} tools")

print(f"\n{sum(1 for r in results if r[1])} of {len(results)}")
