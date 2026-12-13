import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

import numpy as np

from compare_mldr import (compare, fixed_excerpts, fuse, input_report, metrics, model_report,
                          passage_start, ranking, read_rows, report)


class ComparisonTests(unittest.TestCase):
    def test_fixed_excerpts_rejects_shift_and_candidate_change(self):
        with TemporaryDirectory() as directory:
            project = Path(directory)
            (project / "docs").mkdir()
            text = "あ" * 200 + "東京駅"
            (project / "docs" / "a").write_text(text, encoding="utf8")
            row = dict(question="東京駅", ids=["docs:a"], starts=[23])
            cached = dict(question="東京駅", hits=[dict(doc="docs:a", span=[0, 203], text=text)])
            self.assertEqual(fixed_excerpts(project, row, cached), [text[23:]])
            for change in [dict(ids=["docs:b"]), dict(starts=[22]), dict(starts=[]),
                           dict(question="大阪駅")]:
                with self.assertRaises(ValueError):
                    fixed_excerpts(project, row | change, cached)

    def test_model_comparison_with_empty_query_results(self):
        a = dict(logits=[1, 0], ms=2)
        b = dict(logits=[0, 1], ms=3)
        empty = dict(logits=[], ms=0)
        rows = [dict(ids=["a", "b"], gold="b", xsmall=a, small=b),
                dict(ids=[], gold="c", xsmall=empty, small=empty)]
        result = model_report(rows)
        self.assertEqual(result["small"]["ndcg10"], .5)
        self.assertEqual(result["small"]["first"], 1)
        self.assertEqual(result["small_vs_xsmall"]["better"], 1)
        self.assertEqual(result["small_vs_xsmall"]["same"], 1)
        self.assertEqual(result["xsmall"]["vs_keyword"]["same"], 2)
        self.assertEqual(result["small"]["top10"], result["keyword"]["top10"])

    def test_passage_stays_in_hit_and_prefers_distinct_pairs(self):
        text = "東京駅ああああ東京駅"
        hit = dict(span=[3, len(text)], text=text[3:])
        self.assertEqual(passage_start("ああ東京駅", text, hit, 3), 5)  # ああ東 wins the tie
        self.assertEqual(passage_start("東京駅", text, hit, 3), 7)
        self.assertEqual(passage_start("不一致", text, hit, 3), 3)

    def test_short_end_hit_and_invalid_offsets(self):
        hit = dict(span=[3, 5], text="de")
        self.assertEqual(passage_start("de", "abcde", hit, 4), 1)
        self.assertEqual(passage_start("de", "abcde", hit), 0)
        with self.assertRaises(ValueError):
            passage_start("de", "abcdf", hit)

    def test_input_comparison_checks_previous_ranking(self):
        common = dict(identity=["build", "search"], question="q", gold="a")
        ids = ["a", "b"]
        lead = dict(logits=[0, 1], ms=2)
        match = dict(logits=[1, 0], ms=3)
        old = dict(**common, candidates=dict(keyword=ids), ce=dict(keyword=lead))
        row = dict(**common, ids=ids, lead=lead, match=match, selection_ms=1)
        result = input_report([row], [old])
        self.assertEqual(result["previous_losses"]["recovered"], 1)
        self.assertEqual(result["match_vs_keyword"]["same"], 1)
        with self.assertRaises(ValueError):
            input_report([dict(row, lead=match)], [old])

    def test_rejects_mixed_builds_and_duplicate_questions(self):
        with TemporaryDirectory() as directory:
            path = Path(directory) / "cases.jsonl"
            rows = [dict(question=str(i), identity=["build", "search"]) for i in range(200)]
            for last in (dict(question="199", identity=["other", "search"]), rows[0]):
                path.write_text("\n".join(map(json.dumps, rows[:-1] + [last])), encoding="utf8")
                with self.assertRaises(ValueError):
                    read_rows(path)

    def test_fusion_counts_shared_documents_once_and_caps_at_100(self):
        ids = list(range(100))
        result = fuse(ids, [2, 100, 101])
        self.assertEqual(result[:3], [0, 2, 1])
        self.assertEqual(len(set(result)), 100)
        self.assertEqual(len(result), 100)

    def test_rerank_preserves_tail_and_breaks_ties_by_input_order(self):
        ids = list(range(100))
        self.assertEqual(ranking(ids, [0] * 20), ids)
        self.assertEqual(ranking(ids, list(range(20))), ids[:20][::-1] + ids[20:])
        for scores in ([0], [np.nan] * 20):
            with self.assertRaises(ValueError):
                ranking(ids, scores)

    def test_cutoffs_and_missing_gold(self):
        ids = list(range(100))
        self.assertEqual(metrics(ids, 9), [1 / np.log2(11), True, True])
        self.assertEqual(metrics(ids, 10), [0, False, True])
        self.assertEqual(metrics(ids, 99), [0, False, True])
        self.assertEqual(metrics(ids, 100), [0, False, False])

    def test_no_hits_still_counts_as_a_miss(self):
        methods = dict(keyword=[], vector=[1], fusion=[1])
        row = dict(gold=1, candidates=methods, ms=dict.fromkeys(methods, 5),
                   ce={k: dict(logits=v, ms=0) for k, v in methods.items()})
        results = report([row])
        self.assertEqual(results["keyword+ce"]["recall100"], 0)
        self.assertEqual(results["fusion"]["recall100"], 1)
        self.assertEqual(results["fusion"]["recall_at_keyword_count"], 0)

    def test_paired_bootstrap(self):
        result = compare(np.array([1., 0., -1.]), np.array([[0, 0, 0], [2, 2, 2]]))
        self.assertEqual(result["diff"], 0)
        np.testing.assert_allclose(result["ci95"], [-.95, .95])
        self.assertEqual([result[k] for k in ("better", "worse", "same")], [1, 1, 1])

    def test_compare_against_both_retrieval_and_keyword(self):
        methods = dict(keyword=[1], vector=[2, 1], fusion=[1, 2])
        row = dict(gold=1, candidates=methods, ms=dict.fromkeys(methods, 5),
                   ce={k: dict(logits=v, ms=2) for k, v in methods.items()})
        results = report([row])
        self.assertEqual(results["vector+ce"]["vs_before"]["same"], 1)
        self.assertEqual(results["vector+ce"]["vs_keyword"]["worse"], 1)
        self.assertEqual(results["fusion+ce"]["p95_ms"], 7)


if __name__ == "__main__":
    unittest.main()
