"""Synchronous client for Rechrom's opt-in CDP transport (websockets >= 14)."""
import json
import threading
import time
import urllib.request

from websockets.sync.client import connect


class RechromCDP:
    def __init__(self, base: str):
        with urllib.request.urlopen(base.rstrip("/") + "/json/list", timeout=10) as response:
            target = next(t for t in json.load(response) if t["type"] == "page")
        self.socket = connect(target["webSocketDebuggerUrl"], max_size=None, close_timeout=2)
        self.lock = threading.Lock()
        self.sequence = 0

    def close(self):
        self.socket.close()

    def send(self, method: str, params: dict | None = None) -> dict:
        # The resize probe's sampler shares this attachment with the main thread.
        with self.lock:
            self.sequence += 1
            self.socket.send(json.dumps({"id": self.sequence, "method": method, "params": params or {}}))
            deadline = time.monotonic() + 60
            result = None
            while True:
                packet = json.loads(self.socket.recv(timeout=max(0, deadline - time.monotonic())))
                if packet.get("id") == self.sequence:
                    if "error" in packet:
                        raise RuntimeError(packet["error"]["message"])
                    result = packet["result"]
                    if "exceptionDetails" in result:
                        raise RuntimeError(result["exceptionDetails"]["text"])
                    if method != "Tracing.end":
                        return result
                # These probes query typed Performance snapshots. Drain the
                # standard event stream without retaining a second trace.
                elif result is not None and packet.get("method") == "Tracing.tracingComplete":
                    return result

    def start_trace(self, categories: list[str]) -> int:
        self.send("Tracing.start", {
            "traceConfig": {"includedCategories": categories, "traceBufferSizeInKb": 196608},
            "transferMode": "ReportEvents",
        })
        return self.send("Performance.status")["active_recording"]
