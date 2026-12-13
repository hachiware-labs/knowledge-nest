"""Compare retrieval and reranking separately on the Japanese MLDR dev project.

Run from the repository root. See docs/eval.md section 12.9 for inputs and timing.
"""
import argparse
import hashlib
import json
import subprocess
import time
import urllib.request
from pathlib import Path

import numpy as np

RURI = "hf.co/Targoyle/ruri-v3-310m-GGUF:Q8_0"
WEIGHTS = "a8acf0f4cef05d7bfcfbc29f979d781f2429b708432956b8367bea1f279108a5"
SMALL_WEIGHTS = "9360f58edc77fcd2c1aa08b4ec3e8b464c717de68ad3f0e3e0713dd4dc911e4c"


def fuse(keyword, vector):
    scores = {}
    for docs, weight in [(keyword, 1), (vector, 0.25)]:
        for rank, doc in enumerate(docs, 1):
            scores[doc] = scores.get(doc, 0) + weight / (1 + rank)
    return sorted(scores, key=scores.get, reverse=True)[:100]


def embed(inputs):
    body = json.dumps(dict(model=RURI, input=inputs)).encode()
    with urllib.request.urlopen("http://127.0.0.1:11434/api/embed", body, timeout=120) as response:
        return np.array(json.load(response)["embeddings"], dtype=np.float32)


def keyword_hits(project, question):
    raw = subprocess.check_output(["node", "tools/rag/cli.mjs", "search", question,
                                   "--project", project, "--limit", "100", "--json"])
    data = json.loads(raw)["data"]
    hits = {}
    for hit in data["results"]:
        hits.setdefault(hit["document_id"], hit)
    return hits, (data["build_id"], data["search_config_id"])


def keyword_search(project, question):
    hits, identity = keyword_hits(project, question)
    return list(hits), identity


def collect_hits(project, rows, output):
    from concurrent.futures import ThreadPoolExecutor

    def fetch(row):
        hits, identity = keyword_hits(project, row["question"])
        ids = row["candidates"]["keyword"]
        if list(identity) != row["identity"] or list(hits) != ids:
            raise ValueError("Keyword index, settings or ranking changed")
        return dict(question=row["question"], hits=[
            dict(doc=d, text=hits[d]["text"], span=hits[d]["range"]) for d in ids[:20]])

    with ThreadPoolExecutor(max_workers=4) as pool, output.open("w", encoding="utf8") as out:
        for item in pool.map(fetch, rows):
            print(json.dumps(item, ensure_ascii=False), file=out, flush=True)


def timed(fn, *args):
    start = time.perf_counter()
    result = fn(*args)
    return result, (time.perf_counter() - start) * 1000


def collect(project, cache, output, resume=False):
    cases = [json.loads(line) for line in
             (project / "MultiLongDocRetrieval-dev.jsonl").read_text("utf8").splitlines()]
    if len(cases) != 200 or len({c["question"] for c in cases}) != 200:
        raise ValueError("Expected 200 distinct questions")
    keys = [f"docs:{i:06}.txt" for i in range(10000)]
    leads = [(project / "docs" / key[5:]).read_text("utf8")[:180] for key in keys]
    if cache:
        vectors = np.vstack([np.load(cache / f"ruri-lead180-{i}.npy")
                             for i in range(0, len(keys), 32)])
        # Check positions against live embeddings before reusing the previous benchmark.
        sample = [0, 596, 5000, 9999]
        check = embed(["検索文書: " + leads[i] for i in sample])
        if vectors.shape != (10000, 768) or not np.all((vectors[sample] * check).sum(1) > .995):
            raise ValueError("Incompatible lead vectors")
    else:
        vectors = np.vstack([embed(["検索文書: " + s for s in leads[i:i+32]])
                             for i in range(0, len(keys), 32)])

    def vector_search(q):
        scores = vectors @ embed(["検索クエリ: " + q])[0]
        return [keys[i] for i in np.argsort(-scores, kind="stable")[:100]]

    vector_search(cases[0]["question"])
    _, identity = keyword_search(project, cases[0]["question"])
    start = 0
    if resume:
        for line in output.read_text("utf8").splitlines():
            row = json.loads(line)
            if (tuple(row["identity"]) != identity or row["question"] != cases[start]["question"]
                    or row["gold"] != cases[start]["evidence"][0]["doc"]):
                raise ValueError("Changed project or cases")
            start += 1
    with output.open("a" if resume else "w", encoding="utf8") as out:
        for i, case in enumerate(cases[start:], start):
            q = case["question"]
            gold, = case["evidence"]
            if case["split"] != "dev" or gold["doc"] not in keys:
                raise ValueError("Unexpected split or evidence")
            (kw, current), kt = timed(keyword_search, project, q)
            if current != identity:
                raise ValueError("Search configuration changed")
            vec, vt = timed(vector_search, q)
            both, ft = timed(fuse, kw, vec)
            row = dict(question=q, gold=gold["doc"], identity=identity,
                       candidates=dict(keyword=kw, vector=vec, fusion=both),
                       ms=dict(keyword=kt, vector=vt, fusion=kt+vt+ft))
            print(json.dumps(row), file=out, flush=True)
            if i % 25 == 0:
                print(i, kw[0], vec[0], row["ms"], flush=True)


def read_rows(path):
    rows = [json.loads(line) for line in path.read_text("utf8").splitlines()]
    if (len({row["question"] for row in rows}) != 200 or len(rows) != 200
            or len({tuple(row["identity"]) for row in rows}) != 1):
        raise ValueError("Incomplete or mixed benchmark")
    return rows


def load_scorer(model_dir, expected_weights=WEIGHTS):
    import torch
    from transformers import AutoModelForSequenceClassification, AutoTokenizer

    with (model_dir / "model.safetensors").open("rb") as f:
        if hashlib.file_digest(f, "sha256").hexdigest() != expected_weights:
            raise ValueError("Unexpected cross-encoder weights")
    torch.set_num_threads(6)
    tokenizer = AutoTokenizer.from_pretrained(model_dir, local_files_only=True)
    model = AutoModelForSequenceClassification.from_pretrained(model_dir, local_files_only=True).eval()
    @torch.inference_mode()
    def score(q, texts):
        if not texts:
            return []
        inputs = tokenizer([q] * len(texts), texts,
                           padding=True, truncation=True, max_length=256, return_tensors="pt")
        return model(**inputs).logits[:, 0].tolist()
    return score


def rerank(project, model_dir, rows, output):
    scorer = load_scorer(model_dir)
    docs = {d for row in rows for ids in row["candidates"].values() for d in ids[:20]}
    leads = {d: (project / "docs" / d[5:]).read_text("utf8")[:180] for d in docs}

    def score(q, ids):
        return scorer(q, [leads[d] for d in ids])

    score(rows[0]["question"], rows[0]["candidates"]["keyword"][:20])
    with output.open("w", encoding="utf8") as out:
        for i, row in enumerate(rows):
            row["ce"] = {}
            methods = list(row["candidates"])
            for method in methods[i % 3:] + methods[:i % 3]:
                ids = row["candidates"][method][:20]
                logits, ms = timed(score, row["question"], ids)
                row["ce"][method] = dict(logits=logits, ms=ms)
            print(json.dumps(row), file=out, flush=True)
            if i % 25 == 0:
                print(i, ms, flush=True)


def passage_start(question, text, hit, width=180):
    """Maximize distinct shared character pairs. Keep the earliest window on ties."""
    a, b = hit["span"]
    if not 0 <= a < b <= len(text) or text[a:b] != hit["text"]:
        raise ValueError("Search excerpt differs from source")
    if b - a <= width:
        return max(0, min(a, len(text) - width))
    pairs = {question[i:i+2] for i in range(len(question) - 1)}
    counts = {}
    best, start = -1, a
    for i in range(a, b - 1):
        pair = text[i:i+2]
        if pair in pairs:
            counts[pair] = counts.get(pair, 0) + 1
        left = i + 2 - width
        if left > a:
            old = text[left-1:left+1]
            if old in counts:
                counts[old] -= 1
                if not counts[old]:
                    del counts[old]
        if left >= a and len(counts) > best:
            best, start = len(counts), left
    return start


def score_inputs(project, model_dir, rows, hits_file, output):
    cached = [json.loads(line) for line in hits_file.read_text("utf8").splitlines()]
    score = load_scorer(model_dir)
    with output.open("w", encoding="utf8") as out:
        for i, (row, cache) in enumerate(zip(rows, cached, strict=True)):
            q, ids = row["question"], row["candidates"]["keyword"]
            hits = cache["hits"]
            if cache["question"] != q or [h["doc"] for h in hits] != ids[:20]:
                raise ValueError("Mismatched question or candidates")
            texts = [(project / "docs" / d[5:]).read_text("utf8") for d in ids[:20]]
            starts, selection_ms = timed(lambda: [
                passage_start(q, text, hit) for text, hit in zip(texts, hits)])
            inputs = {"lead": [s[:180] for s in texts],
                      "match": [s[a:a+180] for s, a in zip(texts, starts)]}
            if list(map(len, inputs["lead"])) != list(map(len, inputs["match"])):
                raise ValueError("Unequal excerpt lengths")
            if i == 0:
                score(q, inputs["lead"])
                score(q, inputs["match"])
            result = dict(question=q, gold=row["gold"], identity=row["identity"],
                          ids=ids, starts=starts, selection_ms=selection_ms)
            for name in (("lead", "match") if i % 2 == 0 else ("match", "lead")):
                logits, ms = timed(score, q, inputs[name])
                result[name] = dict(logits=logits, ms=ms)
            print(json.dumps(result), file=out, flush=True)


def fixed_excerpts(project, row, cached):
    ids = row["ids"][:20]
    hits = cached["hits"]
    if cached["question"] != row["question"] or [h["doc"] for h in hits] != ids:
        raise ValueError("Changed question or candidate order")
    texts = []
    for doc, start, hit in zip(ids, row["starts"], hits, strict=True):
        text = (project / "docs" / doc[5:]).read_text("utf8")
        if passage_start(row["question"], text, hit) != start:
            raise ValueError("Changed passage position")
        texts.append(text[start:start+180])
    return texts


def score_models(project, model_dir, small_dir, previous, output):
    for name in ("tokenizer.json", "tokenizer_config.json", "special_tokens_map.json"):
        if (model_dir / name).read_bytes() != (small_dir / name).read_bytes():
            raise ValueError("Tokenizer mismatch")
    scorers = {"xsmall": load_scorer(model_dir), "small": load_scorer(small_dir, SMALL_WEIGHTS)}
    rows = read_rows(previous / "doc-inputs.jsonl")
    original = read_rows(previous / "doc-scored.jsonl")
    input_report(rows, original)
    with (previous / "doc-hits.jsonl").open(encoding="utf8") as hits, output.open("w", encoding="utf8") as out:
        for i, (row, line) in enumerate(zip(rows, hits, strict=True)):
            q = row["question"]
            texts = fixed_excerpts(project, row, json.loads(line))
            result = {k: row[k] for k in ("identity", "question", "gold", "ids", "starts")}
            result["input_sha256"] = hashlib.sha256(json.dumps([q, texts]).encode()).hexdigest()
            if i == 0:
                for scorer in scorers.values():
                    scorer(q, texts)
            for name in (("xsmall", "small") if i % 2 == 0 else ("small", "xsmall")):
                logits, ms = timed(scorers[name], q, texts)
                result[name] = dict(logits=logits, ms=ms)
            if ranking(row["ids"], result["xsmall"]["logits"]) != ranking(row["ids"], row["match"]["logits"]):
                raise ValueError("Previous matched ranking not reproduced")
            print(json.dumps(result), file=out, flush=True)


def ranking(ids, logits):
    if len(logits) != min(20, len(ids)) or not np.isfinite(logits).all():
        raise ValueError("Invalid reranking scores")
    return sorted(ids[:20], key=dict(zip(ids, logits)).get, reverse=True) + ids[20:]


def metrics(ids, gold):
    rank = ids.index(gold) + 1 if gold in ids else 101
    return [1 / np.log2(rank + 1) if rank <= 10 else 0, rank <= 10, rank <= 100]


def compare(delta, samples):
    lo, hi = np.quantile(delta[samples].mean(axis=1), [.025, .975])
    return dict(diff=float(delta.mean()), ci95=[float(lo), float(hi)],
                better=int(sum(delta > 0)), worse=int(sum(delta < 0)), same=int(sum(delta == 0)))


def report(rows):
    samples = np.random.default_rng(20261213).integers(len(rows), size=(10000, len(rows)))
    base = None
    result = {}
    for method in ("keyword", "vector", "fusion"):
        for ce in (False, True):
            scores, times, matched = [], [], []
            for row in rows:
                ids = row["candidates"][method]
                if len(ids) > 100 or len(set(ids)) != len(ids):
                    raise ValueError("Invalid candidates")
                ms = row["ms"][method]
                if ce:
                    ids = ranking(ids, row["ce"][method]["logits"])
                    ms += row["ce"][method]["ms"]
                scores.append(metrics(ids, row["gold"]))
                matched.append(row["gold"] in ids[:len(row["candidates"]["keyword"])])
                times.append(ms)
            values = np.array(scores)
            if base is None:
                base = values
            if not ce:
                before = values
            item = dict(ndcg10=values[:, 0].mean(), recall10=values[:, 1].mean(),
                        recall100=values[:, 2].mean(), p95_ms=np.percentile(times, 95),
                        vs_keyword=compare(values[:, 0] - base[:, 0], samples),
                        recall100_vs_keyword=compare(values[:, 2] - base[:, 2], samples))
            if ce:
                item["vs_before"] = compare(values[:, 0] - before[:, 0], samples)
            else:
                item["recall_at_keyword_count"] = np.mean(matched)
                item["matched_vs_keyword"] = compare(np.array(matched) - base[:, 2], samples)
            result[method + ("+ce" if ce else "")] = item
    return result


def input_report(rows, previous):
    scores = {k: [] for k in ("keyword", "lead", "match")}
    samples = np.random.default_rng(20261213).integers(len(rows), size=(10000, len(rows)))
    for row, old in zip(rows, previous, strict=True):
        ids = row["ids"]
        if (ids != old["candidates"]["keyword"] or
                any(row[k] != old[k] for k in ("identity", "question", "gold"))):
            raise ValueError("Different evaluation conditions")
        scores["keyword"].append(metrics(ids, row["gold"]))
        for name in ("lead", "match"):
            ranked = ranking(ids, row[name]["logits"])
            if name == "lead" and ranked != ranking(ids, old["ce"]["keyword"]["logits"]):
                raise ValueError("Previous lead ranking not reproduced")
            scores[name].append(metrics(ranked, row["gold"]))
    result = {}
    for name, values in scores.items():
        ndcg, recall, _ = np.mean(values, axis=0)
        result[name] = dict(ndcg10=ndcg, recall10=recall)
        if name != "keyword":
            result[name]["inference_p95_ms"] = np.percentile([r[name]["ms"] for r in rows], 95)
    result["selection_p95_ms"] = np.percentile([r["selection_ms"] for r in rows], 95)
    base, lead, match = [np.array(scores[k])[:, 0] for k in ("keyword", "lead", "match")]
    result["match_vs_lead"] = compare(match - lead, samples)
    result["match_vs_keyword"] = compare(match - base, samples)
    lost = lead < base
    result["previous_losses"] = dict(count=int(sum(lost)), improved=int(sum(lost & (match > lead))),
                                    recovered=int(sum(lost & (match >= base))))
    return result


def model_report(rows):
    result, scores = {}, {}
    samples = np.random.default_rng(20261213).integers(len(rows), size=(10000, len(rows)))
    for name in ("keyword", "xsmall", "small"):
        values = []
        for row in rows:
            ids = row["ids"]
            if name != "keyword":
                ids = ranking(ids, row[name]["logits"])
            values.append(metrics(ids, row["gold"]))
        v = np.array(values)
        scores[name] = v[:, 0]
        result[name] = dict(ndcg10=v[:, 0].mean(), first=int(sum(v[:, 0] == 1)),
                            top10=int(v[:, 1].sum()), recall100=v[:, 2].mean())
        if name != "keyword":
            times = [r[name]["ms"] for r in rows]
            result[name].update(p50_ms=np.median(times), p95_ms=np.percentile(times, 95),
                                vs_keyword=compare(scores[name] - scores["keyword"], samples))
    result["small_vs_xsmall"] = compare(scores["small"] - scores["xsmall"], samples)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", type=Path, help="built MLDR dev keyword project")
    parser.add_argument("model", type=Path, help="local Japanese cross-encoder directory")
    parser.add_argument("out", type=Path, help="output directory for rankings, scores and summary")
    parser.add_argument("--cache", type=Path, help="existing ruri-lead180-*.npy batches in corpus order")
    parser.add_argument("--resume", action="store_true", help="continue interrupted candidate collection")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--compare-inputs", type=Path, metavar="SCORED",
                      help="compare lead and matched excerpts on previous keyword rankings")
    mode.add_argument("--compare-models", nargs=2, type=Path, metavar=("SMALL", "PREVIOUS"),
                      help="compare xsmall and small on saved doc-inputs, doc-hits and doc-scored")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    candidates = args.out / "candidates.jsonl"
    scored = args.out / "scored.jsonl"
    if args.compare_models:
        small, previous = args.compare_models
        scores = args.out / "doc-models.jsonl"
        score_models(args.project, args.model, small, previous, scores)
        summary = json.dumps(model_report(read_rows(scores)), indent=2)
        (args.out / "doc-model-summary.json").write_text(summary, encoding="utf8")
    elif args.compare_inputs:
        previous = read_rows(args.compare_inputs)
        hits = args.out / "doc-hits.jsonl"
        inputs = args.out / "doc-inputs.jsonl"
        collect_hits(args.project, previous, hits)
        score_inputs(args.project, args.model, previous, hits, inputs)
        summary = json.dumps(input_report(read_rows(inputs), previous), indent=2)
        (args.out / "doc-input-summary.json").write_text(summary, encoding="utf8")
    else:
        collect(args.project, args.cache, candidates, resume=args.resume)
        rerank(args.project, args.model, read_rows(candidates), scored)
        summary = json.dumps(report(read_rows(scored)), indent=2)
        (args.out / "summary.json").write_text(summary, encoding="utf8")
    print(summary)
