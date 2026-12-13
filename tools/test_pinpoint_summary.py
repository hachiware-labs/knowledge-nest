import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from pinpoint_summary import CONDITIONS, METRICS, TOOLS, collect, summarize


class SummaryTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def partition(self, name, tasks, runs=1):
        folder = self.root / name
        for tool in TOOLS:
            path = folder / tool
            path.mkdir(parents=True)
            meta = dict.fromkeys(CONDITIONS)
            meta.update(tool=dict(name=tool), runs=runs, repositories=dict.fromkeys(tasks, "rev"))
            (path / "run.json").write_text(json.dumps(meta))
            with (path / "tasks.jsonl").open("w") as out:
                for task in tasks:
                    for run in range(1, runs + 1):
                        row = dict.fromkeys(METRICS, 1)
                        row.update(task=task, run=run, split=task, excluded=None, submitted=True,
                                   submit_truncated=False, gold_hunks=10 if task == "dev" else 1,
                                   hunk_hit_recall=int(task == "test" or tool == TOOLS[0]),
                                   cache_read_tokens=0)
                        print(json.dumps(row), file=out)
        return folder

    def test_task_weighting_and_split_runs(self):
        ref = self.partition("ref", ["dev", "test"])
        parts = [self.partition("pilot", ["dev"]), self.partition("more", ["dev"], 2),
                 self.partition("rest", ["test"], 3)]
        report = summarize(collect(ref, parts, 3))
        stats = report["all"][TOOLS[1]]
        self.assertEqual(stats["runs"], 6)
        self.assertEqual(stats["vs_file_search"]["delta"], -0.5)
        self.assertEqual(stats["tokens"]["input_tokens"], 6)
        self.assertEqual(report["test"][TOOLS[1]]["vs_file_search"]["ties"], 1)
        with self.assertRaisesRegex(ValueError, "Duplicate"):
            collect(ref, parts + parts, 6)
        with self.assertRaisesRegex(ValueError, "Expected 3"):
            collect(ref, parts[1:], 3)

    def test_inconsistent_partitions(self):
        ref = self.partition("ref", ["dev", "test"])
        part = self.partition("data", ["dev", "test"])
        meta = part / TOOLS[1] / "run.json"
        original = meta.read_text()
        meta.write_text(json.dumps(json.loads(original) | {"limits": 123}))
        with self.assertRaisesRegex(ValueError, "conditions"):
            collect(ref, [part], 1)
        meta.write_text(original)
        rows = part / TOOLS[1] / "tasks.jsonl"
        rows.write_text(rows.read_text().splitlines()[0])
        with self.assertRaisesRegex(ValueError, "Unpaired"):
            collect(ref, [part], 1)


if __name__ == "__main__":
    unittest.main()
