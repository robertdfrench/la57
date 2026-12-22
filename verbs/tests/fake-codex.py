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
if "rows" in properties:
    kind = "review"
elif config:
    kind = "edit"
elif "verbs" in properties:
    kind = "discover"
elif "examples" in properties:
    kind = "examples"
else:
    kind = "review"
with open("calls", "a") as log:
    print(kind, file=log)

if config:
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
        names = {t["name"] for t in send("tools/list")["tools"]}
        if kind == "review":
            assert names == {"correct_example", "read_draft"}
            if mode == "review-failure":
                sys.exit(4)
            response["rows"] = []
            pending = properties["rows"]["items"]["enum"]
            if mode in ("row-fix", "row-reject", "row-resume", "row-interrupt"):
                rows = call("read_draft")["examples"]
                replacement = dict(row=2, full="Abro el portón.", english="I open the gate.", subject="yo")
                if pending == [2]:
                    locked = dict(replacement, row=1)
                    assert send("tools/call", name="correct_example", arguments=locked)["isError"]
                if mode == "row-reject":
                    response = dict(approved=False, rows=[2], reason="fix second row")
                elif rows[1]["full"] != replacement["full"]:
                    if mode == "row-resume":
                        assert pending == [2] and "fix second row" in prompt
                    invalid = dict(replacement, full="Cierro el portón.")
                    assert send("tools/call", name="correct_example", arguments=invalid)["isError"]
                    assert call("read_draft")["examples"] == rows
                    assert call("correct_example", **replacement)["checked"]["blanked"] == "____ el portón."
                    if mode == "row-interrupt":
                        sys.exit(4)
                elif mode != "row-interrupt":
                    assert pending == [2]
                    assert "____ el portón." in prompt
        else:
            assert "correct_example" not in names
            if mode == "resume":
                assert call("read_draft")["conjugations"]["participle"] == "abierto"
            if mode == "ignore-conflict":
                assert "abierto" in prompt and "verified-forms.tsv" in prompt
            elif "correct" in names:
                call("correct", tense="participle", subject="", spelling="abierto")
            else:
                assert "fix this gloss" in prompt
                assert send("tools/call", name="correct", arguments=dict(
                    tense="participle", subject="", spelling="abrido"))["isError"]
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
            if "add_gloss" in names:
                call("add_gloss", english="to open")
                call("add_gloss", english="to open")
            else:
                assert "fix this form" in prompt or "verified-forms.tsv" in prompt
                assert send("tools/call", name="remove_gloss", arguments=dict(english="to open"))["isError"]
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
    if mode == "row-fix":
        response["examples"][1]["full"] = "Cierro la ventana."
else:
    assert set(properties) <= {"forms", "glosses"}
    response = {k: dict(approved=True, reason="checked") for k in properties}
    if mode == "reject" or (mode == "retry-gloss" and "forms" in properties):
        response["glosses"] = dict(approved=False, reason="fix this gloss")
    if mode == "retry-forms" and "glosses" in properties:
        response["forms"] = dict(approved=False, reason="fix this form")
    if "forms" not in properties:
        assert "abierto" not in prompt
    if "glosses" not in properties:
        assert "to open" not in prompt
option("--output-last-message").write_text(json.dumps(response))
