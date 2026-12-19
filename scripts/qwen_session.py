#!/usr/bin/env python3
"""Steerable local Qwen session over the Agent Client Protocol (ACP).

Called by scripts/qwen.sh, which documents the commands:

  session  runs one task in `freehand acp`, prints each step as it happens,
           then runs scripts/quality-gate.sh and sends failures back to the
           same session.
  steer    stops the current turn of the session running in this worktree and
           continues it with a correction; the session keeps its context.
  stop     cancels the session running in this worktree.

Freehand has no permission requests: it runs commands with the user's access.
The protection is the dedicated worktree and the quality gate, as for `agent`.
"""

import argparse
import hashlib
import json
import os
import queue
import shlex
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request

RULES = """Rules:
- Work only within the repository in the current working directory.
- Never weaken tests/architecture.rs, golden tests, deny.toml, AGENTS.md, or docs/architecture.md.
- Never use unsafe, #[ignore], #[allow(...)], todo!(), dbg!(), or .unwrap()/.expect() in non-test code.
- Do not commit, switch branches, or push, even where AGENTS.md asks for WIP commits: leave your changes uncommitted for review.
"""
MAX_CONTROL_BYTES = 1024 * 1024


class SessionError(Exception):
    """The session cannot go on; the message is for the person who started it."""


class Stopped(Exception):
    """`stop`, a signal, or the time limit ended the session."""


def say(text):
    print(text, flush=True)


def repository_root():
    res = subprocess.run(
        ["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True
    )
    if res.returncode != 0:
        raise SessionError("not inside a git repository")
    return res.stdout.strip()


def socket_path(root):
    """One control socket per worktree, in a directory only the user can open."""
    base = os.environ.get("XDG_RUNTIME_DIR") or os.path.join(
        tempfile.gettempdir(), f"openpaintr-{os.getuid()}"
    )
    folder = os.path.join(base, "openpaintr-qwen")
    os.makedirs(folder, mode=0o700, exist_ok=True)
    info = os.stat(folder)
    if info.st_uid != os.getuid() or info.st_mode & 0o077:
        raise SessionError(f"{folder} must belong to you and be private")
    return os.path.join(folder, hashlib.sha256(root.encode()).hexdigest()[:16] + ".sock")


def read_prompt(args):
    if args.prompt_file is not None:
        with open(args.prompt_file, "r", encoding="utf-8") as f:
            text = f.read()
    elif args.prompt is not None:
        text = args.prompt
    else:
        text = sys.stdin.read()
    if not text.strip():
        raise SessionError("empty prompt")
    return text.strip()


def resolve_model(cfg_path, task):
    """The endpoint and model of the switch, or an error when it does not allow the task."""
    with open(cfg_path, "r", encoding="utf-8") as f:
        cfg = json.load(f)
    endpoint = cfg.get("endpoint", "http://localhost:8091").rstrip("/")
    if cfg.get("mode", "auto") == "off":
        raise SessionError("Qwen is switched off (enable with 'scripts/qwen.sh auto')")
    if task not in cfg.get("allowed_tasks", []):
        raise SessionError(f"task type '{task}' is not in allowed_tasks")
    try:
        with urllib.request.urlopen(f"{endpoint}/v1/models", timeout=1.5) as resp:
            data = json.loads(resp.read().decode("utf-8"))
    except Exception as exc:
        raise SessionError(f"the model server is unreachable at {endpoint} ({exc})") from exc
    models = [m["id"] for m in data.get("data", []) if m.get("id")]
    model = cfg.get("model", "auto")
    if model == "auto":
        if not models:
            raise SessionError(f"could not resolve a model from {endpoint}/v1/models")
        model = models[0]
    return endpoint, model


def parse_mcp(specs):
    servers = []
    for spec in specs:
        name, sep, command = spec.partition("=")
        words = shlex.split(command)
        if not sep or not name or not words:
            raise SessionError(f"--mcp expects NAME=COMMAND [ARGS...], got '{spec}'")
        path = shutil.which(words[0])
        if path is None:
            raise SessionError(f"--mcp {name}: command not found: {words[0]}")
        servers.append(
            {"name": name, "command": os.path.abspath(path), "args": words[1:], "env": []}
        )
    return servers


class Control:
    """Receives `steer` and `stop` from other processes of the same user."""

    def __init__(self, path, events):
        self.path = path
        if os.path.exists(path):
            try:
                request(path, {"command": "ping"})
            except OSError:
                os.unlink(path)  # Left behind by a session that was killed.
            else:
                raise SessionError("a session is already running in this worktree")
        self.server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.server.bind(path)
        os.chmod(path, 0o600)
        self.server.listen(4)
        threading.Thread(target=self._serve, args=(events,), daemon=True).start()

    def _serve(self, events):
        while True:
            try:
                conn, _ = self.server.accept()
            except OSError:
                return
            with conn:
                try:
                    conn.settimeout(5)
                    message = json.loads(receive(conn))
                    if message["command"] in ("steer", "stop"):
                        events.put(("control", message))
                    conn.sendall(b"ok")
                except (OSError, ValueError, KeyError, TypeError):
                    continue

    def close(self):
        self.server.close()
        if os.path.exists(self.path):
            os.unlink(self.path)


def receive(conn):
    data = b""
    while chunk := conn.recv(65536):
        data += chunk
        if len(data) > MAX_CONTROL_BYTES:
            raise ValueError("message too long")
    return data


def request(path, message):
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as conn:
        conn.settimeout(5)
        conn.connect(path)
        conn.sendall(json.dumps(message).encode())
        conn.shutdown(socket.SHUT_WR)
        if receive(conn) != b"ok":
            raise OSError("the session did not accept the message")


class Agent:
    """A `freehand acp` process with one ACP session."""

    def __init__(self, command, root, env, events, deadline):
        self.events = events
        self.deadline = deadline
        self.next_id = 0
        self.session = None
        self.corrections = []  # Steering messages not sent yet.
        self.process = subprocess.Popen(
            command, cwd=root, env=env, text=True, encoding="utf-8",
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        )
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.process.stdout:
            try:
                self.events.put(("agent", json.loads(line)))
            except ValueError:
                say(f"    [agent wrote something that is not JSON] {line.strip()[:200]}")
        self.events.put(("exit", None))

    def _send(self, message):
        try:
            self.process.stdin.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
            self.process.stdin.flush()
        except OSError as exc:
            raise SessionError(f"freehand closed the connection ({exc})") from exc

    def cancel(self):
        self._send({"method": "session/cancel", "params": {"sessionId": self.session}})

    def call(self, method, params):
        """Sends a request and handles every event until its answer."""
        self.next_id += 1
        wanted = self.next_id
        self._send({"id": wanted, "method": method, "params": params})
        text = ""
        stopping = None
        while True:
            # A cancelled turn gets a few seconds to end in order.
            limit = stopping[1] if stopping else self.deadline
            try:
                kind, message = self.events.get(timeout=max(0.0, limit - time.monotonic()))
            except queue.Empty:
                if stopping:
                    raise Stopped(stopping[0]) from None
                message = {"command": "stop", "reason": "time limit reached"}
                kind = "control"
            if kind == "exit":
                raise SessionError("freehand exited before answering")
            if kind == "control":
                if message["command"] == "stop":
                    stopping = (message.get("reason", "stopped"), time.monotonic() + 10)
                else:
                    self.corrections.append(message["prompt"])
                    say("==> [session] Correction received; stopping the current turn")
                if method != "session/prompt":
                    if stopping:
                        raise Stopped(stopping[0])
                    continue
                self.cancel()
                continue
            if "method" in message:
                if "id" in message:
                    self._send({"id": message["id"], "error": {
                        "code": -32601, "message": "not supported by this client"}})
                elif message["method"] == "session/update":
                    update = message.get("params", {}).get("update", {})
                    if update.get("sessionUpdate") == "tool_call":
                        text = ""  # Keep only what is said after the last step.
                    text += self._show(update)
                continue
            if message.get("id") != wanted:
                continue
            if stopping:
                raise Stopped(stopping[0])
            if "error" in message:
                raise SessionError(f"{method}: {message['error'].get('message')}")
            return message.get("result") or {}, text.strip()

    def _show(self, update):
        kind = update.get("sessionUpdate")
        if kind == "agent_message_chunk":
            return update.get("content", {}).get("text", "")
        if kind == "tool_call":
            clock = time.strftime("%H:%M:%S")
            title = " ".join(str(update.get("title", "")).split())
            say(f"    {clock} {title[:160]}")
        elif kind == "tool_call_update" and update.get("status") == "failed":
            say("             ^ failed")
        return ""

    def drain_control(self):
        """Takes the messages that arrived between turns; agent leftovers are dropped."""
        while True:
            try:
                kind, message = self.events.get_nowait()
            except queue.Empty:
                return
            if kind == "exit":
                raise SessionError("freehand exited")
            if kind == "control":
                if message["command"] == "stop":
                    raise Stopped(message.get("reason", "stopped"))
                self.corrections.append(message["prompt"])

    def turn(self, prompt):
        """Runs a prompt, and then each correction that arrives, to the end."""
        while True:
            result, text = self.call("session/prompt", {
                "sessionId": self.session,
                "prompt": [{"type": "text", "text": prompt}],
            })
            if text:
                say(f"    Qwen: {text[-1500:]}")
            self.drain_control()
            if self.corrections:
                prompt = (
                    "Correction from the person directing this task. It takes precedence over "
                    "the earlier instructions where they differ. The last command may have been "
                    "interrupted: check its effects, then continue the task.\n\n"
                    + "\n\n".join(self.corrections)
                )
                self.corrections.clear()
                say("==> [session] Continuing with the correction")
                continue
            reason = result.get("stopReason")
            if reason != "end_turn":
                raise SessionError(f"the turn ended early ({reason})")
            return

    def close(self):
        try:
            self.process.stdin.close()
        except OSError:
            pass
        for end in (None, self.process.terminate, self.process.kill):
            if end:
                end()
            try:
                self.process.wait(10)
                return
            except subprocess.TimeoutExpired:
                continue


def git(root, *words):
    res = subprocess.run(["git", *words], cwd=root, capture_output=True, text=True)
    if res.returncode != 0:
        raise SessionError(f"git {words[0]}: {res.stderr.strip()}")
    return res.stdout.strip()


def run_gate(args, root, script_dir, start):
    """The failure report of the quality gate, or None when it passes.

    The gate also covers what was committed since `start`, so that a commit made
    by the agent does not escape it.
    """
    if args.task != "pr-triage":
        if not git(root, "status", "--porcelain") and git(root, "rev-parse", "HEAD") == start:
            return (
                "FAIL [session]: working tree has no file changes; "
                "you must create/edit the required repository files before finishing."
            )
    command = [os.path.join(script_dir, "quality-gate.sh"), "--task", args.task,
               "--base", start]
    if args.allow_protected:
        command.append("--allow-protected")
    if args.skip_tests:
        command.append("--skip-tests")
    gate = subprocess.run(command, cwd=root, capture_output=True, text=True)
    if gate.returncode == 0:
        say(gate.stdout.rstrip())
        return None
    return (gate.stdout + "\n" + gate.stderr).strip()


def session(args, cfg_path, script_dir):
    if not shutil.which("freehand"):
        raise SessionError("'freehand' CLI is not installed on PATH")
    root = repository_root()
    start = git(root, "rev-parse", "HEAD")
    endpoint, model = resolve_model(cfg_path, args.task)
    servers = parse_mcp(args.mcp)
    prompt = read_prompt(args)
    # Freehand must reach only the local server, never a cloud credential.
    env = {
        k: v for k, v in os.environ.items()
        if k not in ("OPENROUTER_API_KEY", "OPENAI_API_KEY", "ANTHROPIC_API_KEY")
    }
    command = [
        "freehand", "--provider", "openai-chat", "--api-base", f"{endpoint}/v1",
        "--model", model, "--effort", args.effort, "acp",
    ]
    events = queue.Queue()
    control = Control(socket_path(root), events)
    agent = None
    try:
        agent = Agent(command, root, env, events, time.monotonic() + args.max_minutes * 60)
        hello, _ = agent.call("initialize", {"protocolVersion": 1, "clientCapabilities": {}})
        if hello.get("protocolVersion") != 1:
            raise SessionError(f"unsupported ACP version {hello.get('protocolVersion')}")
        opened, _ = agent.call("session/new", {"cwd": root, "mcpServers": servers})
        agent.session = opened["sessionId"]
        say(f"==> [session] {agent.session}: {model} @ {endpoint}/v1 "
            f"(task={args.task}, effort={args.effort})")
        agent.turn(f"[OpenPaintR delegated task: {args.task}]\n{RULES}\n{prompt}\n")
        # Retrying an empty result pushes the model to invent work, so hand it back instead.
        if (args.task != "pr-triage" and not git(root, "status", "--porcelain")
                and git(root, "rev-parse", "HEAD") == start):
            print("ESCALATE: no file changes; read the agent's answer and fix the task prompt.",
                  file=sys.stderr)
            return 1
        retries = 0
        while True:
            say("==> [session] Running the quality gate")
            failure = run_gate(args, root, script_dir, start)
            agent.drain_control()
            if agent.corrections:
                # A correction sent during the gate comes before its result.
                correction = "\n\n".join(agent.corrections)
                agent.corrections.clear()
                say("==> [session] Continuing with the correction received during the gate")
                agent.turn(f"Correction from the person directing this task:\n\n{correction}")
                continue
            if failure is None:
                say(f"PASS: quality-gate succeeded after {retries} retry(ies).")
                return 0
            print(failure, file=sys.stderr, flush=True)
            if retries >= args.max_retries:
                print(f"ESCALATE: quality-gate still failing after {retries} retry(ies); "
                      "hand off to frontier model.", file=sys.stderr)
                return 1
            retries += 1
            say(f"==> [session] Self-repair retry {retries}/{args.max_retries}")
            agent.turn(
                f"scripts/quality-gate.sh failed (retry {retries}/{args.max_retries}). Fix ONLY "
                "these reported failures without modifying protected files or adding "
                f"#[allow]/#[ignore]/unsafe:\n\n{failure[-12000:]}\n"
            )
    except Stopped as exc:
        print(f"STOPPED: {exc}; the files changed so far are kept, not checked by the gate.",
              file=sys.stderr)
        return 130
    finally:
        if agent:
            agent.close()
        control.close()


def main():
    cfg_path, script_dir, command, *rest = sys.argv[1:]
    parser = argparse.ArgumentParser(prog=f"qwen.sh {command}")
    if command == "session":
        parser.add_argument("task")
        parser.add_argument("--effort", default="medium",
                            choices=["none", "low", "medium", "high", "xhigh", "max"])
        parser.add_argument("--max-retries", type=int, default=2)
        parser.add_argument("--max-minutes", type=float, default=60)
        parser.add_argument("--mcp", action="append", default=[], metavar="NAME=COMMAND")
        parser.add_argument("--allow-protected", action="store_true")
        parser.add_argument("--skip-tests", action="store_true")
    if command != "stop":
        parser.add_argument("--prompt", default=None)
        parser.add_argument("--prompt-file", default=None)
    args = parser.parse_args(rest)
    if command == "session":
        signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
        return session(args, cfg_path, script_dir)
    message = {"command": command}
    if command == "steer":
        message["prompt"] = read_prompt(args)
    try:
        request(socket_path(repository_root()), message)
    except OSError as exc:
        raise SessionError(f"no session is running in this worktree ({exc})") from exc
    say(f"{command}: sent")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except SessionError as error:
        print(f"error: {error}", file=sys.stderr)
        sys.exit(1)
    except KeyboardInterrupt:
        sys.exit(130)
