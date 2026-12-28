"""Independent single-port WebSocket/HTTP backend for supervised CLI acceptance."""
import json
import socket
import socketserver
import threading
import time
from contextlib import contextmanager

from native_inspection import finish_handshake, read_frame, send_frame, profile, PREDICTION

EVENTS = (b'data: {"choices":[{"delta":{"reasoning_content":"step"}}]}\n\n'
          b'data: {"choices":[{"delta":{"tool_calls":[{"id":"call_7","index":0}]}}]}\n\n'
          b'data: {"choices":[{"finish_reason":"tool_calls"}],"usage":{"total_tokens":5}}\n\n'
          b'data: [DONE]\n\n')


def fields(kv):
    values = {f["key"]: f["value"] for f in kv["fields"]}
    assert len(values) == len(kv["fields"]) == 40
    return json.dumps(values, sort_keys=True)


def parallel_profile(layers=17):
    p = profile("developer")
    p.update(context=131072, max_parallel=2, unified_kv_cache=True)
    for item in p["settings"]["load"]["fields"]:
        if item["key"] == "llm.load.contextLength":
            item["value"] = 131072
        if item["key"] == "llm.load.numCpuExpertLayersRatio":
            item["value"] = layers / 41
        if item["key"] == "llm.load.numParallelSessions":
            item["value"] = 2
    return p


class Peer(socketserver.ThreadingTCPServer):
    daemon_threads = True

    def __init__(self):
        super().__init__(("127.0.0.1", 0), Handler)
        self.info = None
        self.model_key = "synthetic/model"
        self.prediction = PREDICTION
        self.load = None
        self.calls = []
        self.ids = []
        self.errors = []
        self.sessions = 0  # Continuous /llm lifecycle sessions only
        self.catalog_sessions = 0
        self.catalog_queries = 0
        self.layers = 17
        self.catalog = lambda: [dict(type="llm", modelKey=self.model_key, deviceIdentifier=None)]
        self.fault = ""
        self.release = threading.Event()
        self.disconnect = threading.Event()
        self.stream_body = EVENTS
        self.chat_reply = None
        self.response_chunks = None
        self.load_delay = 0
        self.parallel = False
        self.processing_sequence = []

    def handle_error(self, request, client_address):
        import sys
        self.errors.append(sys.exc_info()[1])


class Handler(socketserver.StreamRequestHandler):
    timeout = 15

    def handle(self):
        try:
            if self.connection.recv(1, socket.MSG_PEEK) == b"G":
                self.native()
            else:
                self.http()
        except (ConnectionResetError, BrokenPipeError, ConnectionAbortedError):
            pass

    def native(self):
        s = self.server
        line = self.rfile.readline(4096)
        if line == b"GET /system HTTP/1.1\r\n":
            s.catalog_sessions += 1
            finish_handshake(self.connection, self.rfile, "")
            seq = 0
            while self.rfile.peek(1):
                req = read_frame(self.rfile)
                assert req == dict(type="rpcCall", endpoint="listDownloadedModels", callId=seq)
                s.catalog_queries += 1
                send_frame(self.connection, dict(type="rpcResult", callId=seq, result=s.catalog()))
                seq += 1
            return
        s.sessions += 1
        assert line == b"GET /llm HTTP/1.1\r\n"
        finish_handshake(self.connection, self.rfile, "")
        seq = 0
        while self.rfile.peek(1):
            if self.rfile.peek(1)[0] == 136:
                return
            req = read_frame(self.rfile)
            op = req["endpoint"]
            s.calls.append(op)
            if s.disconnect.is_set():
                return
            idx = seq
            seq += 1
            if op == "loadModel":
                assert not s.info and req["channelId"] == idx
                p = req["creationParameter"]
                assert p["modelKey"] == s.model_key
                assert p["identifier"] and p["identifier"] not in s.ids
                s.ids.append(p["identifier"])
                layer, = p["loadConfigStack"]["layers"]
                assert layer["layerName"] == "apiOverride"
                s.load = layer["config"]
                developer = parallel_profile(s.layers) if s.parallel else profile("developer")
                assert fields(s.load) in (fields(profile("architect")["settings"]["load"]),
                                          fields(developer["settings"]["load"]))
                s.info = dict(type="llm", modelKey=p["modelKey"], identifier=p["identifier"],
                              instanceReference=f"resident-{idx}", deviceIdentifier=None)
                if s.load_delay:
                    time.sleep(s.load_delay)
                if s.fault == "lost-load":
                    return
                for message in [dict(type="resolved", info={"modelKey": p["modelKey"]}),
                                dict(type="progress", progress=0.5),
                                dict(type="success", info=s.info)]:
                    send_frame(self.connection, dict(type="channelSend", channelId=idx,
                                                     message=message))
                send_frame(self.connection, dict(type="channelClose", channelId=idx))
                continue
            assert req["type"] == "rpcCall" and req["callId"] == idx
            reply = dict(type="rpcResult", callId=idx)
            if op == "listLoaded":
                reply["result"] = [s.info] if s.info else []
            elif op == "unloadModel":
                assert req["parameter"] == {"identifier": s.info["identifier"]}
                assert s.info["identifier"] in s.ids
                s.info = None
                if s.fault == "lost-unload":
                    return
            else:
                param = dict(specifier=dict(type="instanceReference",
                                            instanceReference=s.info["instanceReference"]))
                if op == "getInstanceProcessingState":
                    param["throwIfNotFound"] = True
                    if s.processing_sequence:
                        st, q = s.processing_sequence.pop(0)
                        reply["result"] = dict(status=st, queued=q)
                    else:
                        reply["result"] = dict(
                            status="generating" if s.fault == "busy" else "idle",
                            queued=int(s.fault == "queued"),
                        )
                elif op == "getLoadConfig":
                    reply["result"] = s.load
                elif op == "getBasePredictionConfig":
                    reply["result"] = {"fields": []} if s.fault == "drift" else s.prediction
                else:
                    raise AssertionError("unexpected operation")
                assert req["parameter"] == param
            send_frame(self.connection, reply)

    def http(self):
        s = self.server
        assert self.rfile.readline(512) == b"POST /v1/chat/completions HTTP/1.1\r\n"
        headers = {}
        while (line := self.rfile.readline(4096)) != b"\r\n":
            name, value = line.split(b":", 1)
            headers[name.lower()] = value.strip()
        assert b"authorization" not in headers
        req = json.loads(self.rfile.read(int(headers[b"content-length"])))
        assert req["model"] == s.info["identifier"]
        s.calls.append("inference")
        context = json.loads(fields(s.load))["llm.load.contextLength"]
        stream = req.get("stream", False)
        choice = dict(index=0, finish_reason="stop", message=dict(role="assistant", content="ok"))
        body = s.stream_body if stream else json.dumps(dict(context=context, choices=[choice])).encode()
        if s.chat_reply is not None:
            body = s.chat_reply(req, context)
        if s.fault == "empty-finish":
            body = b'data: [DONE]\n\n'
        if s.fault == "no-result":
            body = b'{"choices":[{}]}'
        if s.fault == "incomplete":
            body = EVENTS.split(b"data: [DONE]")[0]
        mime = "text/event-stream" if stream else "application/json"
        status = "200 OK"
        if s.fault == "error":
            status, body = "429 Too Many Requests", b'{"error":"busy"}'
        self.wfile.write((f"HTTP/1.1 {status}\r\nContent-Type: {mime}\r\n"
                          f"Content-Length: {len(body)}\r\nConnection: close\r\n\r\n").encode())
        if s.response_chunks is not None:
            chunks = s.response_chunks
            assert b"".join(data for _, data in chunks) == body
            for delay, data in chunks:
                time.sleep(delay)
                self.wfile.write(data)
            return
        self.wfile.write(body[:17])
        if s.fault == "hold":
            assert s.release.wait(10)
        self.wfile.write(body[17:])


@contextmanager
def backend():
    with Peer() as peer:
        thread = threading.Thread(target=peer.serve_forever, args=(.02,), daemon=True)
        thread.start()
        try:
            yield peer
        finally:
            peer.release.set()
            peer.shutdown()
            thread.join(2)
            if peer.errors:
                raise peer.errors[0]
