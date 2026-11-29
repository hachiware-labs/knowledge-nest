# knowledge-nest-jmteb 要件定義書

2026年11月28日 初版（jmteb-rust の要件として）。2026年11月29日、jmteb-rust を別のリポジトリのクレートとして公開したので、Knowledge-Nest の側でそれを使う道具の要件に書き直した。

## 1 目的

Knowledge-Nest の検索を、JMTEB（Japanese Massive Text Embedding Benchmark）の検索タスクで測る。

- **水準を知る。** 公開されているモデルの値と、同じデータ・同じ定義の nDCG@10 で並べる。`benches/retrieval.mjs` は自前の文書と評価ケースで手法同士を比べるもので、外の値とは比べられない。
- **手法の良し悪しを外のデータでも確かめる。** 辞書、ベクトル検索、融合、リランカー、チャンクの切り方を変えたとき、自前のベンチマークだけに合わせた変更になっていないかを見る。

## 2 位置づけ

| 項目 | 内容 |
| --- | --- |
| タスク・データ・採点 | [jmteb-rust](https://crates.io/crates/jmteb-rust)（別のリポジトリ、`hachiware-labs/jmteb-rust`）が持つ。版は `=0.1.0` に固定する |
| この道具 | `tools/jmteb/` の実行ファイル `knowledge-nest-jmteb`。jmteb-rust の `Retriever` を、出荷する CLI（`nest`）で実装する |
| 配布 | しない。製品（npm パッケージ）に含めない。`publish = false` |
| 依存の分離 | `tools/hannoy` と同じく、ルートのクレートのワークスペースに入れず、`Cargo.lock` も別に持つ。製品の依存は増やさない |
| 製品との関係 | 製品のコードはリンクしない。CLI を子プロセスとして動かし、利用者と同じ形で測る。製品の仕様は変えない |

jmteb-rust が持つもの（タスクの定義、データのリビジョンとハッシュ、件数の確認、MTEB と同じ採点、公開値、JMTEB v2 と同じ結果のファイル）は、ここでは要件にしない。jmteb-rust の README を正とする。

## 3 機能要件

### F1 実行

```text
knowledge-nest-jmteb --config <KnowledgeNestfile.yaml> [--config <file> ...] [--stage <n>] [--split <name>] [--top-k <n>] [--jobs <n>] [--nest <file>] [--output <dir>] [task ...]
```

- `--config` を並べた順に測り、最初のものを基準とする。
- タスクを省いたときは `NLPJournalTitleAbsRetrieval.V2`（確認用）を測る。`--stage` で jmteb-rust の段階のタスクをすべて測る。
- `--split` を省いたときは、jmteb-rust の既定（JMTEB v2 と同じ。MLDR は dev、ほかは test）を使う。
- `--nest` を省いたときは、このチェックアウトの `tools/rag/cli.mjs` を node で動かす。

### F2 索引を作る

- タスクごとに、実行ごとに新しく作った一時フォルダの中に、`nest init rag --no-llm --no-embedding` でプロジェクトを作り、`KnowledgeNestfile.yaml` を渡された設定で置き換える。
- 文書を1件ずつ `docs/<番号>.txt` に書く。番号は jmteb-rust が渡す文書の並びの位置（6桁）で、中身は jmteb-rust が渡す文字列（MTEB と同じく題と本文をつないだもの）である。
- `nest build --json` で構築し、全体の時間を道具の側で測る。`build --json` の結果は、そのまま記録する。
- 前のタスクのプロジェクトは、次のタスクの索引を作る前に消す。

### F3 検索する

- 質問ごとに `nest search --limit <top-k> --json -- <質問>` を実行する。質問の前に `--` を置き、`-` で始まる質問をオプションとして読ませない。
- `--limit` は設定の `retrieval.*.top_k` より優先される（2026年11月29日に確かめた）。設定の `top_k` が10でも、`--top-k` の件数まで候補を得る。
- `data.results` の `document_id`（`docs:000042.txt` の形）から番号を取り、文書の ID に戻す。番号のない結果や、コーパスにない番号が返ったら止める。
- 同じ文書の2件目以降のチャンクは除き、最初に現れた順位を使う。点数で並べ替えない。
- `nest search` が質問を受け付けなかったとき（`search` の段の `INVALID_ARGUMENT`）は、何も見つからなかった質問として数え、その数と理由を結果に出す。製品を今の動きのまま測るためで、質問を縮めない。JaGovFaqs には、キーワード検索の上限（64語）を超える質問がある（2026年11月29日に確かめた）。
- `--jobs` 件の検索を同時に走らせる。ほかの失敗では、どの質問で失敗したかを示して止める。
- 検索ごとの時間（CLI の起動を含む）を測り、タスクごとに p50・p95 を出す。

### F4 比べる

- 2つ目以降の設定を基準と、同じ質問どうしの nDCG@10 で比べる。
- タスクごとに、差の平均、95%区間、良くなった質問と悪くなった質問の数、符号検定の p 値を出す。
- 区間と符号検定の計算は `nest report compare`（`src/eval_report.rs`）と同じにする。区間は質問を単位とした1000回のブートストラップで、乱数の種も同じものを使う。

### F5 出力

- 標準出力に、設定ごとの Markdown の表（jmteb-rust の `Results::table`：nDCG@10・Recall@10・MRR@10・公開値との差）と、構築・検索の時間の表、比較の表を出す。`docs/benchmarks.md` にそのまま貼れる形にする。
- `--output`（既定は `tools/jmteb/results`）の `<設定の名前>/` に、次を書く。リポジトリには入れない。

| ファイル | 中身 |
| --- | --- |
| `<タスク>.json`・`summary.json` | jmteb-rust の `JmtebFiles`（JMTEB v2 と同じ形） |
| `KnowledgeNestfile.yaml` | 測った設定の写し |
| `knowledge-nest.json` | 設定のパス、`nest` の版、`--top-k`・`--jobs`、タスクごとの文書数・構築の時間・`build --json` の結果・検索の p50 と p95・受け付けなかった質問の数と理由 |
| `<タスク>.queries.jsonl` | 質問ごとの値と上位10件の文書の ID（jmteb-rust の `QueryResult`）。どの質問で良くなり、悪くなったかを調べるのに使う |

## 4 非機能要件

| ID | 項目 | 要件 |
| --- | --- | --- |
| N1 | 再現性 | 利用者のグローバル設定を使わない（`KNOWLEDGE_NEST_GLOBAL_CONFIG` に、ない名前のファイルを渡す）。測る中身は渡した設定ファイルだけで決まる。設定の写しと `nest` の版を結果に残す |
| N2 | 安全 | 一時フォルダは実行ごとに新しく作り、終わったら消す。消す前に、一時フォルダの直下にある、道具の接頭辞（`knowledge-nest-jmteb-`）を持つフォルダか、その中のフォルダであることを確かめる（`benches/retrieval.mjs` と同じ） |
| N3 | 依存 | jmteb-rust は `default-features = false`（clap を入れない）で版を固定する。ほかの依存は `serde_json` だけにする |
| N4 | 環境 | Windows と Linux で動く。Ollama は `127.0.0.1` で指定する。`localhost` だと、この Windows マシンでは検索のたびに約2秒かかった |
| N5 | 試験 | 文書の ID の戻し方、符号検定、区間、百分位に単体試験を持つ。CI で `cargo fmt`・`cargo clippy`・`cargo test` を回す |

## 5 運用の決まり

- 公開値と比べるのは評価の分割だけとし、その値を見て手法を調整しない。
- 手法の調整には、MLDR の dev（MTEB の test と比べる場合）と、`benches/retrieval/` の自前の評価ケースを使う。
- 小さい差は、平均ではなく、F4 の質問ごとの比較で判断する。MLDR は200問しかなく、平均の95%区間が ±0.06 ほどある。
- Ollama の ruri-v3（Q8_0）は、公開値（元の重み）より JaGovFaqs で約 0.007 低く出る（jmteb-rust の README）。公開値との差がこれより小さいときは、手法の差とは言わない。
- 公開値は埋め込みモデル単体の値で、Knowledge-Nest の値はチャンクの切り方・融合などを含む検索全体の値である。並べるときはそう書き添える。
- 測った値は `docs/benchmarks.md` に、日付・コミット・環境とともに記録する。

## 6 決めたこと

| 項目 | 決め | 理由 |
| --- | --- | --- |
| タスク・採点の置き場所 | jmteb-rust（別のクレート）に置き、ここには持たない | どの RAG でも同じ物差しで測れるようにするため、検索の仕組みを知らない一般向けのクレートにした |
| 検索システムとのつなぎ | jmteb-rust の `Retriever` を、この道具で実装する。子プロセスとのやり取りの決まりは jmteb-rust に持たせない | Rust の外のシステムは、jmteb-rust の `export` で BEIR の形に書き出して測れる |
| 文書の書式 | `.txt` | 題を見出しにした `.md` にすると、見出しの扱いがチャンクの切り方に効く |
| 文書のファイル名 | 文書の並びの番号 | データの ID には、ファイル名に使えない文字が入りうる |
| 検索の方法 | 質問ごとに CLI を起動する | 1回が約0.13秒（2026年11月29日、Windows）で、8件ずつ同時に走らせれば JaGovFaqs の2,048問も1分ほどで終わる。`nest serve` を立てる手間に見合わない |
| 比べる設定 | `benches/retrieval/keyword.yaml`・`hybrid.yaml` をそのまま使う | 自前のベンチマークと同じ設定で測れば、両者の結果を並べて読める |

## 7 未決事項

| 項目 | 内容 | 決め方 |
| --- | --- | --- |
| 文脈の回収 | 決まった文字数の文脈に正解の文書が入った質問の割合（RAG で大事な値）。JMTEB の指標にはない | `nest search` が返す `context` の出典の範囲から測れる。MLDR を測るときに要るか決める |
| 確認モードの許容差 | Knowledge-Nest で動かした ruri-v3 のベクトル検索だけの設定と、公開値の差をどこまで許すか | ベクトル検索だけの設定で TitleAbs と JaGovFaqs を測ってから決める |
| 大きいタスク | MLDR（1万件、長い文書）と、将来の JMTEB-lite の大きいタスクの構築の時間 | 段階2を測ってから決める |

## 8 参考

- [jmteb-rust（crates.io）](https://crates.io/crates/jmteb-rust)、[GitHub](https://github.com/hachiware-labs/jmteb-rust)
- [JMTEB（GitHub）](https://github.com/sbintuitions/JMTEB)
- [ruri-v3-310m](https://huggingface.co/cl-nagoya/ruri-v3-310m)
- Knowledge-Nest の評価：[evaluation.md](../../docs/evaluation.md)、[benchmarks.md](../../docs/benchmarks.md)
