"""Bounded, loopback-only OpenAI-compatible peer for disposable OpenCode tests."""

import json
import socket
import threading
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler
from socketserver import TCPServer
from types import SimpleNamespace

_ROUTES = ("qwen-architect", "qwen-developer")
_CALL_ID = "call_modelrelay_read"
_USAGE = {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}


def _matching_result(messages, expected="RELAY_FIXTURE_73"):
    if not expected.strip():
        return False
    for message in reversed(messages):
        if message.get("role") != "tool":
            break
        if message.get("tool_call_id") == _CALL_ID:
            content = message.get("content")
            if isinstance(content, str):
                return expected in content.replace("\r\n", "\n")
            if isinstance(content, list):
                return any(
                    isinstance(part, dict)
                    and part.get("type") == "text"
                    and isinstance(part.get("text"), str)
                    and expected in part["text"].replace("\r\n", "\n")
                    for part in content
                )
    return False


def _completion(route, stream, kind, path, skill):
    base = {
        "id": "chatcmpl-modelrelay",
        "created": 1700000000,
        "model": route,
        "object": "chat.completion.chunk" if stream else "chat.completion",
    }
    finish = "stop"
    if kind == "tool_call":
        finish = "tool_calls"
        call = {
            "id": _CALL_ID,
            "type": "function",
            "function": ({"name": "skill", "arguments": json.dumps({"id": skill})}
                         if skill else {"name": "read", "arguments": json.dumps({"path": path})}),
        }
        if stream:
            call["index"] = 0
        output = {"tool_calls": [call]}
    else:
        output = {"content": "MODELRELAY_OK" if kind == "answer" else "FIXTURE_FAILED"}

    role = {"role": "assistant"}
    reasoning = {"reasoning_content": "Fixture reasoning."}
    if not stream:
        message = {**role, "content": None, **reasoning, **output}
        choice = {"index": 0, "message": message, "finish_reason": finish}
        return json.dumps({**base, "choices": [choice], "usage": _USAGE}).encode()

    frames = []
    for delta in (role, reasoning, output, {}):
        reason = None if delta else finish
        choice = {"index": 0, "delta": delta, "finish_reason": reason}
        frames.append(json.dumps({**base, "choices": [choice]}))
    frames.append(json.dumps({**base, "choices": [], "usage": _USAGE}))
    frames.append("[DONE]")
    return "".join(f"data: {frame}\n\n" for frame in frames).encode()


class _Server(TCPServer):
    # Serialize requests and bound even a client trickling partial headers.
    def finish_request(self, request, client_address):
        def expire():
            try:
                request.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

        request.settimeout(2)
        timer = threading.Timer(3, expire)
        timer.start()
        try:
            super().finish_request(request, client_address)
        finally:
            timer.cancel()
            timer.join()

    def handle_error(self, request, client_address):
        # Never print exceptions containing client data.
        pass


class _Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def send_error(self, code, *args, **kwargs):
        self._send(code, b"{}")

    def _send(self, code, body, stream=False):
        self.send_response(code)
        mime = "text/event-stream" if stream else "application/json"
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path != "/v1/models":
            return self.send_error(404)
        if len(self.server.events) >= 128:
            return self.send_error(429)
        models = [
            {"id": route, "object": "model", "created": 0, "owned_by": "fixture"}
            for route in _ROUTES
        ]
        self.server.events.append({"operation": "models"})
        self._send(200, json.dumps({"object": "list", "data": models}).encode())

    def do_POST(self):
        if self.path != "/v1/chat/completions":
            return self.send_error(404)
        if len(self.server.events) >= 128:
            return self.send_error(429)
        lengths = self.headers.get_all("Content-Length", [])
        if len(lengths) != 1 or "Transfer-Encoding" in self.headers:
            return self.send_error(400)
        size = lengths[0]
        if len(size) > 8 or not size.isascii() or not size.isdigit():
            return self.send_error(400)
        if int(size) > 1024 * 1024:
            return self.send_error(413)
        raw = self.rfile.read(int(size))
        if len(raw) != int(size):
            return self.send_error(400)
        try:
            data = json.loads(raw.decode("utf-8"))
        except (ValueError, RecursionError):
            return self.send_error(400)
        if not isinstance(data, dict) or data.get("model") not in _ROUTES:
            return self.send_error(400)
        messages = data.get("messages")
        tools = data.get("tools", [])
        stream = data.get("stream", False)
        if (
            not isinstance(stream, bool)
            or not isinstance(messages, list)
            or not messages
            or not all(isinstance(item, dict) for item in messages)
            or not isinstance(tools, list)
        ):
            return self.send_error(400)

        offered = any(
            isinstance(item, dict)
            and item.get("type") == "function"
            and isinstance(item.get("function"), dict)
            and item["function"].get("name") == ("skill" if self.server.skill else "read")
            for item in tools
        )
        pending = self.server.pending
        matched = data["model"] in pending and _matching_result(messages)
        if matched:
            pending.remove(data["model"])
        kind = "answer"
        if (self.server.file_path or self.server.skill) and not matched:
            attempted = any(item.get("role") == "tool" for item in messages)
            challenge = self.server.request_hidden_read and not self.server.events
            kind = "tool_call" if (offered or challenge) and not attempted else "failed"
        if kind == "tool_call":
            pending.add(data["model"])
        cap = data.get("max_completion_tokens", data.get("max_tokens"))
        self.server.events.append(
            {
                "route": data["model"],
                "operation": "chat",
                "stream": stream,
                "high_effort": data.get("reasoning_effort") == "high",
                "offered_read": offered and not self.server.skill,
                "offered_skill": offered and bool(self.server.skill),
                "matching_tool_result": matched,
                "response_kind": kind,
                "output_cap": cap if type(cap) is int and 0 < cap < 2**31 else None,
            }
        )
        body = _completion(data["model"], stream, kind, self.server.file_path, self.server.skill)
        self._send(200, body, stream)


@contextmanager
def peer(tool=False, file_path=None, skill=None, *, request_hidden_read=False):
    """Use a fresh peer per test. Only the client executes the optional read."""
    path = str(file_path) if tool and file_path is not None else None
    if request_hidden_read and not tool:
        raise ValueError("hidden read check requires a disposable read fixture")
    if skill and (tool or skill != "modelrelay-test"):
        raise ValueError("expected only the disposable test skill")
    if tool and (not path or len(path) > 4096):
        raise ValueError("tool mode requires a disposable file path")
    with _Server(("127.0.0.1", 0), _Handler) as server:
        server.events = []
        server.pending = set()
        server.file_path = path
        server.request_hidden_read = request_hidden_read
        server.skill = skill
        thread = threading.Thread(target=server.serve_forever, args=(0.05,))
        thread.start()
        try:
            yield SimpleNamespace(
                base_url=f"http://127.0.0.1:{server.server_address[1]}/v1",
                events=server.events,
            )
        finally:
            server.shutdown()
            thread.join()
