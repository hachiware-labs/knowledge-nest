"""Collect document ranks and score the same top 20 passages for paired evaluation."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import subprocess
from compare_mldr import passage_start, load_scorer, SMALL_WEIGHTS, timed


def collect(case, project, config):
    q = case["question"]
    gold, = case["evidence"]
    raw, ms = timed(subprocess.check_output, [
        "node", "tools/rag/cli.mjs", "search", q, "--project", project,
        "--config", config, "--limit", "100", "--json"])
    data = json.loads(raw)["data"]
    hits = {}
    for hit in data["results"]:
        hits.setdefault(hit["document_id"], hit)
    texts = []
    for doc, hit in list(hits.items())[:20]:
        text = (project / "docs" / doc[5:]).read_text("utf8")
        a = passage_start(q, text, dict(text=hit["text"], span=hit["range"]))
        texts.append(text[a:a+180])
    return dict(question=q, gold=gold["doc"], ids=list(hits), passages=texts,
                split=case["split"], search_ms=ms,
                identity=[data["build_id"], data["search_config_id"]])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("cases", "config", "output"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--small", type=Path)
    args = parser.parse_args()
    cases = [json.loads(line) for line in args.cases.read_text("utf8").splitlines()]
    with ThreadPoolExecutor(3) as pool, args.output.open("x", encoding="utf8") as out:
        rows = pool.map(lambda c: collect(c, args.cases.parent, args.config.resolve()), cases)
        score = load_scorer(args.small, SMALL_WEIGHTS) if args.small else None
        identity = None
        for i, row in enumerate(rows):
            identity = identity or row["identity"]
            if identity != row["identity"]:
                raise ValueError("Changed index or config")
            if score:
                row["logits"], row["ms"] = timed(score, row["question"], row["passages"])
            print(json.dumps(row, ensure_ascii=False), file=out, flush=True)
            if i % 20 == 0:
                print(i, flush=True)
