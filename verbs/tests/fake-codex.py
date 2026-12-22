#!/usr/bin/env python3
"""Exercise the real stdio MCP server without making model requests."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time

def option(name):
    return Path(sys.argv[sys.argv.index(name) + 1])

prompt = sys.stdin.read()
properties = json.loads(option("--output-schema").read_text())["properties"]
config = dict(arg.split("=", 1) for arg in sys.argv if arg.startswith("mcp_servers."))
mode = os.environ.get("SCENARIO", "")
response = {"approved": True, "reason": "checked"}
if config:
    kind = "edit"
elif "verbs" in properties:
    kind = "discover"
elif "examples" in properties:
    kind = "examples"
else:
    kind = "review"
with open("calls", "a") as log:
    print(kind, file=log)

if kind == "edit":
    exe = json.loads(config["mcp_servers.verbgen.command"])
    args = json.loads(config["mcp_servers.verbgen.args"])
    with subprocess.Popen([exe, *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as mcp:
        def send(method, **params):
            request = dict(jsonrpc="2.0", id=1, method=method, params=params)
            print(json.dumps(request), file=mcp.stdin, flush=True)
            return json.loads(mcp.stdout.readline())["result"]

        def call(name, **arguments):
            result = send("tools/call", name=name, arguments=arguments)
            assert not result.get("isError"), result
            return json.loads(result["content"][0]["text"])

        send("initialize")
        assert "correct" in [t["name"] for t in send("tools/list")["tools"]]
        if mode == "resume":
            assert call("read_draft")["conjugations"]["participle"] == "abierto"
        if mode == "repair":
            assert "fix this gloss" in prompt
        call("correct", tense="participle", subject="", spelling="abierto")
        if mode == "pause":
            Path("saved").touch()
            for _ in range(500):
                if Path("resumed").exists():
                    break
                time.sleep(0.02)
            else:
                sys.exit(1)
            late = send("tools/call", name="correct", arguments=dict(
                tense="participle", subject="", spelling="abrido"))
            assert late["isError"]
            Path("stale-blocked").touch()
            sys.exit(0)
        call("add_gloss", english="to open")
        call("add_gloss", english="to open")
elif kind == "discover":
    response = {"verbs": ["abrir"]}
elif kind == "examples":
    response = {"examples": [dict(full=s, english=e, subject="yo") for s, e in [
        ("Abro la puerta.", "I open the door."),
        ("Abro la ventana.", "I open the window."),
        ("Abro la caja.", "I open the box."),
        ("Abro la tienda.", "I open the store."),
        ("Abro el sobre.", "I open the envelope."),
    ]]}
elif mode == "review-failure":
    sys.exit(4)
elif mode == "reject":
    response = {"approved": False, "reason": "fix this gloss"}
else:
    assert "abierto" in prompt or "____" in prompt
option("--output-last-message").write_text(json.dumps(response))
