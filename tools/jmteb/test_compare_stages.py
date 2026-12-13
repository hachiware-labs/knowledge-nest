import unittest

from compare_stages import blend, compare, metrics, rank_band, reports


class StageTests(unittest.TestCase):
    def test_rank_bands_and_case_pairing(self):
        def row(i, rank):
            return dict(id=i, group="doc", scores={"mrr@100": 1 / rank if rank else 0,
                                                    "ndcg@10": int(rank == 1)})
        self.assertEqual([rank_band(row(0, n)) for n in [1, 2, 3, 4, 10, 11, 100, 0]],
                         ["first", "2-3", "2-3", "4-10", "4-10", "11-100", "11-100", "outside100"])
        a = dict(dataset_id="set", source_id="src", method_id="m", split="test",
                 rows=[row(1, 2), row(2, 1)])
        b = dict(a, rows=[row(2, 4), row(1, 1)])
        self.assertEqual(reports(a, b, bands=True)["rank_transitions"],
                         {"2-3": {"first": 1}, "first": {"4-10": 1}})
        with self.assertRaises(ValueError):
            rank_band(row(1, 101))

    def test_blend_retains_tail_and_breaks_ties_by_retrieval_rank(self):
        ids = ["a", "b", "c"]
        self.assertEqual(blend(ids, [0, 1], 50), ids)
        self.assertEqual(blend(ids, [0, 1], 0), ["b", "a", "c"])
        self.assertEqual(blend(ids, [0, 1], 100), ids)
        self.assertEqual(metrics([], "x")["stage"], "missing")
        self.assertEqual(metrics(list(range(11)), 10)["stage"], "below10")

    def test_reject_mismatched_vectors(self):
        row = dict(ids=["a"], gold="a", identity=["build", "cfg"], question="q", split="dev")
        with self.assertRaises(ValueError):
            compare([row], [dict(row, question="wrong")])

    def test_report_pairs_by_id_and_groups_by_document(self):
        rows = [dict(id=i, group="doc", scores={"ndcg@10": 0}) for i in range(2)]
        a = dict(dataset_id="set", source_id="src", method_id="m", split="dev", rows=rows)
        b = dict(a, rows=[rows[1], dict(rows[0], scores={"ndcg@10": 1})])
        self.assertEqual(reports(a, b)["ci"], [.5, .5])
        with self.assertRaises(ValueError):
            reports(a, dict(b, split="test"))


if __name__ == "__main__":
    unittest.main()
