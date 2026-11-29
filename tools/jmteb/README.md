# knowledge-nest-jmteb

Knowledge-Nest の検索を、JMTEB の検索タスクで測る道具です。タスク・データ・採点は [jmteb-rust](https://crates.io/crates/jmteb-rust) が持ち、この道具は出荷する `nest` の CLI を jmteb-rust の `Retriever` に包むだけです。製品のコードはリンクしないので、利用者が動かすのと同じ形で測れます。

- データは jmteb-rust が固定したリビジョンとハッシュのものを使い、採点は MTEB（pytrec_eval）と同じです。公開されているモデルの nDCG@10 と、同じデータ・同じ定義で並べられます。
- 設定（`KnowledgeNestfile.yaml`）を複数渡すと、最初の設定を基準に、同じ質問どうしで比べます。差の95%区間と符号検定は `nest report compare` と同じ計算です。
- 製品にも npm パッケージにも含めません。`tools/hannoy` と同じく、ルートのクレートとは別の `Cargo.lock` を持ちます。

## 動かし方

先にリポジトリのルートで `npm ci`、`npm run build`、`npm --prefix tools/rag ci` を済ませ、`tools/rag/cli.mjs` が動くようにします。

```sh
cargo run --release --manifest-path tools/jmteb/Cargo.toml -- \
  --config benches/retrieval/keyword.yaml \
  --config benches/retrieval/hybrid.yaml \
  JaGovFaqsRetrieval
```

- 設定は `benches/retrieval/` のものをそのまま使えます。自前のベンチマーク（`benches/retrieval.mjs`）と同じ設定で測るので、両方の結果を並べて読めます。設定の `top_k` は、`--top-k`（`nest search --limit`）で上書きされます。
- タスクを省くと `NLPJournalTitleAbsRetrieval.V2` を測ります。数十秒で終わる確認用のタスクです。
- `--stage 1` で、jmteb-rust の段階1の5タスクを測ります。
- `hybrid.yaml` は、Ollama の ruri-v3（`hf.co/Targoyle/ruri-v3-310m-GGUF:Q8_0`）を `127.0.0.1` で使います。
- 結果は `tools/jmteb/results/<設定の名前>/` に入ります（リポジトリには入れません）。

| ファイル | 中身 |
| --- | --- |
| `<タスク>.json`・`summary.json` | JMTEB v2 と同じ形の結果（jmteb-rust の `JmtebFiles`） |
| `KnowledgeNestfile.yaml` | 測った設定の写し |
| `knowledge-nest.json` | `nest` の版、タスクごとの構築の時間と `build --json` の結果、検索の p50・p95、受け付けなかった質問 |
| `<タスク>.queries.jsonl` | 質問ごとの値（`ndcg_at_10` など）と上位10件の文書の ID。1行に1問 |

| オプション | 既定 | 意味 |
| --- | --- | --- |
| `--config <file>` | なし（必須） | 測る設定。並べた順に測り、最初を基準にする |
| `--stage <n>` | なし | jmteb-rust の段階のタスクをすべて測る |
| `--split <name>` | JMTEB v2 の分割 | すべてのタスクでこの分割を測る（MLDR は既定で dev） |
| `--top-k <n>` | 100 | 1回の検索で求める文書の数（`nest search --limit`） |
| `--jobs <n>` | CPU の数（8まで） | 同時に走らせる `nest search` の数 |
| `--nest <file>` | このチェックアウトの `tools/rag/cli.mjs` | `.mjs` なら node で、ほかは実行ファイルとして動かす |
| `--output <dir>` | `tools/jmteb/results` | 結果の置き場所 |
| `--cache-dir <dir>`・`--offline` | jmteb-rust の既定 | データのキャッシュ |
| `--keep` | 消す | 一時フォルダのプロジェクトを残す |

## 測り方

1. タスクごとに、一時フォルダに `nest init rag --no-llm --no-embedding` で新しいプロジェクトを作り、設定ファイルを置き換えます。
2. 文書を1件ずつ `docs/<番号>.txt` に書きます。中身は jmteb-rust が渡す、MTEB と同じく題と本文をつないだ文字列です。ファイル名は文書の並びの番号で、検索の結果をこの番号で文書の ID に戻します。
3. `nest build` で構築し、その時間を測ります。
4. 質問ごとに `nest search --limit <top-k> --json -- <質問>` を実行し、`data.results` の `document_id` を文書の ID に戻します。同じ文書の2件目以降のチャンクは除きます（jmteb-rust と同じく、最初に現れた順位を使います）。
5. 採点は jmteb-rust が行います。

- `nest search` が質問そのものを受け付けなかったとき（`INVALID_ARGUMENT`。たとえばキーワード検索の語の数の上限を超える長い質問）は、何も見つからなかった質問として数えます。製品を今の動きのまま測るためで、質問を道具の側で縮めることはしません。受け付けなかった質問の数を表の `Refused queries` と `knowledge-nest.json` の `refused` に出します。ほかの失敗では止まります。

- 利用者のグローバル設定（`~/.knowledge-nest/config.yaml`）は使いません。`KNOWLEDGE_NEST_GLOBAL_CONFIG` に、ない名前のファイルを渡すので、測る中身は渡した設定ファイルだけで決まります。
- 一時フォルダは実行ごとに新しく作り、終わったら消します。消す前に、この道具が作ったフォルダであることを確かめます。

## 公平に比べるための決まり

- **test の値を見て手法を調整しない。** 調整には MLDR の dev と、`benches/retrieval/` の自前の評価ケースを使います。test は報告に使います。
- **小さい差は、質問ごとの比較で判断する。** 平均の差だけでなく、95%区間と、良くなった・悪くなった質問の数を見ます。MLDR は200問しかなく、平均の95%区間が ±0.06 ほどあります。
- **埋め込みの量子化による差を差し引いて読む。** Ollama の ruri-v3（Q8_0）は、公開値（元の重み）より JaGovFaqs で約 0.007 低く出ます（jmteb-rust の README の確認）。公開値との差がこれより小さければ、手法の差とは言えません。
- **公開値は埋め込みモデル単体の値。** Knowledge-Nest の値は、チャンクの切り方・融合などを含む検索全体の値です。同じデータ・同じ採点で並べた値として扱います。
- 測った値は `docs/benchmarks.md` に、日付・コミット・環境とともに記録します。
