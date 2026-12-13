"""Compare two --diagnose JSONL streams, keeping repeated runs together by task."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
from statistics import mean


def load(path):
    entries = {}
    for line in path.read_text("utf8").splitlines():
        row = json.loads(line)
        key = (row["split"], row["task"], row["run"], row["file"], row["hunk"])
        if key in entries:
            raise ValueError(f"Duplicate hunk: {key}")
        entries[key] = row
    return entries


def summarize(rows):
    by_run = defaultdict(list)
    calls = Counter()
    for row in rows:
        by_run[(row["task"], row["run"])].append(row["first_record"] is not None)
        if row["first_record"]:
            calls[row["first_record"][1]] += 1
    by_task = defaultdict(list)
    for (task, _), hits in by_run.items():
        by_task[task].append(mean(hits))
    return dict(stages=Counter(r["stage"] for r in rows), first_tool=calls,
                tasks=len(by_task), runs=len(by_run),
                mean_reach=mean(mean(v) for v in by_task.values()))


def compare(a, b):
    if not a or a.keys() != b.keys():
        raise ValueError("Different or empty task/run/hunk sets")
    changes = []
    for key in a:
        if a[key]["lines"] != b[key]["lines"]:
            raise ValueError("Gold ranges changed")
        before, after = a[key]["stage"], b[key]["stage"]
        if before != after:
            changes.append(dict(key=key, before=before, after=after))
    report = dict(changes=changes)
    for split in sorted({k[0] for k in a}):
        report[split] = {name: summarize([r for k, r in rows.items() if k[0] == split])
                         for name, rows in [("before", a), ("after", b)]}
    report["all"] = dict(before=summarize(a.values()), after=summarize(b.values()))
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    args = parser.parse_args()
    print(json.dumps(compare(load(args.before), load(args.after)), indent=2))
