"""Paired diagnostics for single-positive retrieval, grouped by source document."""
import argparse
from collections import Counter
import json
import math
from pathlib import Path

import numpy as np


def read(path):
    return [json.loads(s) for s in path.read_text("utf8").splitlines()]


def blend(ids, logits, percent):
    if not 0 <= percent <= 100 or len(logits) > len(ids):
        raise ValueError("Invalid reranking inputs")
    order = sorted(range(len(logits)), key=lambda i: -logits[i])
    scores = {i: percent/(i+2) + (100-percent)/(rank+2) for rank, i in enumerate(order)}
    return [ids[i] for i in sorted(order, key=lambda i: (-scores[i], i))] + ids[len(order):]


def fusion(ids, other, weight, k):
    scores = {}
    for docs, w in [(ids, 1), (other, weight)]:
        for i, doc in enumerate(docs, 1):
            scores[doc] = scores.get(doc, 0) + w / (k+i)
    return sorted(scores, key=scores.get, reverse=True)[:100]


def metrics(ids, gold):
    rank = ids.index(gold)+1 if gold in ids else None
    return dict(rank=rank, ndcg=1/math.log2(rank+1) if rank and rank <= 10 else 0,
                stage="missing" if not rank else "below10" if rank > 10 else
                "first" if rank == 1 else "top10")


def paired(groups, delta):
    _, indices = np.unique(groups, return_inverse=True)
    sums = np.bincount(indices, weights=delta)
    sizes = np.bincount(indices)
    rng = np.random.default_rng(42)
    means = []
    for _ in range(100):
        draws = rng.integers(len(sums), size=(100, len(sums)))
        means.extend(sums[draws].sum(axis=1) / sizes[draws].sum(axis=1))
    return dict(delta=float(np.mean(delta)), ci=np.quantile(means, [.025, .975]).tolist(),
                improved=sum(d > 0 for d in delta), worse=sum(d < 0 for d in delta))


def rank_band(row):
    """For a single relevant document, reciprocal rank identifies its position."""
    score = row["scores"]["mrr@100"]
    if score == 0:
        return "outside100"
    if not 0.01 <= score <= 1 or not math.isclose(1 / score, round(1 / score)):
        raise ValueError("Expected a reciprocal rank in the top 100")
    rank = round(1 / score)
    return next(name for end, name in [(1, "first"), (3, "2-3"), (10, "4-10"),
                                       (100, "11-100")] if rank <= end)


def reports(before, after, *, bands=False):
    """Compare nest eval outputs by stable case ID, keeping document groups intact."""
    for field in ("dataset_id", "method_id", "split", "source_id"):
        if not before.get(field) or before[field] != after.get(field):
            raise ValueError(f"Mismatched {field}")
    def index(report):
        by_id = {r["id"]: r for r in report["rows"]}
        if not by_id or len(by_id) != len(report["rows"]):
            raise ValueError("Missing or duplicate cases")
        return by_id
    a, b = index(before), index(after)
    if a.keys() != b.keys() or any(a[i]["group"] != b[i]["group"] for i in a):
        raise ValueError("Changed questions or groups")
    groups = [r["group"] or r["id"] for r in a.values()]
    delta = [b[i]["scores"]["ndcg@10"] - a[i]["scores"]["ndcg@10"] for i in a]
    result = dict(n=len(a), groups=len(set(groups)), **paired(groups, delta))
    if bands:
        transitions = {}
        for i in a:
            transitions.setdefault(rank_band(a[i]), Counter())[rank_band(b[i])] += 1
        result["rank_transitions"] = transitions
    return result


def compare(rows, vectors=None):
    if not rows or len({r["question"] for r in rows}) != len(rows):
        raise ValueError("Empty or duplicate queries")
    if len({(r["split"], *r["identity"]) for r in rows}) != 1:
        raise ValueError("Mixed splits or configurations")
    if vectors is not None and len(rows) != len(vectors):
        raise ValueError("Mismatched vector queries")
    records = []
    for i, row in enumerate(rows):
        ids, gold = row["ids"], row["gold"]
        variants = {"multi": ids}
        if "logits" in row:
            for p in (0, 25, 50, 75):
                variants[f"original_{p}"] = blend(ids, row["logits"], p)
        if vectors is not None:
            v = vectors[i]
            if (v["gold"], v["question"], v["identity"][0]) != (
                    gold, row["question"], row["identity"][0]):
                raise ValueError("Changed vector corpus or cases")
            vec = v["candidates"]["vector"]
            variants["vector"] = vec
            for w in (.25, .5, 1, 2):
                for k in (1, 10, 60):
                    variants[f"vector_{w}_{k}"] = fusion(ids, vec, w, k)
        records.append(dict(question=row["question"], gold=gold,
                            methods={k: metrics(v, gold) for k, v in variants.items()}))
    groups = [r["gold"] for r in rows]
    summary = {}
    for name in records[0]["methods"]:
        data = [r["methods"][name] for r in records]
        base = [r["methods"]["multi"] for r in records]
        delta = [x["ndcg"]-b["ndcg"] for x, b in zip(data, base)]
        summary[name] = dict(ndcg=float(np.mean([x["ndcg"] for x in data])),
                             counts=Counter(x["stage"] for x in data),
                             lost_first=sum(b["rank"] == 1 and x["rank"] != 1
                                            for x, b in zip(data, base)),
                             gained_first=sum(b["rank"] != 1 and x["rank"] == 1
                                              for x, b in zip(data, base)),
                             **paired(groups, delta))
    return dict(split=rows[0]["split"], n=len(rows), groups=len(set(groups)),
                identity=rows[0]["identity"], summary=summary, records=records)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rows", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--vectors", type=Path)
    mode.add_argument("--after", type=Path, help="Compare two nest eval JSON reports")
    parser.add_argument("--rank-bands", action="store_true",
                        help="Show movements between rank bands for single-positive reports with MRR@100")
    args = parser.parse_args()
    if args.rank_bands and not args.after:
        parser.error("--rank-bands requires --after")
    if args.after:
        print(json.dumps(reports(*(json.loads(p.read_text("utf8"))["data"]
                                   for p in (args.rows, args.after)), bands=args.rank_bands)))
    else:
        print(json.dumps(compare(read(args.rows), read(args.vectors) if args.vectors else None)))
