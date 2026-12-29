"""One task with Goose and a real model: lay it out, let it work, judge it, write a line.

The arms, each has what the one before it has:
  bare    Goose as it comes: all its default tools and prompts
  set     only its developer tools, a short prompt, no naming of sessions
  tools   our tools in place of its own
  check   and the compiler's errors after each edit
  all     and it may not stop while the project's tests fail
  look    and when they pass it is sent back once to compare the task with its code
"""
import json
import os
import shutil
import subprocess
import threading
import time
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import box
from acp import Agent
from home import environment, our_server
from tasks import java_public

HERE = Path(__file__).resolve().parent
OWN = HERE / "tasks" / "own"
ARMS = ["bare", "set", "tools", "check", "all", "look"]
ASK = "\n\nThe project is in the current folder. ./test.sh compiles it and runs its tests. More tests than you see will judge the result."


class Disturbed(Exception):
    """The run says nothing about the harness: the computer slept or the model's server was gone. It is done again."""


def every():
    """One of each kind in turn, so that a round that is cut short still has all kinds."""
    own = sorted(p.name for p in OWN.iterdir() if (p / "task.md").exists())
    kinds = [[t for t in own if t.startswith("kotlin")], [t for t in own if t.startswith("spring")], ["java-" + n for n in java_public.CHOSEN]]
    return [k[i] for i in range(max(map(len, kinds))) for k in kinds if i < len(k)]


class Counter:
    """Passes requests on to the model and counts what its side reports."""

    def __init__(self, target):
        self.calls, self.lost, outer = [], 0, self
        target = target.rstrip("/")
        target = target[:-3] if target.endswith("/v1") else target

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *_):
                pass

            def _pass(self, body=None):
                request = urllib.request.Request(target + self.path, body, {"Content-Type": "application/json"})
                try:
                    answer = urllib.request.urlopen(request, timeout=1800)
                except urllib.error.HTTPError as error:
                    answer = error
                except (urllib.error.URLError, OSError):
                    outer.lost += 1
                    self.send_error(503)
                    return
                self.send_response(answer.status if hasattr(answer, "status") else answer.code)
                self.send_header("Content-Type", answer.headers.get("Content-Type", "application/json"))
                self.send_header("Connection", "close")
                self.end_headers()
                try:
                    for line in answer:
                        text = line.decode(errors="replace").strip()
                        text = text[6:] if text.startswith("data: ") else text
                        if '"timings"' in text:
                            try:
                                outer.calls.append(json.loads(text)["timings"])
                            except (ValueError, KeyError):
                                pass
                        self.wfile.write(line)
                        self.wfile.flush()
                except (BrokenPipeError, ConnectionResetError):
                    pass
                if getattr(answer, "code", 200) >= 400:
                    outer.calls.append({"error": answer.code})
                self.close_connection = True

            def do_GET(self):
                self._pass()

            def do_POST(self):
                self._pass(self.rfile.read(int(self.headers["Content-Length"])))

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.port = self.server.server_port
        # "localhost", not the number, is what the sandbox knows
        self.url = "http://127.0.0.1:{}/v1".format(self.port)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()


class Setting:
    """Where things are: programs, libraries, a folder for the runs."""

    def __init__(self, goose, model_url, model, libs, java, work, minutes=10, turns=40, context=32768):
        self.goose, self.model_url, self.model = Path(goose), model_url, model
        self.libs, self.java, self.work = Path(libs), java and Path(java), Path(box.real(work))
        self.minutes, self.turns, self.context = minutes, turns, context

    def tools(self):
        return [self.goose.parent, self.libs] + ([self.java] if self.java else [])

    def fresh(self, name):
        """An empty folder for one run. What an interrupted run left is thrown away."""
        place = self.work / "running" / name
        shutil.rmtree(str(place), ignore_errors=True)
        for part in ("project", "home", "hidden", "judge"):
            (place / part).mkdir(parents=True)
        return place

    def script(self, kind):
        text = (HERE / "tasks" / "test-{}.sh".format(kind)).read_text()
        return text.replace('"$LIBS"', '"{}"'.format(self.libs)).replace("$LIBS", str(self.libs))

    def start(self, arm, place, counter, **more):
        """Goose for this arm, in the sandbox, with an open session in the project."""
        level, project, home = ARMS.index(arm), place / "project", place / "home"
        if level >= 4:
            more.update(IDE_TEST="./test.sh", GOOSE_STOP_HOOK_BLOCK_CAP=5)
        env = environment(home, counter.url, self.model, bare=arm == "bare", ours=level >= 2, gate=level >= 4, project=project, java=self.java,
                          GOOSE_MAX_TURNS=self.turns, GOOSE_CONTEXT_LIMIT=self.context, **more)
        agent = Agent(box.wrap([self.goose, "acp"], [project, home], self.tools(), counter.port), env, str(project))
        try:
            agent.open(project, [our_server(project, "tools,check" if level >= 3 else "tools", "./test.sh check")] if level >= 2 else [])
        except BaseException:
            box.end(agent.process)
            raise
        return agent

    def test(self, folder, home):
        """Runs test.sh of a folder, in the sandbox as well: it runs what the model wrote."""
        env = {"PATH": os.pathsep.join(([str(self.java / "bin")] if self.java else []) + ["/usr/bin", "/bin", "/usr/sbin", "/sbin"]),
               "HOME": str(home), "TMPDIR": str(home), "LANG": "en_US.UTF-8"}
        process = subprocess.Popen(box.wrap(["/bin/bash", "test.sh"], [folder, home], self.tools()), cwd=str(folder), env=env, text=True,
                                   errors="replace", stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        try:
            output, _ = process.communicate(timeout=240)
            return process.returncode == 0, output
        except subprocess.TimeoutExpired:
            box.end(process)
            return False, "the tests did not end"
        except BaseException:
            box.end(process)
            raise


def copy_into(source, target, **options):
    shutil.copytree(str(source), str(target), dirs_exist_ok=True, **options)


def judge(setting, place, script):
    """The whole tests against the code as the agent left it. Tests it may have changed do not count."""
    copy = place / "judge"
    shutil.rmtree(str(copy), ignore_errors=True)
    copy_into(place / "project", copy, ignore=shutil.ignore_patterns(".out", ".git", ".agents"), symlinks=True)
    for tests in list(copy.rglob("src/test")):
        shutil.rmtree(str(tests))
    copy_into(place / "hidden", copy)
    (copy / "test.sh").write_text(script)
    return setting.test(copy, place / "home")


def lay_out(setting, task, place):
    project, hidden, kind = place / "project", place / "hidden", task.split("-")[0]
    script = setting.script(kind)
    if kind == "java":
        words, _, _ = java_public.make(task[len("java-"):], project, hidden)
    else:
        if kind == "spring":
            copy_into(OWN / "spring-base", project)
        copy_into(OWN / task / "start", project)
        words = (OWN / task / "task.md").read_text()
        for tests in list(project.rglob("src/test")):
            copy_into(tests, hidden / tests.relative_to(project))
        copy_into(OWN / task / "hidden", hidden)
    (project / "test.sh").write_text(script)
    (project / "test.sh").chmod(0o755)
    return words + ASK, script


def follow(agent, turn, minutes, counter):
    """Waits for the end of a turn. Gives how it ended, the seconds and the most memory Goose took."""
    began, wall, memory, end = time.monotonic(), time.time(), 0, None
    while time.monotonic() - began < minutes * 60:
        try:
            reply = agent.wait(turn, 5)
            end = reply.get("result", {}).get("stopReason") or json.dumps(reply.get("error"))[:300]
            break
        except TimeoutError:
            size = subprocess.run(["ps", "-o", "rss=", "-p", str(agent.process.pid)], capture_output=True, text=True).stdout.strip()
            memory = max(memory, int(size or 0) // 1024)
            if agent.process.poll() is not None:
                end = "goose ended by itself"
                break
        now = time.time()
        if now - wall > 90:
            raise Disturbed("the computer slept for {:.0f} minutes".format((now - wall) / 60))
        wall = now
        if counter.lost:
            raise Disturbed("the model's server did not answer")
    seconds = time.monotonic() - began
    if end is None:
        end = "time"
        agent.notify("session/cancel", {"sessionId": agent.session})
        time.sleep(2)
    if counter.lost:
        raise Disturbed("the model's server did not answer")
    return end, seconds, memory


def numbers(calls):
    good = [c for c in calls if "prompt_n" in c]
    sizes = [c["prompt_n"] + c.get("cache_n", 0) for c in good]
    return {"turns": len(good), "in_new": sum(c["prompt_n"] for c in good), "in_cached": sum(c.get("cache_n", 0) for c in good),
            "out": sum(c["predicted_n"] for c in good), "largest": max(sizes) if sizes else 0,
            "shortened": sum(1 for a, b in zip(sizes, sizes[1:]) if b < a * 0.6),
            "read_ms": round(sum(c["prompt_ms"] for c in good)), "write_ms": round(sum(c["predicted_ms"] for c in good)),
            "model_errors": len(calls) - len(good)}


def one(setting, arm, task, number, talks=None):
    """One run. Gives its line; an interrupted one leaves nothing behind that counts."""
    place = setting.fresh("{}-{}-{}-{}".format(setting.model, arm, task, number))
    words, script = lay_out(setting, task, place)
    counter = Counter(setting.model_url)
    agent = None
    try:
        agent = setting.start(arm, place, counter, **({"IDE_LOOK": words} if arm == "look" else {}))
        turn = agent.send("session/prompt", {"sessionId": agent.session, "prompt": [{"type": "text", "text": words}]})
        end, seconds, memory = follow(agent, turn, setting.minutes, counter)
    finally:
        if agent:
            box.end(agent.process)
        counter.close()
    solved, output = judge(setting, place, script)
    seen, _ = setting.test(place / "project", place / "home")
    updates = agent.updates
    tools = [u for u in updates if u.get("sessionUpdate") == "tool_call"]
    failed = [u for u in updates if u.get("sessionUpdate") == "tool_call_update" and u.get("status") == "failed"]
    said = "".join(u["content"].get("text", "") for u in updates if u.get("sessionUpdate") == "agent_message_chunk")
    line = {"kind": "task", "arm": arm, "task": task, "run": number, "model": setting.model, "solved": solved, "visible_pass": seen, "end": end,
            "seconds": round(seconds), "tools": len(tools), "tools_failed": len(failed), "goose_mb": memory}
    line.update(numbers(counter.calls))
    line.update(last_words=said[-300:], judge="" if solved else output[-900:])
    if line["turns"] == 0 and end != "time":
        raise Disturbed("Goose ended without asking the model: " + str(end)[:200])
    if talks:
        kept = Path(talks) / "{}-{}-{}-{}".format(setting.model, arm, task, number)
        shutil.rmtree(str(kept), ignore_errors=True)
        kept.mkdir(parents=True)
        (kept / "talk.json").write_text(json.dumps(updates, indent=1))
        copy_into(place / "project", kept / "project", ignore=shutil.ignore_patterns(".out", ".git"), symlinks=True)
    shutil.rmtree(str(place), ignore_errors=True)
    return line
