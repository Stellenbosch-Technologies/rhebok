import json
import math
import socket
import sys

LOWEST = 0.9999


def ask(path, kind, texts=()):
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(120)
        s.connect(path)
        s.sendall(json.dumps({"v": 1, "kind": kind, "texts": list(texts)}).encode() + b"\n")
        reply = json.loads(s.makefile().readline())
    if reply.get("error"):
        raise SystemExit(f"FAIL: the embed process answered: {reply['error']}")
    return reply


def cosine(a, b):
    dot = sum(x * y for x, y in zip(a, b))
    return dot / math.sqrt(sum(x * x for x in a) * sum(y * y for y in b))


def main():
    if sys.argv[1] == "--ready":
        try:
            ask(sys.argv[2], "stats")
        except (OSError, ValueError):
            raise SystemExit(1)
        return
    path, reference = sys.argv[1], json.load(open(sys.argv[2]))
    kinds = {"query": "query", "document": "doc"}
    lowest = 1.0
    for text, kind, expected in zip(reference["texts"], reference["kinds"], reference["vectors"]):
        vector = ask(path, kinds[kind], [text])["vectors"][0]
        if len(vector) != len(expected):
            raise SystemExit(f"FAIL: {len(vector)} dimensions, not {len(expected)}")
        agreement = cosine(vector, expected)
        print(f"{kind}: cosine {agreement:.6f}")
        lowest = min(lowest, agreement)
    stats = ask(path, "stats")["stats"]
    print(f"minimum cosine {lowest:.6f}, embed process {stats['rss_bytes'] // 1_000_000} MB")
    if lowest < LOWEST:
        raise SystemExit(f"FAIL: minimum cosine {lowest:.6f} is below {LOWEST}")


main()
