#!/usr/bin/env python3
import json
import sys


def main() -> int:
    raw = sys.stdin.read()
    payload = json.loads(raw or "{}")
    inputs = payload.get("inputs") or {}
    params = payload.get("params") or {}

    val = inputs.get("text")
    if isinstance(val, list):
        val = val[0] if val else None
    if val is None or val == "":
        text = str(params.get("fallback_text", ""))
    else:
        text = str(val)

    lines = len(text.splitlines()) if text else 0
    words = len(text.split())
    chars = len(text)
    result = {
        "stats": {
            "lines": lines,
            "words": words,
            "chars": chars,
        },
        "words": words,
    }
    sys.stdout.write(json.dumps(result) + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
