"""A made-up model that stays up, to try trial.py without a real one:

  python3 try_kit.py 18799 [seconds for each answer] &
  python3 trial.py start --no-sandbox --model made-up --server http://127.0.0.1:18799/v1 --first 6
"""
import json
import sys
import time

from scripted_model import ScriptedModel, call, say


def script(request, number):
    time.sleep(float(sys.argv[2]) if len(sys.argv) > 2 else 0.2)
    used = json.dumps(request["messages"][-6:]).count('"role": "tool"')
    tools = {t["function"]["name"] for t in request.get("tools", [])}
    if not tools or used >= 2:
        return say("Done.")
    if "ide__run" in tools:
        return call("ide__run", command="./test.sh")
    return call("shell", command="./test.sh")


ScriptedModel(script, port=int(sys.argv[1]))
print("up", flush=True)
while True:
    time.sleep(60)
