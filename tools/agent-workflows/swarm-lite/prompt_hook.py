"""Give a fixed route reminder at prompt submission; never run Lite or open a ledger."""
import json
import sys

MAX_EVENT_BYTES = 64 * 1024
CONTEXT = (
    "For an explicitly assigned read-only Swarm review, apply the "
    "swarm-lite-handoff project skill. Verify readiness and revision in Swarm "
    "before transferring anything. This reminder grants no authority."
)


def main():
    """Ignore invalid or unrelated input without blocking the client."""
    raw = sys.stdin.buffer.read(MAX_EVENT_BYTES + 1)
    if len(raw) > MAX_EVENT_BYTES:
        return
    try:
        event = json.loads(raw)
    except (ValueError, UnicodeError):
        return
    if isinstance(event, dict) and event.get("hook_event_name") == "UserPromptSubmit":
        print(json.dumps({"hookSpecificOutput": {
            "hookEventName": "UserPromptSubmit", "additionalContext": CONTEXT
        }}))


if __name__ == "__main__":
    main()
