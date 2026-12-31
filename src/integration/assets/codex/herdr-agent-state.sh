#!/bin/sh
# installed by herdr
# managed by herdr; reinstalling or updating the integration overwrites this file.
# add custom hooks beside this file instead of editing it.
# HERDR_INTEGRATION_ID=codex
# HERDR_INTEGRATION_VERSION=11

set -eu

action="${1:-}"
hook_input_file="$(mktemp "${TMPDIR:-/tmp}/herdr-codex-hook.XXXXXX")" || exit 0
trap 'rm -f "$hook_input_file"' EXIT HUP INT TERM
cat >"$hook_input_file" 2>/dev/null || true

case "$action" in
  session) ;;
  *) exit 0 ;;
esac

[ "${HERDR_ENV:-}" = "1" ] || exit 0
[ -n "${HERDR_SOCKET_PATH:-}" ] || exit 0
[ -n "${HERDR_PANE_ID:-}" ] || exit 0
command -v python3 >/dev/null 2>&1 || exit 0

HERDR_ACTION="$action" HERDR_HOOK_INPUT_FILE="$hook_input_file" python3 - <<'PY'
import json
import os
import random
import socket
import subprocess
import time

source = "herdr:codex"
action = os.environ.get("HERDR_ACTION", "")
pane_id = os.environ.get("HERDR_PANE_ID")
socket_path = os.environ.get("HERDR_SOCKET_PATH")
hook_input_file = os.environ.get("HERDR_HOOK_INPUT_FILE")

if not pane_id or not socket_path:
    raise SystemExit(0)


def herdr_request(method, params):
    """Sends one request and returns herdr's reply, or None if it can't be reached."""
    request = {
        "id": f"{source}:{int(time.time() * 1000)}:{random.randrange(1_000_000):06d}",
        "method": method,
        "params": params,
    }
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
            client.settimeout(2)
            client.connect(socket_path)
            client.sendall((json.dumps(request) + "\n").encode())
            reply = b""
            while not reply.endswith(b"\n"):
                chunk = client.recv(65536)
                if not chunk:
                    break
                reply += chunk
        return json.loads(reply)
    except Exception:
        return None


def runs_in_shared_server():
    """True when the Codex process running this hook is the shared app-server.

    Its environment is the one of the pane that started it, whichever pane the session is in.
    """
    pid = os.getppid()
    for _ in range(8):
        try:
            fields = subprocess.run(
                ["ps", "-o", "ppid=,command=", "-p", str(pid)],
                capture_output=True,
                text=True,
                timeout=2,
            ).stdout.split()
            parent = int(fields[0])
        except Exception:
            return False
        if len(fields) > 1 and os.path.basename(fields[1]) == "codex":
            return "app-server" in fields[2:]
        if parent <= 1:
            return False
        pid = parent
    return False


def only_codex_pane_in(directory):
    """The one pane running Codex in this directory, or None when that isn't clear."""
    if not isinstance(directory, str) or not directory:
        return None
    try:
        panes = herdr_request("pane.list", {})["result"]["panes"]
        matches = [
            pane["pane_id"]
            for pane in panes
            if pane.get("agent") == "codex"
            and os.path.realpath(pane.get("foreground_cwd") or pane.get("cwd") or "/")
            == os.path.realpath(directory)
        ]
    except Exception:
        return None
    return matches[0] if len(matches) == 1 else None


hook_input = {}
if hook_input_file:
    try:
        with open(hook_input_file, encoding="utf-8") as handle:
            content = handle.read()
        if content.strip():
            hook_input = json.loads(content)
    except Exception:
        hook_input = {}

hook_event_name = str(hook_input.get("hook_event_name") or "")
if hook_event_name and hook_event_name != "SessionStart":
    raise SystemExit(0)

report_seq = time.time_ns()
session_id = hook_input.get("session_id")
agent_session_id = session_id if isinstance(session_id, str) and session_id else None
transcript_path = hook_input.get("transcript_path")
if not isinstance(transcript_path, str) or not transcript_path.strip():
    raise SystemExit(0)
inherited_session_id = os.environ.get("CODEX_THREAD_ID")
if inherited_session_id and inherited_session_id != agent_session_id:
    raise SystemExit(0)
session_start_source = hook_input.get("source") if hook_event_name == "SessionStart" else None
if not isinstance(session_start_source, str) or not session_start_source:
    session_start_source = None
if not agent_session_id:
    raise SystemExit(0)
if runs_in_shared_server():
    pane_id = only_codex_pane_in(hook_input.get("cwd"))
    if not pane_id:
        raise SystemExit(0)

params = {
    "pane_id": pane_id,
    "source": source,
    "agent": "codex",
    "seq": report_seq,
    "agent_session_id": agent_session_id,
}
if session_start_source:
    params["session_start_source"] = session_start_source
herdr_request("pane.report_agent_session", params)
PY
