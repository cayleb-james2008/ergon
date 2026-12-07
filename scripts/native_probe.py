#!/usr/bin/env python3
"""How the real model answers when the agent's tools are sent as real tool definitions: reply shapes, parallel
calls, thinking text that must come back, streaming pieces. Prints what it saw; never the key.

    OPENCODE_API_KEY=... python3 scripts/native_probe.py [model]
"""
import json, os, sys, time, urllib.request

BASE = "https://opencode.ai/inference/go/openai/v1/chat/completions"
MODEL = sys.argv[1] if len(sys.argv) > 1 else "deepseek-v4.1-flash"
KEY = os.environ["OPENCODE_API_KEY"].strip()
FILES = {"jan.csv": "vendor,amount\nAcme,200.00\nBolt Supply,75.50\nAcme,150.00\nCedar Freight,410.25\n",
         "feb.csv": "vendor,amount\nBolt Supply,124.50\nAcme,99.99\nCedar Freight,89.75\n"}


def fn(name, doc, props):
    return {"type": "function", "function": {"name": name, "description": doc,
            "parameters": {"type": "object", "properties": props, "additionalProperties": True}}}


TOOLS = [
    fn("list_dir", '{"path": "."} — list files in the workspace.', {"path": {"type": "string"}}),
    fn("read_file", '{"path": "notes.txt"} — read a workspace file.', {"path": {"type": "string"}}),
    fn("write_file", '{"path": "out.txt", "content": "..."} — write a workspace file.', {"path": {"type": "string"}, "content": {"type": "string"}}),
]
SYSTEM = ("You are a personal AI agent for one employee. Finish their digital work with tools. When the whole task is "
          "complete, reply in plain words with the result: no tool call.")


def run_tool(name, args):
    if name == "list_dir":
        return "\n".join(FILES)
    if name == "read_file":
        return FILES.get(args.get("path"), "not found")
    if name == "write_file":
        return "wrote " + str(args.get("path"))
    return "unknown tool " + name


def post(payload, stream):
    req = urllib.request.Request(BASE, json.dumps(payload).encode(), {"Content-Type": "application/json", "Authorization": "Bearer " + KEY, "User-Agent": "Mozilla/5.0", "x-opencode-session": "native-probe"})
    t0 = time.time()
    try:
        resp = urllib.request.urlopen(req, timeout=240)
    except urllib.error.HTTPError as e:
        return None, f"HTTP {e.code}: {e.read().decode()[:400]}", time.time() - t0
    if not stream:
        return json.loads(resp.read()), None, time.time() - t0
    msg = {"role": "assistant", "content": "", "tool_calls": {}, "reasoning_content": ""}
    usage, finish, chunks = None, None, 0
    for raw in resp:
        line = raw.decode().strip()
        if not line.startswith("data:") or line == "data: [DONE]":
            continue
        ch = json.loads(line[5:])
        usage = ch.get("usage") or usage
        if not ch.get("choices"):
            continue
        chunks += 1
        d = ch["choices"][0].get("delta", {})
        finish = ch["choices"][0].get("finish_reason") or finish
        msg["content"] += d.get("content") or ""
        msg["reasoning_content"] += d.get("reasoning_content") or ""
        for tc in d.get("tool_calls") or []:
            e = msg["tool_calls"].setdefault(tc.get("index", 0), {"id": tc.get("id"), "type": "function", "function": {"name": "", "arguments": ""}})
            e["id"] = e["id"] or tc.get("id")
            e["function"]["name"] += tc.get("function", {}).get("name") or ""
            e["function"]["arguments"] += tc.get("function", {}).get("arguments") or ""
    msg["tool_calls"] = [msg["tool_calls"][i] for i in sorted(msg["tool_calls"])]
    return {"choices": [{"message": msg, "finish_reason": finish}], "usage": usage, "chunks": chunks}, None, time.time() - t0


def scenario(label, task, stream, echo_reasoning=False, extra=None):
    print(f"\n=== {label} (stream={stream}, echo_reasoning={echo_reasoning}, extra={extra})", flush=True)
    messages = [{"role": "system", "content": SYSTEM}, {"role": "user", "content": task}]
    for step in range(1, 9):
        payload = {"model": MODEL, "messages": messages, "tools": TOOLS, "tool_choice": "auto", "temperature": 0.2}
        payload.update(extra or {})
        if stream:
            payload["stream"] = True
            payload["stream_options"] = {"include_usage": True}
        out, err, secs = post(payload, stream)
        if err:
            print(f"step {step}: {err}")
            return
        m = out["choices"][0]["message"]
        u = out.get("usage") or {}
        calls = m.get("tool_calls") or []
        print(f"step {step}: {secs:.1f}s finish={out['choices'][0].get('finish_reason')} content={json.dumps((m.get('content') or '')[:160])} "
              f"reasoning_chars={len(m.get('reasoning_content') or '')} calls={[(c['function']['name'], c['function']['arguments'][:120]) for c in calls]} "
              f"usage={ {k: u.get(k) for k in ('prompt_tokens', 'completion_tokens', 'prompt_cache_hit_tokens', 'prompt_tokens_details')} }", flush=True)
        if not calls:
            return
        keep = {"role": "assistant", "content": m.get("content") or None, "tool_calls": calls}
        if echo_reasoning and m.get("reasoning_content"):
            keep["reasoning_content"] = m["reasoning_content"]
        messages.append(keep)
        for c in calls:
            try:
                args = json.loads(c["function"]["arguments"] or "{}")
            except ValueError:
                args = {}
            messages.append({"role": "tool", "tool_call_id": c["id"], "content": run_tool(c["function"]["name"], args)})


TASK = "Total the amounts per vendor across jan.csv and feb.csv and save the result as vendor-totals.csv."
for stream in (False, True):
    scenario("vendor totals", TASK, stream)
scenario("vendor totals, thinking echoed back", TASK, True, echo_reasoning=True)
scenario("two reads at once", "Read jan.csv and feb.csv, then tell me in one sentence which has more rows.", True)
scenario("no tool needed", "In one sentence: what does net-30 mean on an invoice?", True)
scenario("thinking off", TASK, True, extra={"reasoning_effort": "none"})
