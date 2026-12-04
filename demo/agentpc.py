"""Tiny stdlib-only client for the asyris-agentpc API (used by the demo loop)."""
import json, os, urllib.request, urllib.error


class Paused(Exception):
    """The user holds control (HTTP 423) — the agent must wait."""


class AgentPC:
    def __init__(self, base=None, token=None):
        self.base = (base or os.environ.get("AGENTPC_URL", "http://127.0.0.1:8797")).rstrip("/")
        self.token = token or os.environ.get("AGENTPC_TOKEN") or open(
            os.path.join(os.path.dirname(__file__), "..", ".token")).read().strip()

    def _req(self, method, path, body=None, raw=False, timeout=60):
        data = json.dumps(body).encode() if body is not None else None
        r = urllib.request.Request(self.base + path, data=data, method=method)
        r.add_header("Authorization", f"Bearer {self.token}")
        if data is not None:
            r.add_header("Content-Type", "application/json")
        try:
            with urllib.request.urlopen(r, timeout=timeout) as resp:
                payload = resp.read()
                return (payload, dict(resp.headers)) if raw else json.loads(payload or b"{}")
        except urllib.error.HTTPError as e:
            if e.code == 423:
                raise Paused(e.read().decode())
            raise RuntimeError(f"{method} {path} -> {e.code}: {e.read().decode()}") from None

    # lifecycle
    def create(self, agent, width=1280, height=800):
        return self._req("POST", "/agents", {"id": agent, "width": width, "height": height})
    def delete(self, agent, purge=False):
        return self._req("DELETE", f"/agents/{agent}?purge={'true' if purge else 'false'}")
    def status(self):
        return self._req("GET", "/status")

    # perception
    def screenshot(self, agent, max_width=None, fmt="png"):
        q = f"?format={fmt}" + (f"&max_width={max_width}" if max_width else "")
        png, headers = self._req("GET", f"/agents/{agent}/screenshot{q}", raw=True)
        return png, headers.get("X-Screen-Size")

    # actions (same names as the LLM tool schema)
    def act(self, agent, action, **kw):
        return self._req("POST", f"/agents/{agent}/action", {"action": action, **kw})
    def exec(self, agent, cmd, timeout_s=30, background=False):
        return self._req("POST", f"/agents/{agent}/exec", {"cmd": cmd, "timeout_s": timeout_s, "background": background}, timeout=timeout_s + 10)
    def open(self, agent, app, url=None):
        return self._req("POST", f"/agents/{agent}/open", {"app": app, **({"url": url} if url else {})})
    def control(self, agent, holder):
        return self._req("POST", f"/agents/{agent}/control", {"holder": holder})
    def ticket(self, agent):
        return self._req("POST", f"/agents/{agent}/ticket")
