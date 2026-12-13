"""Combine complete, disjoint pinpoint-bench runs without calling the agent.

Use --reference with a previous run on the entire task set. Tasks can be
partitioned across folders. Repeated runs in different folders are distinct,
even when each folder starts its local run numbers at one.
"""
import argparse
from collections import defaultdict
import json
from pathlib import Path
import random
from statistics import mean, median

TOOLS = ("file-search", "knowledge-nest", "file-search+knowledge-nest")
CONDITIONS = ("conditions", "limits", "prompts", "path_rules", "pinpoint_bench",
              "time_limit_s", "counter", "agent", "budget", "pinpoint", "baseline")
METRICS = ("hunk_hit_recall", "hunk_recall", "calls", "failed_calls",
           "input_tokens", "output_tokens", "consumption")


def read(path):
    return json.loads(path.read_text(encoding="utf8"))


def scores(folder):
    for line in (folder / "tasks.jsonl").read_text(encoding="utf8").splitlines():
        yield json.loads(line)


def comparison_conditions(meta):
    # A single-tool run always labels that tool as its own baseline.
    result = {k: meta[k] for k in CONDITIONS if k != "baseline"}
    result["conditions"] = {k: v for k, v in result["conditions"].items() if k != "baseline"}
    return result


def collect(reference, folders, repeats, *, nest_only=False):
    conditions = read(reference / TOOLS[0] / "run.json")
    expected = {r["task"]: (r["split"], r["gold_hunks"]) for r in scores(reference / TOOLS[0])}
    if not expected or repeats < 1:
        raise ValueError("Expected a nonempty reference and positive run count")
    seen = set()
    versions = {}
    tools = TOOLS[1:2] if nest_only else TOOLS
    groups = {t: defaultdict(list) for t in tools}
    for folder in folders:
        if folder.resolve() in seen:
            raise ValueError(f"Duplicate input folder: {folder}")
        seen.add(folder.resolve())
        paired = None
        for tool in tools:
            path = folder / tool
            meta = read(path / "run.json")
            if nest_only:
                changed = comparison_conditions(meta) != comparison_conditions(conditions)
            else:
                changed = any(meta[field] != conditions[field] for field in CONDITIONS)
            if changed:
                raise ValueError(f"Changed measurement conditions: {path}")
            if meta["tool"]["name"] != tool or meta["tool"] != versions.setdefault(tool, meta["tool"]):
                raise ValueError(f"Tool version changed: {path}")
            keys = set()
            for row in scores(path):
                name = row["task"]
                key = (name, row["run"])
                if key in keys or expected.get(name) != (row["split"], row["gold_hunks"]):
                    raise ValueError(f"Unexpected task/run: {path} {key}")
                keys.add(key)
                if meta["repositories"][name] != conditions["repositories"][name]:
                    raise ValueError(f"Repository mismatch: {name}")
                if row["excluded"] is not None or any(row.get(m) is None for m in METRICS):
                    raise ValueError(f"Unscored or incomplete run: {path} {key}")
                groups[tool][name].append(row)
            if not keys or keys != {(name, i) for name in {k[0] for k in keys}
                                     for i in range(1, meta["runs"] + 1)}:
                raise ValueError(f"Incomplete run numbers: {path}")
            if paired is not None and keys != paired:
                raise ValueError(f"Unpaired runs: {folder}")
            paired = keys
    for tool, tasks in groups.items():
        if tasks.keys() != expected.keys() or any(len(rs) != repeats for rs in tasks.values()):
            raise ValueError(f"Expected {repeats} runs per task for {tool}")
    return groups


def paired(deltas):
    values = list(deltas.values())
    result = dict(delta=mean(values), wins=sum(v > 0 for v in values),
                  ties=values.count(0), losses=sum(v < 0 for v in values))
    if len(values) > 1:
        rng = random.Random(42)
        samples = sorted(sum(rng.choices(values, k=len(values))) / len(values)
                         for _ in range(10000))
        result["ci95"] = [samples[249], samples[9749]]
        result["leave_one_out"] = {k: (sum(values)-v)/(len(values)-1) for k, v in deltas.items()}
    return result


def summarize(groups):
    tasks = {}
    baseline = next(iter(groups))
    for name, rows in groups[baseline].items():
        task = dict(split=rows[0]["split"])
        for tool in groups:
            trials = groups[tool][name]
            task[tool] = {m: mean(r[m] for r in trials) for m in METRICS}
            task[tool]["hits"] = [r["hunk_hit_recall"] for r in trials]
        tasks[name] = task
    report = dict(tasks=tasks)
    for split in ("all", "dev", "test"):
        ids = [k for k, t in tasks.items() if split == "all" or t["split"] == split]
        if not ids:
            continue
        report[split] = {}
        for tool in groups:
            rows = [r for k in ids for r in groups[tool][k]]
            stats = {m: mean(tasks[k][tool][m] for k in ids) for m in METRICS}
            stats.update(tasks=len(ids), runs=len(rows), submitted=sum(r["submitted"] for r in rows),
                         truncated=sum(r["submit_truncated"] for r in rows),
                         median_consumption=median(tasks[k][tool]["consumption"] for k in ids))
            stats["tokens"] = {m: sum(r[m] or 0 for r in rows)
                               for m in ("input_tokens", "cache_read_tokens", "output_tokens")}
            if tool != baseline:
                stats["vs_" + baseline.replace("-", "_")] = paired({
                    k: tasks[k][tool]["hunk_hit_recall"] - tasks[k][baseline]["hunk_hit_recall"]
                    for k in ids})
            report[split][tool] = stats
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference", required=True, type=Path)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--previous", nargs="+", type=Path,
                        help="Compare single-tool knowledge-nest folders with these previous folders")
    parser.add_argument("folders", nargs="+", type=Path)
    args = parser.parse_args()
    if args.previous:
        def single(folders):
            return collect(args.reference, folders, args.runs, nest_only=True)["knowledge-nest"]
        results = {"previous": single(args.previous), "candidate": single(args.folders)}
    else:
        results = collect(args.reference, args.folders, args.runs)
    print(json.dumps(summarize(results), indent=2))
