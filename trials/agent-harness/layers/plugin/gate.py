"""Stop hook: the agent may not end its turn while the project's own tests fail."""
import json
import os
import subprocess
import sys
from pathlib import Path

payload = json.load(sys.stdin)
root = Path(os.environ.get("PROJECT") or payload.get("working_dir") or os.getcwd())
test = os.environ.get("IDE_TEST")
if test:
    try:
        done = subprocess.run(["bash", "-c", test], cwd=root, capture_output=True, text=True, timeout=100)
        code, output = done.returncode, (done.stdout + done.stderr).strip()
    except subprocess.TimeoutExpired:
        code, output = 1, "The tests did not end within 100 seconds. Look for a loop without an end."
    if code:
        print(json.dumps({"decision": "block", "reason":
            "The work is not done, the tests fail:\n" + output[-3000:] + "\nFind the cause, change the code and run the tests again."}))
        sys.exit()
look = os.environ.get("IDE_LOOK")
seen = Path(os.environ["GOOSE_PATH_ROOT"]) / "looked"
if look and not seen.exists():
    seen.touch()
    print(json.dumps({"decision": "block", "reason":
        "The tests you can see pass. Others will be run. Here is the task again:\n\n" + look +
        "\n\nRead your code once more and compare it with each sentence of the task, one by one, limits and odd input included. "
        "Repair what is missing and run the tests again. If nothing is missing, say so and stop."}))
