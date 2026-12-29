#!/usr/bin/env python3
"""Benchmark of a coding agent (Goose) with an open model on this computer. Uses no paid or hosted model.

  python3 trial.py check                     look whether this computer can do it, download nothing
  python3 trial.py start --model qwen        everything, in the background: downloads, server, all rounds
  python3 trial.py start --model gemma
  python3 trial.py status                    how far it is
  python3 trial.py stop                      stop; the same start goes on where it was
  python3 trial.py results                   the tables so far, and the file to send back
"""
import argparse
import hashlib
import json
import os
import platform
import shutil
import signal
import socket
import subprocess
import sys
import time
import traceback
import urllib.request
from pathlib import Path

TOP = Path(__file__).resolve().parent
sys.path.insert(0, str(TOP / "kit") if (TOP / "kit").exists() else str(TOP))
WORK = Path(os.environ.get("TRIAL_WORK", str(TOP / "work"))).resolve()
RESULTS, LOG, STATE, PID = WORK / "results.jsonl", WORK / "log.txt", WORK / "state.json", WORK / "pid"
SYSTEM = platform.system() + "-" + platform.machine()
GB = 1e9

MODELS = {
    "gemma": {"title": "Gemma 4 12B", "name": "gemma-4-12b-q4", "size": 7121861440, "licence": "Apache-2.0",
              "sha": "0a270ec9fe6b34f4a0d33992b6135117b484ebc4766ab76b51d4ae8c457e4c42", "file": "gemma-4-12b-it-Q4_K_M.gguf",
              "url": "https://huggingface.co/unsloth/gemma-4-12b-it-GGUF/resolve/fc034cfff751157913579611efad8462ac1be606/gemma-4-12b-it-Q4_K_M.gguf",
              "sampling": ["--temp", "1.0", "--top-p", "0.95", "--top-k", "64"]},
    "qwen": {"title": "Qwen 3.5 9B", "name": "qwen3.5-9b-q4", "size": 5680522464, "licence": "Apache-2.0",
             "sha": "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8", "file": "Qwen3.5-9B-Q4_K_M.gguf",
             "url": "https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/resolve/3885219b6810b007914f3a7950a8d1b469d598a5/Qwen3.5-9B-Q4_K_M.gguf",
             "sampling": ["--temp", "0.6", "--top-p", "0.95", "--top-k", "20", "--min-p", "0"]},
}
JDK = "https://github.com/adoptium/temurin21-binaries/releases/download/jdk-21.0.13.1%2B2/OpenJDK21U-jdk_{}_hotspot_21.0.13.1_2.tar.gz"
GOOSE = "https://github.com/aaif-goose/goose/releases/download/v1.64.0/goose-{}.tar.bz2"
PROGRAMS = {
    "Darwin-arm64": [
        ("jdk", JDK.format("aarch64_mac"), 199772678, "48067f2b7c958ed104a9d8a5749be7d25220b0a356b4d2d1bcfaab3e16ad0b14"),
        ("goose", GOOSE.format("aarch64-apple-darwin"), 52091541, "b9bd8c8618e0d3d09786c541f80fca02b20e05e1b62b938f3d8d558f0ebbca4c"),
        ("llama", "https://github.com/ggml-org/llama.cpp/releases/download/b13792/llama-b13792-bin-macos-arm64.tar.gz", 17968696,
         "9a8e82addf5aefb2f08de4264abaa7f9cf4647c045371f86dd74c5feba30abd2")],
    "Linux-x86_64": [
        ("jdk", JDK.format("x64_linux"), 207869899, "bb8a93f9ae6e7a693b2b721e85dbeff26ae1a77447985a8d7afcdd9c7cf6222e"),
        ("goose", GOOSE.format("x86_64-unknown-linux-gnu"), 56887518, "60d18abe7a93a38b4986192e317e11346761c4d25a5bd6faf831a1fc3246f4ad")],
}
KOTLIN = ("kotlinc", "https://github.com/JetBrains/kotlin/releases/download/v2.1.0/kotlin-compiler-2.1.0.zip", 86409360,
          "b6698d5728ad8f9edcdd01617d638073191d8a03139cc538a391b4e3759ad297")
SMALL = 1.3 * GB  # programs and libraries, packed out
ROOM = 2 * GB  # kept free while it runs


class Stop(Exception):
    """Something a person has to put right. The message says what."""


def say(text):
    print("{}  {}".format(time.strftime("%Y-%m-%d %H:%M"), text), flush=True)


def state(**new):
    known = json.loads(STATE.read_text()) if STATE.exists() else {}
    if new:
        known.update(new, at=time.time())
        fresh = STATE.with_suffix(".new")
        fresh.write_text(json.dumps(known))
        os.replace(str(fresh), str(STATE))
    return known


def lines():
    """The results so far. A line that was cut by a power loss is left out and its run is done again."""
    good = []
    if RESULTS.exists():
        for text in RESULTS.read_text().splitlines():
            try:
                good.append(json.loads(text))
            except ValueError:
                pass
    return good


def add(line):
    text = json.dumps(line).replace(str(WORK), "work").replace(str(TOP), ".").replace(str(Path.home()), "~")
    broken = RESULTS.exists() and RESULTS.stat().st_size and not RESULTS.read_bytes().endswith(b"\n")
    with open(str(RESULTS), "a") as file:
        file.write(("\n" if broken else "") + text + "\n")
        file.flush()
        os.fsync(file.fileno())


# --- what is needed ---------------------------------------------------------------------------------------------

def missing(model=None):
    """What still has to be downloaded, in bytes."""
    total = sum(size for name, _, size, _ in PROGRAMS.get(SYSTEM, []) + [KOTLIN] if not (WORK / "programs" / name / "ready").exists())
    if model and not (WORK / "models" / MODELS[model]["file"]).exists():
        part = WORK / "models" / (MODELS[model]["file"] + ".part")
        total += MODELS[model]["size"] - (part.stat().st_size if part.exists() else 0)
    return total


def free():
    folder = WORK if WORK.exists() else TOP
    return shutil.disk_usage(str(folder)).free


def check(options, model=None):
    """Stops with a clear word before anything large is fetched."""
    if SYSTEM not in PROGRAMS or (SYSTEM.startswith("Linux") and not options.no_sandbox):
        raise Stop("This kit is for a Mac with Apple Silicon. This computer is {}.".format(SYSTEM))
    if sys.version_info < (3, 9):
        raise Stop("Python 3.9 or newer is needed, this is {}.".format(platform.python_version()))
    if " " in str(WORK):
        raise Stop("The folder must not have a space in its path: {}. Move it, for example to ~/harness-trial.".format(WORK))
    for program in ("curl", "tar", "unzip", "ps", "/bin/bash"):
        if not shutil.which(program):
            raise Stop("The program {} is missing.".format(program))
    if platform.system() == "Darwin":
        if tuple(int(n) for n in platform.mac_ver()[0].split(".")[:2]) < (13, 3):
            raise Stop("macOS 13.3 or newer is needed, this is {}.".format(platform.mac_ver()[0]))
        if not Path("/usr/bin/sandbox-exec").exists():
            raise Stop("/usr/bin/sandbox-exec is missing. The agent must not run without the sandbox.")
        memory = int(subprocess.run(["/usr/sbin/sysctl", "-n", "hw.memsize"], capture_output=True, text=True).stdout or 0)
        if memory and memory < 15 * GB:
            raise Stop("At least 16 GB of memory are needed, this Mac has {:.0f}.".format(memory / 2 ** 30))
    if model:
        need = missing(model) + (SMALL if not (WORK / "programs" / "kotlinc" / "ready").exists() else 0) + ROOM
        if free() < need:
            raise Stop("Not enough free disk: {:.1f} GB are free, {} needs {:.1f} GB with {:.0f} GB kept free. Nothing was downloaded."
                       .format(free() / GB, MODELS[model]["title"], need / GB, ROOM / GB))


def boxed():
    """Tries the sandbox itself: what must be refused is refused, what must work works."""
    import box
    if not box.MAC:
        return "not used on this system"
    place = WORK / "running" / "box"
    shutil.rmtree(str(place), ignore_errors=True)
    place.mkdir(parents=True)
    probe = Path.home() / ".harness-trial-probe"
    outside = WORK / "outside.txt"
    outside.write_text("secret")

    def tried(command, port=None):
        done = subprocess.run(box.wrap(["/bin/bash", "-c", command], [place], [], port), capture_output=True, text=True, timeout=30, cwd=str(place))
        return done.returncode, (done.stdout + done.stderr).strip()

    code, words = tried("echo works > '{}/a' && cat '{}/a'".format(place, place))
    if code or "works" not in words:
        raise Stop("The sandbox does not start: {}\nIf a coding agent started this, its own sandbox is probably in the way. "
                   "Run the same command in the Terminal app, or let the agent run it outside of its sandbox.".format(words[:300]))
    import http.server
    import threading

    class Quiet(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"model")

    allowed, other = (http.server.HTTPServer(("127.0.0.1", 0), Quiet) for _ in range(2))
    for server in (allowed, other):
        threading.Thread(target=server.serve_forever, daemon=True).start()
    ask = "curl -s -m 5 http://127.0.0.1:{}/"
    faults = []
    if "model" not in tried(ask.format(allowed.server_port), allowed.server_port)[1]:
        faults.append("it cannot reach the model")
    if "model" in tried(ask.format(other.server_port), allowed.server_port)[1]:
        faults.append("it reaches other programs on this computer")
    if tried("curl -s -m 5 -o /dev/null https://github.com", allowed.server_port)[0] == 0:
        faults.append("it reaches the internet")
    tried("echo x > '{}'".format(probe))
    if probe.exists():
        probe.unlink()
        faults.append("it can write to the home folder")
    if str(outside).startswith(str(Path.home())) and "secret" in tried("cat '{}'".format(outside))[1]:
        faults.append("it can read files in the home folder")
    code, words = tried("'{}' -c 'print(6*7)'".format(sys.executable))
    if "42" not in words:
        faults.append("Python does not start in it: " + words[-200:])
    for server in (allowed, other):
        server.shutdown()
    outside.unlink()
    if faults:
        raise Stop("The sandbox does not hold as it should, so nothing is run: " + "; ".join(faults) + ".")
    return "holds: no writing outside, no reading of the home folder, no internet"


def fetch(url, target, size, sha, title):
    """Downloads with going on where it was, then checks the fingerprint."""
    if target.exists():
        return
    target.parent.mkdir(parents=True, exist_ok=True)
    part = target.with_name(target.name + ".part")
    for attempt in range(1, 31):
        have = part.stat().st_size if part.exists() else 0
        if have < size:
            say("Downloading {}: {:.2f} of {:.2f} GB".format(title, have / GB, size / GB))
            state(step="downloading " + title)
            subprocess.run(["curl", "-sSfL", "--connect-timeout", "30", "--speed-time", "60", "--speed-limit", "1000", "-C", "-", "-o", str(part), url])
        if part.exists() and part.stat().st_size >= size:
            digest = hashlib.sha256()
            with open(str(part), "rb") as file:
                for block in iter(lambda: file.read(1 << 22), b""):
                    digest.update(block)
            if digest.hexdigest() == sha:
                os.replace(str(part), str(target))
                return
            say("The file {} is not what it should be, fetching it again.".format(title))
            part.unlink()
        time.sleep(min(60, 5 * attempt))
    raise Stop("Could not download {} from {}. Start again later, it goes on where it was.".format(title, url))


def programs():
    for name, url, size, sha in PROGRAMS[SYSTEM] + [KOTLIN]:
        place = WORK / "programs" / name
        if (place / "ready").exists():
            continue
        packed = WORK / "programs" / url.rsplit("/", 1)[1]
        fetch(url, packed, size, sha, name)
        shutil.rmtree(str(place), ignore_errors=True)
        place.mkdir(parents=True)
        subprocess.run(["unzip", "-q", str(packed), "-d", str(place)] if packed.suffix == ".zip" else ["tar", "-xf", str(packed), "-C", str(place)], check=True)
        (place / "ready").touch()
        packed.unlink()
    import box
    for part in ("", "spring/jars"):  # JUnit, AssertJ and Spring come with the kit
        (WORK / "lib" / part).mkdir(parents=True, exist_ok=True)
        for jar in (Path(box.HERE) / "jars" / part).glob("*.jar"):
            target = WORK / "lib" / part / jar.name
            if not target.exists() or target.stat().st_size != jar.stat().st_size:
                shutil.copy(str(jar), str(target))
    kotlin = WORK / "lib" / "kotlinc"
    if not kotlin.exists():
        shutil.copytree(str(WORK / "programs" / "kotlinc" / "kotlinc"), str(kotlin))
        for script in (kotlin / "bin").iterdir():
            script.chmod(0o755)
    java = next((WORK / "programs" / "jdk").glob("*/Contents/Home"), None) or next(p for p in (WORK / "programs" / "jdk").iterdir() if p.is_dir())
    return {"java": java, "goose": WORK / "programs" / "goose" / "goose", "libs": WORK / "lib",
            "llama": next((WORK / "programs" / "llama").glob("*/llama-server"), None) if (WORK / "programs" / "llama").exists() else None}


# --- the model ---------------------------------------------------------------------------------------------------

class Elsewhere:
    """A server that runs already, for trying the kit."""

    def __init__(self, url):
        self.url = url

    def up(self):
        pass

    def down(self):
        pass


class Server:
    def __init__(self, program, model, context=32768):
        self.program, self.model, self.context, self.process = program, model, context, None
        with socket.socket() as one:  # any free port
            one.bind(("127.0.0.1", 0))
            self.port = one.getsockname()[1]

    @property
    def url(self):
        return "http://127.0.0.1:{}/v1".format(self.port)

    def healthy(self):
        try:
            return urllib.request.urlopen("http://127.0.0.1:{}/health".format(self.port), timeout=5).status == 200
        except OSError:
            return False

    def up(self):
        if self.process and self.process.poll() is None and self.healthy():
            return
        self.down()
        say("Starting the model {}".format(self.model["title"]))
        state(step="starting the model")
        command = [str(self.program), "-m", str(WORK / "models" / self.model["file"]), "-c", str(self.context), "-np", "1", "-ngl", "99", "--host", "127.0.0.1",
                   "--port", str(self.port), "--jinja", "--no-webui", "--chat-template-kwargs", '{"enable_thinking":false}'] + self.model["sampling"]
        with open(str(WORK / "server.txt"), "w") as log:
            self.process = subprocess.Popen(command, stdout=log, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
        for _ in range(300):
            if self.process.poll() is not None:
                raise Stop("The model's server ended by itself. The end of its log:\n" + (WORK / "server.txt").read_text(errors="replace")[-1500:])
            if self.healthy():
                return
            time.sleep(1)
        raise Stop("The model's server did not get ready within five minutes, see work/server.txt.")

    def down(self):
        if self.process:
            self.process.kill()
            self.process.wait()
        self.process = None


def calls_tools(server):
    """Asks for one tool call. A model or server that cannot do that would only waste hours."""
    tool = {"type": "function", "function": {"name": "read", "description": "Read a file", "parameters": {
        "type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}}}
    body = {"messages": [{"role": "user", "content": "Read the file src/Main.java with the tool."}], "tools": [tool], "max_tokens": 300}
    for _ in range(3):
        request = urllib.request.Request(server.url + "/chat/completions", json.dumps(body).encode(), {"Content-Type": "application/json"})
        message = json.load(urllib.request.urlopen(request, timeout=600))["choices"][0]["message"]
        for one in message.get("tool_calls") or []:
            if "Main.java" in one["function"]["arguments"]:
                return
    raise Stop("The model answers, but does not call tools: " + json.dumps(message)[:300])


def speed(server, name):
    """How fast the model reads and writes here, at three lengths."""
    import box
    if not isinstance(server, Elsewhere):
        calls_tools(server)
    text = "\n".join(p.read_text() for p in sorted((Path(box.HERE) / "tasks").rglob("*.java")))
    found = []
    for letters in (3000, 24000, 72000):
        body = {"messages": [{"role": "user", "content": text[:letters] + "\nWrite a long summary of this code."}], "max_tokens": 200, "cache_prompt": False}
        request = urllib.request.Request(server.url + "/chat/completions", json.dumps(body).encode(), {"Content-Type": "application/json"})
        t = json.load(urllib.request.urlopen(request, timeout=900)).get("timings", {})
        found.append({"tokens": t.get("prompt_n"), "reads_per_second": round(t.get("prompt_per_second", 0), 1), "writes_per_second": round(t.get("predicted_per_second", 0), 1)})
    return {"kind": "speed", "model": name, "found": found}


# --- the whole ---------------------------------------------------------------------------------------------------

def plan(rounds):
    import run
    tasks = run.every()
    steps = [("speed",)]
    steps += [("task", arm, task, 1) for task in tasks for arm in ("bare", "all")]
    steps += [("long", arm, 1) for arm in ("bare", "all")]
    steps += [("task", arm, task, 1) for task in tasks for arm in ("set", "tools", "check", "look")]
    for number in range(2, rounds + 1):
        steps += [("task", arm, task, number) for task in tasks for arm in ("bare", "all")]
        steps += [("long", arm, number) for arm in ("bare", "all")]
    return steps


def key(line):
    if line["kind"] == "speed":
        return ("speed",)
    if line["kind"] == "long":
        return ("long", line["arm"], line["run"])
    return ("task", line["arm"], line["task"], line["run"])


def machine():
    found = {"system": platform.platform(), "python": platform.python_version()}
    if platform.system() == "Darwin":
        for name, what in (("chip", "machdep.cpu.brand_string"), ("memory", "hw.memsize"), ("cores", "hw.ncpu")):
            found[name] = subprocess.run(["/usr/sbin/sysctl", "-n", what], capture_output=True, text=True).stdout.strip()
    return found


def work(options):
    import box
    import long
    import run
    box.OPEN = options.no_sandbox and platform.system() == "Linux"
    WORK.mkdir(parents=True, exist_ok=True)
    known = MODELS.get(options.model) or {"title": options.model, "name": options.model}
    name = known["name"]
    state(model=options.model, step="looking at this computer", problem="", ended=False, rounds=options.rounds)
    check(options, options.model if options.model in MODELS else None)
    say("The sandbox " + boxed())
    have = programs()
    if options.server:
        server = Elsewhere(options.server)
    else:
        fetch(known["url"], WORK / "models" / known["file"], known["size"], known["sha"], known["title"])
        server = Server(have["llama"], known)
    setting = run.Setting(have["goose"], server.url, name, have["libs"], have["java"], WORK, options.minutes)
    shutil.rmtree(str(WORK / "running"), ignore_errors=True)
    try:
        faults = 0
        for step in plan(options.rounds)[: options.first or None]:
            if step in {key(l) for l in lines() if l["model"] == name}:
                continue
            for attempt in range(4):
                if free() < ROOM / 2:
                    raise Stop("Less than {:.0f} GB of disk are free. Make room and start again.".format(ROOM / 2 / GB))
                server.up()
                state(step=" ".join(str(s) for s in step))
                try:
                    if step[0] == "speed":
                        line = speed(server, name)
                        if platform.system() == "Darwin" and line["found"][0]["writes_per_second"] < 8:
                            raise Stop("The model writes only {} words a second, so it is probably not using the graphics part of the Mac. If a coding agent "
                                       "started this, run the same command in the Terminal app.".format(line["found"][0]["writes_per_second"]))
                    elif step[0] == "long":
                        line = long.one(setting, step[1], step[2], WORK / "talks")
                    else:
                        line = run.one(setting, step[1], step[2], step[3], WORK / "talks")
                except (run.Disturbed, OSError, RuntimeError, TimeoutError) as problem:
                    say("{} is done again: {}".format(" ".join(str(s) for s in step), str(problem)[:300]))
                    faults += 1
                    if attempt == 3 or faults > 25:
                        raise Stop("This keeps going wrong: {}. The log and work/server.txt say more.".format(str(problem)[:300]))
                    time.sleep(5)
                    continue
                line["at"] = time.strftime("%Y-%m-%d %H:%M")
                add(line)
                say("{}: {}".format(" ".join(str(s) for s in step), "solved" if line.get("solved") else "not solved" if "solved" in line else "done"))
                summary(quiet=True)
                break
        state(step="everything is done", ended=True)
        say("Everything is done. The file to send back: {}".format(summary(quiet=True)))
    finally:
        server.down()
        shutil.rmtree(str(WORK / "running"), ignore_errors=True)


def summary(quiet=False):
    """Tables from what is there, at any time. Writes the one file to send back."""
    found, text = lines(), []
    for name in sorted({l["model"] for l in found}):
        mine = [l for l in found if l["model"] == name]
        text.append("\n{}".format(name))
        for l in mine:
            if l["kind"] == "speed":
                text.append("  speed: " + "; ".join("at {tokens} tokens reads {reads_per_second}, writes {writes_per_second} a second".format(**f) for f in l["found"]))
        text.append("  {:<7}{:>6}{:>9}{:>9}{:>9}{:>8}{:>8}{:>11}{:>9}{:>7}".format("arm", "runs", "solved", "kotlin", "spring", "java", "min", "tokens in", "out", "turns"))
        for arm in ("bare", "set", "tools", "check", "all", "look"):
            runs = [l for l in mine if l["kind"] == "task" and l["arm"] == arm]
            if runs:
                def part(kind):
                    some = [r for r in runs if r["task"].startswith(kind)]
                    return "{}/{}".format(sum(r["solved"] for r in some), len(some))

                def mean(field):
                    return sum(r[field] for r in runs) / len(runs)
                text.append("  {:<7}{:>6}{:>9}{:>9}{:>9}{:>8}{:>8.1f}{:>11.0f}{:>9.0f}{:>7.1f}".format(
                    arm, len(runs), "{:.0f} %".format(100 * mean("solved")), part("kotlin"), part("spring"), part("java"), mean("seconds") / 60,
                    mean("in_new") + mean("in_cached"), mean("out"), mean("turns")))
        both = {}
        for l in mine:
            if l["kind"] == "task" and l["arm"] in ("bare", "all"):
                both.setdefault((l["task"], l["run"]), {})[l["arm"]] = l["solved"]
        pairs = [b for b in both.values() if len(b) == 2]
        if pairs:
            text.append("  same task, both arms ({} pairs): only 'all' solved {}, only 'bare' solved {}".format(
                len(pairs), sum(b["all"] and not b["bare"] for b in pairs), sum(b["bare"] and not b["all"] for b in pairs)))
        for l in mine:
            if l["kind"] == "long":
                text.append("  long talk, {}, run {}: {} of 4 tasks left everything passing, shortened {} times, largest request {} of {} tokens".format(
                    l["arm"], l["run"], sum(p["all_tests_pass"] for p in l["parts"]), sum(p["shortened"] for p in l["parts"]),
                    max([p["largest"] for p in l["parts"]] or [0]), l["window"]))
    target = TOP / "send-this-back.json"
    if found:
        fresh = target.with_suffix(".new")
        fresh.write_text(json.dumps({"machine": machine(), "results": found}, indent=1))
        os.replace(str(fresh), str(target))
    if not quiet:
        print("\n".join(text) if text else "There are no results yet.")
        if found:
            print("\nFew runs mislead: with 20 tasks a difference of four or fewer can be luck.\nThe file to send back: {}".format(target))
    return target


# --- commands ----------------------------------------------------------------------------------------------------

def ours(pid):
    """Whether a process with this number is still one of this folder."""
    line = subprocess.run(["ps", "-ww", "-o", "command=", "-p", str(pid)], capture_output=True, text=True).stdout
    return str(TOP) in line or str(WORK) in line


def running():
    try:
        pid = int(PID.read_text())
    except (OSError, ValueError):
        return None
    return pid if ours(pid) else None


def sweep():
    """Ends what a killed run may have left: the model's server, and Goose with its commands."""
    import box
    table = subprocess.run(["ps", "-axww", "-o", "pid=,command="], capture_output=True, text=True).stdout
    for line in table.splitlines():
        pid, _, command = line.strip().partition(" ")
        if str(WORK / "programs") in command and int(pid) != os.getpid():
            for each in box.children(int(pid)) + [int(pid)]:
                try:
                    os.kill(each, signal.SIGKILL)
                except OSError:
                    pass


def background(options):
    """What `start` starts. Holds the pid file, keeps the Mac awake while it works."""
    PID.write_text(str(os.getpid()))
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))
    awake = subprocess.Popen(["/usr/bin/caffeinate", "-i", "-w", str(os.getpid())]) if platform.system() == "Darwin" else None
    try:
        sweep()
        work(options)
    except Stop as problem:
        state(step="stopped", problem=str(problem), ended=True)
        say("STOPPED: " + str(problem))
        return 1
    except (KeyboardInterrupt, SystemExit):
        state(step="paused", ended=True)
        say("Paused. The same start goes on from here.")
    except Exception:  # noqa: the reason has to reach the person
        state(step="stopped", problem=traceback.format_exc()[-1500:], ended=True)
        say("STOPPED by a fault of the kit:\n" + traceback.format_exc())
        return 1
    finally:
        sweep()
        if awake:
            awake.kill()
        if PID.exists():
            PID.unlink()
    return 0


def choose():
    print("Free disk: {:.1f} GB. Everything goes into {} and is gone when you delete that folder.\n".format(free() / GB, TOP))
    for number, (name, m) in enumerate(MODELS.items(), 1):
        print("  {}. {:<12} {:.1f} GB to download, needs {:.1f} GB free".format(number, m["title"], missing(name) / GB, (missing(name) + SMALL + ROOM) / GB))
    answer = input("\nWhich one, 1 or 2? ").strip()
    if answer not in ("1", "2"):
        raise Stop("Nothing was started.")
    return list(MODELS)[int(answer) - 1]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=["check", "start", "status", "stop", "results", "_work"])
    parser.add_argument("--model", help="qwen or gemma")
    parser.add_argument("--rounds", type=int, default=3, help="how often the two main arms are run, 3 when left out")
    parser.add_argument("--minutes", type=float, default=10, help="time limit of one run")
    parser.add_argument("--here", action="store_true", help="do not go to the background")
    parser.add_argument("--first", type=int, default=0, help=argparse.SUPPRESS)
    parser.add_argument("--server", help=argparse.SUPPRESS)
    parser.add_argument("--no-sandbox", action="store_true", help=argparse.SUPPRESS)
    options = parser.parse_args()
    if options.command == "_work":
        return background(options)
    if options.command == "check":
        WORK.mkdir(parents=True, exist_ok=True)
        import box
        box.OPEN = options.no_sandbox
        check(options)
        print("This computer can do it. The sandbox {}.\nFree disk: {:.1f} GB. Nothing was downloaded.".format(boxed(), free() / GB))
        for name, m in MODELS.items():
            need = missing(name) + SMALL + ROOM
            print("  --model {:<6} {:<12} {:.1f} GB to download, needs {:.1f} GB free: {}".format(
                name, m["title"], missing(name) / GB, need / GB, "fits" if free() > need else "does NOT fit"))
        return 0
    if options.command == "start":
        if running():
            print("It is running already. See: python3 trial.py status")
            return 0
        if not options.model:
            options.model = state().get("model") or (choose() if sys.stdin.isatty() else None)
        if not options.model or (options.model not in MODELS and not options.server):
            raise Stop("Say which model: --model qwen or --model gemma.")
        check(options, options.model if options.model in MODELS else None)
        WORK.mkdir(parents=True, exist_ok=True)
        command = [sys.executable, "-u", str(TOP / "trial.py"), "_work"] + [a for a in sys.argv[1:] if a not in ("start", "--here")]
        if "--model" not in command:
            command += ["--model", options.model]
        if options.here:
            return subprocess.call(command)
        with open(str(LOG), "a") as log:
            subprocess.Popen(command, stdout=log, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, start_new_session=True, cwd=str(TOP))
        for _ in range(40):  # the first faults show within seconds
            time.sleep(0.5)
            now = state()
            if now.get("problem") and now.get("at", 0) > time.time() - 25:
                raise Stop(now["problem"])
            if running() and now.get("step", "").startswith(("downloading", "starting", "speed", "task", "long")):
                break
        print("Started in the background with {}. It goes on when this window or agent is closed.\n"
              "  python3 trial.py status    how far it is\n  python3 trial.py stop      pause; the same start goes on".format(options.model))
        return 0
    if options.command == "status":
        now, pid = state(), running()
        if not now:
            print("Nothing was started yet.")
            return 0
        name = (MODELS.get(now["model"]) or {"name": now["model"]})["name"]
        steps = plan(now.get("rounds", 3))
        done = {key(l) for l in lines() if l["model"] == name}
        mine = [l for l in lines() if l["model"] == name and l["kind"] == "task"]
        print("{} with {}: {} of {} steps done. Now: {}".format("RUNNING" if pid else "NOT RUNNING", now["model"], len([s for s in steps if s in done]), len(steps), now.get("step")))
        if mine and pid:
            left = len([s for s in steps if s not in done])
            print("About {:.1f} hours left, going by the runs so far.".format(left * (sum(l["seconds"] for l in mine) / len(mine) + 25) / 3600))
        if not pid and now.get("problem"):
            print("It stopped because: " + now["problem"])
        elif not pid and not now.get("step", "").startswith("everything"):
            print("Go on with: python3 trial.py start --model {}".format(now["model"]))
        return 0
    if options.command == "stop":
        pid = running()
        if not pid:
            print("It is not running.")
            return 0
        os.kill(pid, signal.SIGTERM)
        for _ in range(60):
            if not running():
                break
            time.sleep(0.5)
        else:
            os.kill(pid, signal.SIGKILL)
            sweep()
        print("Stopped. The run in progress is done again next time, everything before it is kept.")
        return 0
    summary()
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Stop as problem:
        print("STOPPED: " + str(problem))
        sys.exit(1)
    except KeyboardInterrupt:
        sys.exit(130)
