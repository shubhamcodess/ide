"""The smallest ACP client that can stand in for the IDE: JSON-RPC over the agent's stdio."""
import json
import queue
import subprocess
import threading
import time


class Agent:
    def __init__(self, command, env, cwd, answer="allow_once", capabilities=None):
        self.answer, self.capabilities = answer, capabilities or {}
        self.updates, self.asked, self.client_calls = [], [], []
        self.replies, self.number = {}, 0
        self.arrived = threading.Condition()
        self.started = time.time()
        self.process = subprocess.Popen(command, env=env, cwd=cwd, text=True, bufsize=1,
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.errors = queue.Queue()
        threading.Thread(target=self._read, daemon=True).start()
        threading.Thread(target=lambda: [self.errors.put(l) for l in self.process.stderr], daemon=True).start()

    def _write(self, body):
        self.process.stdin.write(json.dumps({"jsonrpc": "2.0", **body}) + "\n")
        self.process.stdin.flush()

    def _read(self):
        for line in self.process.stdout:
            try:
                body = json.loads(line)
            except ValueError:
                continue
            if "method" in body and "id" in body:
                self._write({"id": body["id"], **self._serve(body["method"], body.get("params", {}))})
            elif "method" in body:
                self.updates.append(body["params"].get("update", body["params"]))
            else:
                with self.arrived:
                    self.replies[body["id"]] = body
                    self.arrived.notify_all()

    def _serve(self, method, params):
        if method == "session/request_permission":
            self.asked.append(params)
            answer = self.answer(params) if callable(self.answer) else self.answer
            if answer is None:
                return {"result": {"outcome": {"outcome": "cancelled"}}}
            for option in params["options"]:
                if option["kind"] == answer:
                    return {"result": {"outcome": {"outcome": "selected", "optionId": option["optionId"]}}}
        self.client_calls.append((method, params))
        if method == "fs/read_text_file":
            with open(params["path"]) as f:
                return {"result": {"content": f.read()}}
        if method == "fs/write_text_file":
            with open(params["path"], "w") as f:
                f.write(params["content"])
            return {"result": {}}
        return {"error": {"code": -32601, "message": "not here"}}

    def send(self, method, params):
        self.number += 1
        self._write({"id": self.number, "method": method, "params": params})
        return self.number

    def wait(self, number, seconds=60):
        with self.arrived:
            if not self.arrived.wait_for(lambda: number in self.replies, seconds):
                raise TimeoutError(f"no answer to {number}")
            return self.replies.pop(number)

    def ask(self, method, params, seconds=60):
        return self.wait(self.send(method, params), seconds)

    def notify(self, method, params):
        self._write({"method": method, "params": params})

    def open(self, cwd, servers=()):
        self.hello = self.ask("initialize", {"protocolVersion": 1, "clientCapabilities": self.capabilities})["result"]
        self.ready = time.time() - self.started
        reply = self.ask("session/new", {"cwd": str(cwd), "mcpServers": list(servers)})
        if "error" in reply:
            raise RuntimeError(reply["error"])
        self.session = reply["result"]["sessionId"]
        self.options = reply["result"]
        return self.session

    def prompt(self, text, seconds=120):
        return self.ask("session/prompt", {"sessionId": self.session, "prompt": [{"type": "text", "text": text}]}, seconds)

    def close(self):
        self.process.kill()
        self.process.wait()
