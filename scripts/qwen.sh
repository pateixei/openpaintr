#!/usr/bin/env bash
set -euo pipefail

# Local Qwen (Polystrata) switch and task runner for OpenPaintR development.
# Default mode is `auto`, which enables local Qwen whenever Polystrata is
# listening on http://localhost:8091 (e.g., toggled via its desktop icon).

CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/openpaintr-dev"
CONFIG_FILE="$CONFIG_DIR/qwen.json"

usage() {
  cat <<'EOF'
Usage: scripts/qwen.sh <command> [args]

Commands:
  auto [--all | task1,task2,...]   Follow Polystrata availability automatically (default)
  on [task1,task2,...]             Force ON (still requires Polystrata running to execute)
  off                              Force OFF (disables all local Qwen delegation)
  set-endpoint <url>               Set Polystrata OpenAI-compatible base URL (default: http://localhost:8091)
  set-model <id|auto>              Set model ID or 'auto' to pick the active Polystrata model
  status                           Show switch state, live server status, and allowed tasks
  is-enabled [task-type]           Exit 0 if enabled (and task-type is allowed), 1 otherwise
  agent <task-type> [options]      Run autonomous Freehand session on Polystrata + quality-gate loop
  session <task-type> [options]    Like agent, over ACP: shows each step and accepts steer and stop
  steer [--prompt|--prompt-file]   Correct the session running in this worktree; it keeps its context
  stop                             Cancel the session running in this worktree
  run|ask <task-type> [options]    Send a single text prompt to Polystrata and print the response

Valid task types:
  i18n, scaffold-effect, unit-tests, docs, pr-triage

Agent and session options:
  --prompt <text>                  Task instruction (reads stdin when omitted)
  --prompt-file <path>             Read task instruction from file
  --effort <level>                 Freehand reasoning effort: none|low|medium|high|xhigh|max (default: medium)
  --max-retries <n>                Self-repair iterations on quality-gate failure (default: 2)
  --allow-protected                Forward --allow-protected to scripts/quality-gate.sh
  --skip-tests                     Forward --skip-tests to scripts/quality-gate.sh

Session options:
  --mcp <name=command>             Give the session a stdio MCP server (repeatable)
  --max-minutes <n>                Stop the session's turns after this time (default: 60)

Run options:
  --system <text>                  System instruction
  --file <path>                    Prepend file contents as context (repeatable)
  --prompt <text>                  User prompt (reads stdin when omitted)
  --prompt-file <path>             Read user prompt from file
  --max-tokens <n>                 Max completion tokens (default: 4096)
  --temperature <f>                Sampling temperature (default: 0.2)
EOF
}

ensure_config() {
  python3 - "$CONFIG_FILE" <<'PY'
import json, os, sys
path = sys.argv[1]
os.makedirs(os.path.dirname(path), exist_ok=True)
default = {
    "mode": "auto",
    "endpoint": "http://localhost:8091",
    "model": "auto",
    "allowed_tasks": ["i18n", "scaffold-effect", "unit-tests", "docs", "pr-triage"],
}
if not os.path.exists(path):
    with open(path, "w", encoding="utf-8") as f:
        json.dump(default, f, indent=2)
        f.write("\n")
PY
}

CMD="${1:-status}"
if [[ $# -gt 0 ]]; then
  shift
fi

case "$CMD" in
  -h|--help|help)
    usage
    exit 0
    ;;
esac

ensure_config

case "$CMD" in
  auto|on|off|set-endpoint|set-model)
    python3 - "$CONFIG_FILE" "$CMD" "$@" <<'PY'
import json, sys

path, cmd, *args = sys.argv[1:]
VALID_TASKS = ["i18n", "scaffold-effect", "unit-tests", "docs", "pr-triage"]

with open(path, "r", encoding="utf-8") as f:
    cfg = json.load(f)

def parse_tasks(raw):
    if raw == "--all":
        return list(VALID_TASKS)
    tasks = [t.strip() for t in raw.split(",") if t.strip()]
    bad = [t for t in tasks if t not in VALID_TASKS]
    if bad:
        sys.stderr.write(f"error: unknown task types {bad}; valid: {VALID_TASKS}\n")
        sys.exit(2)
    return tasks

if cmd == "auto":
    cfg["mode"] = "auto"
    if args:
        cfg["allowed_tasks"] = parse_tasks(args[0])
elif cmd == "on":
    cfg["mode"] = "on"
    if args:
        cfg["allowed_tasks"] = parse_tasks(args[0])
elif cmd == "off":
    cfg["mode"] = "off"
elif cmd == "set-endpoint":
    if not args:
        sys.stderr.write("error: set-endpoint requires a URL\n")
        sys.exit(2)
    cfg["endpoint"] = args[0].rstrip("/")
elif cmd == "set-model":
    if not args:
        sys.stderr.write("error: set-model requires a model ID or 'auto'\n")
        sys.exit(2)
    cfg["model"] = args[0]

with open(path, "w", encoding="utf-8") as f:
    json.dump(cfg, f, indent=2)
    f.write("\n")
PY
    if [[ "$CMD" != "status" ]]; then
      "$0" status || true
    fi
    ;;

  status|is-enabled)
    python3 - "$CONFIG_FILE" "$CMD" "${1:-}" <<'PY'
import json, sys, urllib.error, urllib.request

path, cmd, task = sys.argv[1:]
with open(path, "r", encoding="utf-8") as f:
    cfg = json.load(f)

endpoint = cfg.get("endpoint", "http://localhost:8091").rstrip("/")
mode = cfg.get("mode", "auto")
model_cfg = cfg.get("model", "auto")
allowed = cfg.get("allowed_tasks", [])

def probe(endpoint_url):
    try:
        with urllib.request.urlopen(f"{endpoint_url}/v1/models", timeout=1.0) as resp:
            data = json.loads(resp.read().decode("utf-8"))
            models = [m.get("id") for m in data.get("data", []) if m.get("id")]
            return True, models
    except urllib.error.HTTPError as e:
        if e.code in (404, 405):
            try:
                with urllib.request.urlopen(f"{endpoint_url}/health", timeout=1.0) as resp:
                    return resp.status < 500, []
            except Exception:
                return False, []
        return False, []
    except Exception:
        return False, []

reachable, models = probe(endpoint)
effective_on = mode in ("auto", "on") and reachable
resolved_model = (models[0] if models else "unresolved") if model_cfg == "auto" else model_cfg

if cmd == "status":
    print(f"config:    {path}")
    print(f"mode:      {mode}")
    print(f"endpoint:  {endpoint} ({'reachable' if reachable else 'stopped'})")
    print(f"model:     {resolved_model} (configured: {model_cfg})")
    print(f"effective: {'ON' if effective_on else 'OFF'}")
    print(f"tasks:     {', '.join(allowed) if allowed else '(none)'}")
    sys.exit(0 if effective_on else 1)

# is-enabled
if not effective_on:
    sys.exit(1)
if task and task not in allowed:
    sys.exit(1)
sys.exit(0)
PY
    ;;

  agent)
    TASK_TYPE="${1:?agent requires <task-type>}"
    shift
    SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
    read -r -d '' PY_SCRIPT <<'PY' || true
import argparse, json, os, shutil, subprocess, sys, urllib.request

cfg_path, script_dir, task_type = sys.argv[1:4]
parser = argparse.ArgumentParser(prog="qwen.sh agent")
parser.add_argument("--prompt", default=None)
parser.add_argument("--prompt-file", default=None)
parser.add_argument(
    "--effort",
    default="medium",
    choices=["none", "low", "medium", "high", "xhigh", "max"],
)
parser.add_argument("--max-retries", type=int, default=2)
parser.add_argument("--allow-protected", action="store_true")
parser.add_argument("--skip-tests", action="store_true")
args = parser.parse_args(sys.argv[4:])

if not shutil.which("freehand"):
    sys.stderr.write("error: 'freehand' CLI is not installed on PATH.\n")
    sys.exit(1)

with open(cfg_path, "r", encoding="utf-8") as f:
    cfg = json.load(f)

mode = cfg.get("mode", "auto")
endpoint = cfg.get("endpoint", "http://localhost:8091").rstrip("/")
model_cfg = cfg.get("model", "auto")
allowed = cfg.get("allowed_tasks", [])

if mode == "off":
    sys.stderr.write("error: Qwen is switched off (enable with 'scripts/qwen.sh auto' or 'scripts/qwen.sh on').\n")
    sys.exit(1)
if task_type not in allowed:
    sys.stderr.write(f"error: task type '{task_type}' is not in allowed_tasks ({allowed}).\n")
    sys.exit(1)

try:
    with urllib.request.urlopen(f"{endpoint}/v1/models", timeout=1.5) as resp:
        data = json.loads(resp.read().decode("utf-8"))
        models = [m.get("id") for m in data.get("data", []) if m.get("id")]
except Exception as exc:
    sys.stderr.write(f"error: Polystrata is unreachable at {endpoint} ({exc}).\n")
    sys.exit(1)

model_id = models[0] if (model_cfg == "auto" and models) else model_cfg
if not model_id or model_id == "auto":
    sys.stderr.write(f"error: could not resolve model ID from {endpoint}/v1/models.\n")
    sys.exit(1)

if args.prompt_file is not None:
    with open(args.prompt_file, "r", encoding="utf-8") as pf:
        task_prompt = pf.read()
elif args.prompt is not None:
    task_prompt = args.prompt
else:
    task_prompt = sys.stdin.read()

if not task_prompt.strip():
    sys.stderr.write("error: empty task prompt.\n")
    sys.exit(2)

# Isolate environment so Freehand strictly talks to local Polystrata and cannot
# accidentally fall back to OpenRouter or another cloud credential.
fh_env = os.environ.copy()
fh_env.pop("OPENROUTER_API_KEY", None)
fh_env.pop("OPENAI_API_KEY", None)
fh_env.pop("ANTHROPIC_API_KEY", None)

fh_base_cmd = [
    "freehand",
    "--provider", "openai-chat",
    "--api-base", f"{endpoint}/v1",
    "--model", model_id,
    "--effort", args.effort,
]

initial_prompt = (
    f"[OpenPaintR delegated task: {task_type}]\n"
    "Rules:\n"
    "- Work only within the repository in the current working directory.\n"
    "- Never weaken tests/architecture.rs, golden tests, deny.toml, AGENTS.md, or docs/architecture.md.\n"
    "- Never use unsafe, #[ignore], #[allow(...)], todo!(), dbg!(), or .unwrap()/.expect() in non-test code.\n"
    "- Do not commit, switch branches, or push, even where AGENTS.md asks for WIP commits: "
    "leave your changes uncommitted for review.\n\n"
    f"{task_prompt.strip()}\n"
)

def head():
    return subprocess.run(
        ["git", "rev-parse", "HEAD"], capture_output=True, text=True, check=True
    ).stdout.strip()

# The gate also covers what was committed since this point, so that a commit made
# by the agent does not escape it.
start = head()

print(f"==> [agent] Running Freehand with {model_id} @ {endpoint}/v1 (task={task_type}, effort={args.effort})")
res = subprocess.run(fh_base_cmd + ["-p", "-"], input=initial_prompt, text=True, env=fh_env)
if res.returncode != 0:
    sys.stderr.write(f"error: freehand exited with code {res.returncode}.\n")
    sys.exit(res.returncode)

gate_cmd = [os.path.join(script_dir, "quality-gate.sh"), "--task", task_type, "--base", start]
if args.allow_protected:
    gate_cmd.append("--allow-protected")
if args.skip_tests:
    gate_cmd.append("--skip-tests")

def unchanged():
    wt = subprocess.run(["git", "status", "--porcelain"], capture_output=True, text=True, check=True)
    return not wt.stdout.strip() and head() == start

# Retrying an empty result pushes the model to invent work, so hand it back instead.
if task_type != "pr-triage" and unchanged():
    sys.stderr.write("ESCALATE: no file changes; read the agent's answer and fix the task prompt.\n")
    sys.exit(1)

for attempt in range(args.max_retries + 1):
    gate_ok = True
    gate_output = ""
    if task_type != "pr-triage" and unchanged():
        gate_ok = False
        gate_output = (
            "FAIL [agent]: working tree has no file changes; "
            "you must create/edit the required repository files before finishing."
        )
    if gate_ok:
        gate = subprocess.run(gate_cmd, capture_output=True, text=True)
        if gate.returncode == 0:
            sys.stdout.write(gate.stdout)
            print(f"PASS: quality-gate succeeded after {attempt} retry(ies).")
            sys.exit(0)
        gate_output = (gate.stdout + "\n" + gate.stderr).strip()
    sys.stderr.write(gate_output + "\n")
    if attempt >= args.max_retries:
        sys.stderr.write(
            f"ESCALATE: quality-gate still failing after {args.max_retries} retry(ies); hand off to frontier model.\n"
        )
        sys.exit(1)
    repair_prompt = (
        f"scripts/quality-gate.sh failed (retry {attempt + 1}/{args.max_retries}). "
        "Fix ONLY these reported failures without modifying protected files or adding #[allow]/#[ignore]/unsafe:\n\n"
        f"{gate_output[-12000:]}\n"
    )
    print(f"==> [agent] Self-repair retry {attempt + 1}/{args.max_retries}")
    res = subprocess.run(fh_base_cmd + ["-c", "-p", "-"], input=repair_prompt, text=True, env=fh_env)
    if res.returncode != 0:
        sys.stderr.write(f"error: freehand retry exited with code {res.returncode}.\n")
        sys.exit(res.returncode)
PY
    exec python3 -c "$PY_SCRIPT" "$CONFIG_FILE" "$SCRIPT_DIR" "$TASK_TYPE" "$@"
    ;;

  session|steer|stop)
    SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
    exec python3 "$SCRIPT_DIR/qwen_session.py" "$CONFIG_FILE" "$SCRIPT_DIR" "$CMD" "$@"
    ;;

  run|ask)
    TASK_TYPE="${1:?run requires <task-type>}"
    shift
    read -r -d '' PY_SCRIPT <<'PY' || true
import argparse, json, sys, urllib.error, urllib.request

cfg_path = sys.argv[1]
task_type = sys.argv[2]

parser = argparse.ArgumentParser(prog="qwen.sh run")
parser.add_argument("--system", default="You are a precise Rust software engineer working on OpenPaintR.")
parser.add_argument("--file", action="append", default=[])
parser.add_argument("--prompt", default=None)
parser.add_argument("--prompt-file", default=None)
parser.add_argument("--max-tokens", type=int, default=4096)
parser.add_argument("--temperature", type=float, default=0.2)
args = parser.parse_args(sys.argv[3:])

with open(cfg_path, "r", encoding="utf-8") as f:
    cfg = json.load(f)

mode = cfg.get("mode", "auto")
endpoint = cfg.get("endpoint", "http://localhost:8091").rstrip("/")
model_cfg = cfg.get("model", "auto")
allowed = cfg.get("allowed_tasks", [])

if mode == "off":
    sys.stderr.write("error: Qwen is switched off (enable with 'scripts/qwen.sh auto' or 'scripts/qwen.sh on').\n")
    sys.exit(1)
if task_type not in allowed:
    sys.stderr.write(f"error: task type '{task_type}' is not in allowed_tasks ({allowed}).\n")
    sys.exit(1)

try:
    with urllib.request.urlopen(f"{endpoint}/v1/models", timeout=1.5) as resp:
        data = json.loads(resp.read().decode("utf-8"))
        models = [m.get("id") for m in data.get("data", []) if m.get("id")]
except Exception as exc:
    sys.stderr.write(f"error: Polystrata is unreachable at {endpoint} ({exc}).\n")
    sys.exit(1)

model_id = models[0] if (model_cfg == "auto" and models) else model_cfg
if not model_id or model_id == "auto":
    sys.stderr.write(f"error: could not resolve model ID from {endpoint}/v1/models.\n")
    sys.exit(1)

if args.prompt_file is not None:
    with open(args.prompt_file, "r", encoding="utf-8") as pf:
        user_prompt = pf.read()
elif args.prompt is not None:
    user_prompt = args.prompt
else:
    user_prompt = sys.stdin.read()

if not user_prompt.strip():
    sys.stderr.write("error: empty task prompt.\n")
    sys.exit(2)

if args.file:
    parts = []
    for fpath in args.file:
        with open(fpath, "r", encoding="utf-8") as fh:
            parts.append(f"=== FILE: {fpath} ===\n{fh.read()}\n")
    parts.append(user_prompt)
    user_prompt = "\n".join(parts)

payload = {
    "model": model_id,
    "messages": [
        {"role": "system", "content": args.system},
        {"role": "user", "content": user_prompt},
    ],
    "max_tokens": args.max_tokens,
    "temperature": args.temperature,
}
req = urllib.request.Request(
    f"{endpoint}/v1/chat/completions",
    data=json.dumps(payload).encode("utf-8"),
    headers={"Content-Type": "application/json"},
    method="POST",
)
try:
    with urllib.request.urlopen(req, timeout=300) as resp:
        out = json.loads(resp.read().decode("utf-8"))
except urllib.error.HTTPError as exc:
    sys.stderr.write(f"error: Polystrata returned HTTP {exc.code}: {exc.read().decode('utf-8', 'replace')}\n")
    sys.exit(1)

content = out["choices"][0]["message"]["content"]
sys.stdout.write(content)
if not content.endswith("\n"):
    sys.stdout.write("\n")
PY
    exec python3 -c "$PY_SCRIPT" "$CONFIG_FILE" "$TASK_TYPE" "$@"
    ;;

  *)
    echo "Unknown command: $CMD" >&2
    usage >&2
    exit 2
    ;;
esac
