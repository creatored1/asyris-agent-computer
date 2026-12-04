#!/usr/bin/env python3
"""Asyris ghost agent loop over the agent-computer API.

    python3 demo/agent_loop.py                 # scripted demo on two desktops (mira + kai)
    python3 demo/agent_loop.py --llm "goal"    # real computer-use loop if ANTHROPIC_API_KEY / OPENAI_API_KEY is set

The loop is brain-agnostic: a Brain gets (goal, screenshot, history) and returns
one tool call from demo/tools.json. ScriptedBrain replays fixed steps;
AnthropicBrain / OpenAIBrain ask a model. Screenshots of every step go to proof/.
"""
import argparse, base64, json, os, sys, threading, time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from agentpc import AgentPC, Paused  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
TOOLS = json.loads((Path(__file__).parent / "tools.json").read_text())


# --------------------------------------------------------------- brains ---
class Brain:
    """Return {"tool": name, "args": {...}}; tool "done" ends the loop."""
    def next(self, goal: str, png: bytes, screen: str, history: list) -> dict:
        raise NotImplementedError


class ScriptedBrain(Brain):
    def __init__(self, steps):
        self.steps = list(steps)
    def next(self, goal, png, screen, history):
        return self.steps.pop(0) if self.steps else {"tool": "done", "args": {"summary": "script finished"}}


SYSTEM = ("You are an Asyris ghost operating your own Linux computer. Look at the screenshot, "
          "then call exactly one tool. Use exec for shell work, computer for GUI. Call done when finished.")


class AnthropicBrain(Brain):
    """Minimal Messages-API brain (custom tools, not vendor-specific computer tool). Untested here: no key on the box."""
    def __init__(self, model=os.environ.get("ANTHROPIC_MODEL", "claude-sonnet-4-5")):
        self.key, self.model, self.msgs = os.environ["ANTHROPIC_API_KEY"], model, []
    def next(self, goal, png, screen, history):
        import urllib.request
        img = {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": base64.b64encode(png).decode()}}
        if not self.msgs:
            self.msgs.append({"role": "user", "content": [{"type": "text", "text": f"Goal: {goal}\nScreen: {screen}"}, img]})
        else:
            last = history[-1]
            self.msgs.append({"role": "user", "content": [{"type": "tool_result", "tool_use_id": last["id"],
                              "content": [{"type": "text", "text": json.dumps(last["result"], ensure_ascii=False)[:4000]}, img]}]})
        body = {"model": self.model, "max_tokens": 1024, "system": SYSTEM, "tools": TOOLS, "messages": self.msgs}
        req = urllib.request.Request("https://api.anthropic.com/v1/messages", json.dumps(body).encode(),
                                     {"x-api-key": self.key, "anthropic-version": "2023-06-01", "content-type": "application/json"})
        out = json.loads(urllib.request.urlopen(req, timeout=120).read())
        self.msgs.append({"role": "assistant", "content": out["content"]})
        call = next((c for c in out["content"] if c["type"] == "tool_use"), None)
        if not call:
            return {"tool": "done", "args": {"summary": "".join(c.get("text", "") for c in out["content"])}}
        return {"tool": call["name"], "args": call["input"], "id": call["id"]}


class OpenAIBrain(Brain):
    """Chat Completions brain (works with any OpenAI-compatible endpoint). Untested here: no key on the box."""
    def __init__(self, model=os.environ.get("OPENAI_MODEL", "gpt-4.1")):
        self.key, self.model = os.environ["OPENAI_API_KEY"], model
        self.base = os.environ.get("OPENAI_BASE_URL", "https://api.openai.com/v1")
        self.msgs = [{"role": "system", "content": SYSTEM}]
        self.tools = [{"type": "function", "function": {"name": t["name"], "description": t["description"], "parameters": t["input_schema"]}} for t in TOOLS]
    def next(self, goal, png, screen, history):
        import urllib.request
        url = "data:image/png;base64," + base64.b64encode(png).decode()
        if history:
            last = history[-1]
            self.msgs.append({"role": "tool", "tool_call_id": last["id"], "content": json.dumps(last["result"], ensure_ascii=False)[:4000]})
        self.msgs.append({"role": "user", "content": [{"type": "text", "text": f"Goal: {goal}\nScreen: {screen}. Current screenshot:"}, {"type": "image_url", "image_url": {"url": url}}]})
        body = {"model": self.model, "messages": self.msgs, "tools": self.tools, "tool_choice": "required"}
        req = urllib.request.Request(self.base + "/chat/completions", json.dumps(body).encode(),
                                     {"Authorization": f"Bearer {self.key}", "content-type": "application/json"})
        msg = json.loads(urllib.request.urlopen(req, timeout=120).read())["choices"][0]["message"]
        self.msgs.append(msg)
        call = msg["tool_calls"][0]
        return {"tool": call["function"]["name"], "args": json.loads(call["function"]["arguments"] or "{}"), "id": call["id"]}


# ----------------------------------------------------------------- loop ---
def dispatch(pc: AgentPC, agent: str, tool: str, args: dict):
    if tool == "computer":
        a = dict(args); action = a.pop("action")
        if action == "screenshot":
            return {"ok": True}
        return pc.act(agent, action, **a)
    if tool == "exec":
        return pc.exec(agent, args["cmd"], args.get("timeout_s", 30), args.get("background", False))
    if tool == "open":
        return pc.open(agent, args["app"], args.get("url"))
    raise ValueError(f"unknown tool {tool}")


def run(pc, agent, goal, brain, max_steps=30, settle=0.6, log=print):
    shots = ROOT / "proof"; shots.mkdir(exist_ok=True)
    history = []
    for i in range(max_steps):
        png, screen = pc.screenshot(agent)
        (shots / f"run-{agent}-{i:02d}.png").write_bytes(png)
        step = brain.next(goal, png, screen, history)
        tool, args = step["tool"], step.get("args", {})
        if tool == "done":
            log(f"[{agent}] done: {args.get('summary')}")
            return history
        while True:
            try:
                result = dispatch(pc, agent, tool, args)
                break
            except Paused:
                log(f"[{agent}] paused — the user has control, waiting…")
                time.sleep(1.0)
        log(f"[{agent}] {i:02d} {tool} {json.dumps(args, ensure_ascii=False)} -> {json.dumps(result, ensure_ascii=False)[:160]}")
        history.append({"id": step.get("id"), "tool": tool, "args": args, "result": result})
        time.sleep(settle + (args.get("ms", 0) / 1000 if args.get("action") == "wait" else 0))
    return history


# -------------------------------------------------------- scripted demo ---
def C(action, **kw):
    return {"tool": "computer", "args": {"action": action, **kw}}

MIRA = [  # browser: open a site, click its search field, type Cyrillic, submit
    {"tool": "open", "args": {"app": "browser", "url": "https://ru.wikipedia.org/"}},
    C("wait", ms=6000),
    C("key", keys="Escape"),
    C("click", x=550, y=150),
    C("type", text="Призрак (фольклор)"),
    C("key", keys="enter"),
    C("wait", ms=4000),
    C("scroll", x=640, y=500, direction="down", amount=4),
]
KAI = [  # terminal: open it, type a Cyrillic command, run things via exec
    {"tool": "open", "args": {"app": "terminal"}},
    C("wait", ms=2500),
    C("type", text='echo "Задача от Asyris: проверить машину ✓" && free -m | head -2 && df -h ~ | tail -1'),
    C("key", keys="enter"),
    {"tool": "exec", "args": {"cmd": "whoami; echo DISPLAY=$DISPLAY; uname -sr; nproc; ls ~/Desktop"}},
    {"tool": "exec", "args": {"cmd": "mkdir -p ~/work && echo 'привет из exec' > ~/work/note.txt && cat ~/work/note.txt"}},
    C("type", text="cat ~/work/note.txt"),
    C("key", keys="enter"),
]


def scripted_demo(pc):
    for a in ("mira", "kai"):
        pc.create(a)
    time.sleep(4)
    logs = []
    lock = threading.Lock()
    def log(s):
        with lock:
            print(s, flush=True); logs.append(s)
    th = [threading.Thread(target=run, args=(pc, "mira", "Найти статью про призраков в Википедии", ScriptedBrain(MIRA)), kwargs={"log": log}),
          threading.Thread(target=run, args=(pc, "kai", "Проверить машину в терминале", ScriptedBrain(KAI)), kwargs={"log": log})]
    [t.start() for t in th]; [t.join() for t in th]

    # Take-control: user grabs kai, agent input is refused (423), then handed back.
    pc.control("kai", "user")
    try:
        pc.act("kai", "click", x=10, y=10); log("[kai] ERROR: action went through while paused")
    except Paused as e:
        log(f"[kai] paused check OK: {e}")
    pc.control("kai", "agent")
    log(f"[kai] back to agent: {pc.act('kai', 'cursor_position')}")
    st = pc.status()
    log("status: " + json.dumps({"machine": st["machine"], "desktops": [{k: d[k] for k in ("id", "display", "user", "pss_mb", "processes")} for d in st["desktops"]]}, ensure_ascii=False))
    (ROOT / "proof" / "run-log.txt").write_text("\n".join(logs), encoding="utf-8")


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--llm", metavar="GOAL", help="run a real model loop on desktop --agent")
    ap.add_argument("--agent", default="mira")
    a = ap.parse_args()
    pc = AgentPC()
    if a.llm:
        brain = AnthropicBrain() if os.environ.get("ANTHROPIC_API_KEY") else OpenAIBrain() if os.environ.get("OPENAI_API_KEY") else None
        if not brain:
            sys.exit("No ANTHROPIC_API_KEY / OPENAI_API_KEY in env — run without --llm for the scripted demo.")
        pc.create(a.agent); time.sleep(3)
        run(pc, a.agent, a.llm, brain)
    else:
        scripted_demo(pc)
