"""A home of its own for Goose: settings, prompt, hooks. Nothing of the person's is read or changed."""
import json
import os
import shutil
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
DEFAULTS = ["developer", "analyze", "apps", "extensionmanager", "summon", "tom", "todo", "skills", "scheduler",
            "chatrecall", "code_execution", "summarize"]


def environment(home, url, model, mode="auto", bare=False, ours=False, gate=False, project=None, java=None, key="not-a-real-key", **more):
    """bare: Goose as it comes. Otherwise only what a coding task needs. ours: our tools take the place of its own."""
    home = Path(home)
    config = home / "config"
    config.mkdir(parents=True, exist_ok=True)
    (home / "tmp").mkdir(exist_ok=True)
    path = ([str(Path(java) / "bin")] if java else []) + ["/usr/local/bin", "/opt/homebrew/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"]
    # Nothing of the person's own environment goes in, so no key or setting of theirs can.
    env = {"PATH": os.pathsep.join(path), "LANG": "en_US.UTF-8", "TMPDIR": str(home / "tmp"), "AGENT_PYTHON": sys.executable}
    if java:
        env["JAVA_HOME"] = str(java)
    env |= {"GOOSE_PATH_ROOT": str(home), "HOME": str(home), "GOOSE_PROVIDER": "openai", "GOOSE_MODEL": model,
            "OPENAI_BASE_URL": url, "OPENAI_API_KEY": key, "GOOSE_MODE": mode, "GOOSE_DISABLE_KEYRING": "1",
            "GOOSE_TELEMETRY_ENABLED": "false", "OPENAI_TIMEOUT": "1800", "GOOSE_STREAM_TIMEOUT": "1800"}
    env |= {k: str(v) for k, v in more.items()}
    if project:
        env["PROJECT"] = str(project)
    if not bare:
        env["GOOSE_DISABLE_SESSION_NAMING"] = "true"
        on = set() if ours else {"developer"}
        lines = ["extensions:"]
        for name in DEFAULTS:
            lines += [f"  {name}:", f"    enabled: {str(name in on).lower()}", "    type: platform", f"    name: {name}",
                      f"    description: {name}", "    bundled: true"]
        (config / "config.yaml").write_text("\n".join(lines) + "\n")
        (config / "prompts").mkdir(exist_ok=True)
        shutil.copy(HERE / "layers" / "system.md", config / "prompts" / "system.md")
    if gate:
        shutil.copytree(HERE / "layers" / "plugin", home / ".agents" / "plugins" / "ide-gate", dirs_exist_ok=True)
    return env


def our_server(project, layers="tools", check=""):
    return {"name": "ide", "command": sys.executable, "args": [str(HERE / "layers" / "tools.py")],
            "env": [{"name": "PROJECT", "value": str(project)}, {"name": "LAYERS", "value": layers},
                    {"name": "IDE_CHECK", "value": check}]}
