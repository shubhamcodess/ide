"""A made-up model behind an OpenAI-style address.

It answers from a script, so the plumbing of a harness can be tested without a model:
it says nothing about how well a harness codes. Every request is kept for the test to read.
"""
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


def call(name, **arguments):
    return {"tool": name, "arguments": arguments}


def say(text):
    return {"text": text}


class ScriptedModel:
    """`script` is a list of steps, or a function (request, number) -> step."""

    def __init__(self, script, context=32768, port=0):
        self.script, self.context = script, context
        self.requests, self.headers = [], []
        self.lock = threading.Lock()
        outer = self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *_):
                pass

            def _json(self, body):
                data = json.dumps(body).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def do_GET(self):
                self._json({"object": "list", "data": [
                    {"id": "scripted", "object": "model", "meta": {"n_ctx": outer.context}}]})

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                with outer.lock:
                    outer.requests.append(body)
                    outer.headers.append(dict(self.headers))
                    number = len(outer.requests) - 1
                    if callable(outer.script):
                        step = outer.script(body, number)
                    else:
                        step = outer.script[number] if number < len(outer.script) else say("Done.")
                size = len(json.dumps(body)) // 4
                timings = {"prompt_n": size, "cache_n": 0, "prompt_ms": 1, "predicted_n": 20, "predicted_ms": 1,
                           "prompt_per_second": 1, "predicted_per_second": 1}
                usage = {"prompt_tokens": size, "completion_tokens": 20, "total_tokens": size + 20}
                message, finish = {"role": "assistant", "content": step.get("text", "")}, "stop"
                if "tool" in step:
                    finish = "tool_calls"
                    message["tool_calls"] = [{"index": 0, "id": f"call_{number}", "type": "function", "function": {
                        "name": step["tool"], "arguments": json.dumps(step["arguments"])}}]
                head = {"id": f"r{number}", "created": 0, "model": "scripted"}
                if not body.get("stream"):
                    return self._json({**head, "object": "chat.completion", "usage": usage, "timings": timings,
                                       "choices": [{"index": 0, "message": message, "finish_reason": finish}]})
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Connection", "close")
                self.end_headers()
                for chunk in ({"choices": [{"index": 0, "delta": message, "finish_reason": None}]},
                              {"choices": [{"index": 0, "delta": {}, "finish_reason": finish}]},
                              {"choices": [], "usage": usage, "timings": timings}):
                    self.wfile.write(b"data: " + json.dumps(
                        {**head, "object": "chat.completion.chunk", **chunk}).encode() + b"\n\n")
                self.wfile.write(b"data: [DONE]\n\n")
                self.close_connection = True

        self.server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}/v1"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()
