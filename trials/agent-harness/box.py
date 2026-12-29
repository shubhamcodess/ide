"""Where the agent may write, read and connect to. On macOS the system's own sandbox holds it to that.

The model runs commands by itself, so nothing it starts may touch the computer it runs on:
  writing   only the folder of the task and Goose's own home for this one run
  reading   nothing in the person's home folder, apart from the programs of this trial
  network   only the counter in front of the model, on this computer
"""
import os
import platform
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
MAC = platform.system() == "Darwin"
OPEN = False  # set on Linux only, where there is no sandbox-exec: for trying the kit on a computer that can be thrown away


def real(path):
    return os.path.realpath(str(path))


def profile(writable, tools, port=None):
    def paths(kind, values):
        return " ".join('({} "{}")'.format(kind, real(v)) for v in values)

    python = {str(Path(real(sys.executable)).parent.parent), real(sys.prefix), real(sys.base_prefix)}
    # A Python that is in the home folder itself (pyenv, uv) must stay readable, the home folder as a whole must not.
    python = [p for p in python if p not in ("/", real(Path.home()))]
    rules = ["(version 1)", "(allow default)",
             '(deny file-write*)',
             '(allow file-write* {} (literal "/dev/null") (literal "/dev/zero") (literal "/dev/tty") (literal "/dev/dtracehelper") (regex #"^/dev/fd/"))'
             .format(paths("subpath", writable)),
             '(deny file-read* {} (subpath "/Volumes"))'.format(paths("subpath", [Path.home()])),
             "(allow file-read-metadata)",
             "(allow file-read* {})".format(paths("subpath", list(writable) + list(tools) + [HERE / "layers"] + python)),
             "(deny network*)",
             '(deny process-exec (literal "/usr/bin/open") (literal "/usr/bin/osascript") (literal "/bin/launchctl") (literal "/usr/bin/sudo") (literal "/usr/bin/security"))',
             "(deny signal)", "(allow signal (target same-sandbox))"]
    if port:
        rules.append('(allow network-outbound (remote ip "localhost:{}"))'.format(port))
    return "\n".join(rules)


def wrap(command, writable, tools, port=None):
    if MAC:
        return ["/usr/bin/sandbox-exec", "-p", profile(writable, tools, port)] + [str(c) for c in command]
    if OPEN:
        return [str(c) for c in command]
    raise SystemExit("There is no sandbox for this system. On a Linux computer that can be thrown away, add --no-sandbox.")


def children(root):
    """All processes below this one, by the table of the system."""
    table = {}
    for line in subprocess.run(["ps", "-axo", "pid=,ppid="], capture_output=True, text=True).stdout.splitlines():
        pid, parent = line.split()
        table.setdefault(int(parent), []).append(int(pid))
    found, todo = [], [root]
    while todo:
        for pid in table.get(todo.pop(), []):
            found.append(pid)
            todo.append(pid)
    return found


def end(process):
    """Ends a process and everything below it."""
    for pid in children(process.pid) + [process.pid]:
        try:
            os.kill(pid, 9)
        except OSError:
            pass
    try:
        process.wait(10)
    except subprocess.TimeoutExpired:
        pass
