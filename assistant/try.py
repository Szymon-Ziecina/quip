#!/usr/bin/env python3
"""Ask the assistant questions exactly the way Quip should. Uses the Claude plan, so keep it short.
try.py [--web] "question" ["follow-up" ...]      each run is one conversation"""
import json, os, subprocess, sys, time
here = os.path.dirname(os.path.abspath(__file__))
args = sys.argv[1:]; web = "--web" in args; args = [a for a in args if a != "--web"]
cmd = ["claude", "-p", "--model", "haiku", "--system-prompt-file", here + "/system-prompt.txt",
       "--setting-sources", "", "--strict-mcp-config", "--tools", "WebSearch" if web else "",
       "--disable-slash-commands", "--no-session-persistence", "--input-format", "stream-json",
       "--output-format", "stream-json", "--verbose", "--include-partial-messages"]
if web: cmd += ["--allowedTools", "WebSearch"]
env = {k: v for k, v in os.environ.items() if not k.startswith("CLAUDE")}
p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env=env, cwd="/")
for q in args:
    t = time.time(); first = None
    p.stdin.write(json.dumps({"type": "user", "message": {"role": "user", "content": q}}) + "\n"); p.stdin.flush()
    for line in p.stdout:
        d = json.loads(line); e = d.get("event", {})
        if not first and e.get("type") == "content_block_delta" and e["delta"].get("type") == "text_delta": first = time.time() - t
        if d["type"] == "result":
            print(f"> {q}\n  {d.get('result')!r}\n  first text {first or 0:.2f} s, done {time.time() - t:.2f} s"); break
p.stdin.close()
