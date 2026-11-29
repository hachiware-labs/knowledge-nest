# キーワード検索のベンチマーク

`benches/keyword.mjs` は Node.js API で合成 Markdown を登録し、同一プロセスからキーワード検索を順次実行します。検索語には文書ごとに異なる識別子を含め、正解は対応する文書1件とします。

## 再現する

```sh
npm run build
npm run bench -- 1000 300
npm run bench -- 10000 300
```

第1引数は文書数、第2引数は計測する問い合わせ数です。索引付きストアを開き直した後、初回の検索を単独で計測し、後続の上位10件検索で p50・p95・p99 を測ります。`ingestMs` は生成済み資料の読み取りと索引登録にかかった時間です。`rssMiB` は計測終了時のプロセス全体の RSS です。

## Windows x64 での実測

2026年11月15日、コミット `5a310c6` のチェックアウトで各規模を1回ずつ順に実行しました。環境は Windows 11 Pro 10.0.26300、AMD Ryzen AI Max+ 395（16コア、32スレッド）、メモリ約64 GiB、Node.js 22.17.1 です。

| 文書数 | チャンク数 | 索引登録 | 初回検索 | 検索 p50 / p95 / p99 | Rust 側 p95 | RSS | Recall@10 / nDCG@10 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1,000 | 2,000 | 4.68秒 | 0.879 ms | 0.195 / 0.356 / 0.480 ms | 0.210 ms | 46.5 MiB | 1.00 / 1.00 |
| 10,000 | 20,000 | 44.45秒 | 1.565 ms | 1.057 / 1.541 / 1.781 ms | 1.392 ms | 47.1 MiB | 1.00 / 1.00 |

## CLI の初回構築と工程別の時間

同じ Windows マシンで2026年11月15日に測定しました。計測に使った `benches/cli-build.mjs` と CLI はコミット `458be91` の内容です。各規模のプロジェクトを新規作成して1回ずつ計測しています。MCP の標準 Lindera/IPADIC キーワード索引を使い、OCR と埋め込みは無効です。各資料は見出しと短い日本語1文の Markdown です。資料生成と CLI の初期化は計測に含みません。

```sh
node benches/cli-build.mjs 1000 10000
```

| 文書数 | 全体 | source（走査・抽出・保存） | transform（正規化・分割・保存） | index（索引作成・確定） |
| --- | --- | --- | --- | --- |
| 1,000 | 6.561秒 | 1.758秒 | 1.002秒 | 3.794秒 |
| 10,000 | 65.356秒 | 17.121秒 | 10.466秒 | 37.762秒 |

工程時間は `build --json` の `data.stages.<段階>.elapsed_ms` で確認できます。全体にはロック取得などの時間も含まれます。1回ずつの計測なので、実行環境やキャッシュの状態で変わります。今回の合成資料では索引作成が最も長く、走査・抽出が続きます。

PDF・OCR、ベクトル検索、回答生成は別の条件で計測します。実資料に対する検索品質は、質問と正解の引用を使って測れます。 [評価の手順](evaluation.md)

## 検索品質の基準

`benches/retrieval.mjs` は、決まった文書と評価ケースで MCP・RAG の検索品質を測ります。検索の手法（[retrieval-techniques.md](retrieval-techniques.md)）を足すときは、ここで基準と比べます。

```sh
npm run build
node benches/retrieval.mjs
node benches/retrieval.mjs benches/retrieval/hybrid.yaml candidate.yaml
```

引数を省くと、`benches/retrieval/keyword.yaml` と `benches/retrieval/hybrid.yaml` を順に測ります。設定ファイルごとに一時フォルダに新しいプロジェクトを作り、文書を入れて構築し、ケースを取り込んで `dev` の分割を評価します。最初の設定ファイルが基準で、ほかの設定はケースごとの差と符号検定の p で比べます。`hybrid.yaml` には、Ollama の ruri-v3（`hf.co/Targoyle/ruri-v3-310m-GGUF:Q8_0`）が要ります。

| ファイル | 中身 |
| --- | --- |
| `benches/retrieval/corpus/` | `docs/` の日本語の文書23件の写し（2026年11月23日）。設計仕様の2件（`knowledge-nest-spec.md`、`data-management.md`）は除いた |
| `benches/retrieval/cases.jsonl` | 評価ケース106件。`dev` 78件、`test` 28件（5文書のケースすべて）。`eval-data export` の形 |
| `benches/retrieval/keyword.yaml` | `nest init rag` の設定。キーワード検索だけ。チャンクは800文字、文脈の予算は4000文字 |
| `benches/retrieval/hybrid.yaml` | キーワード検索とベクトル検索を `fusion.rrf` で融合する。ruri-v3 の接頭辞（`検索文書: `、`検索クエリ: `）を付ける |
| `benches/retrieval/vector.yaml` | `hybrid.yaml` からキーワード検索と融合を除いた、ベクトル検索だけの設定（2026年11月29日に追加）|

**評価ケースの作り方。** 文書ごとに3〜8件、種類がおよそ同じ数になるように作りました。`lexical` 17件、`paraphrase` 35件、`identifier` 28件、`variant` 26件です。`variant` は、同義語や表記ゆれへの対策（[retrieval-techniques.md](retrieval-techniques.md) の9）を測るためのものです。文書は「索引」「文脈」「フォルダ」「埋め込み」「ユーザー」と書き、質問は「インデックス」「コンテキスト」「ディレクトリ」「エンベディング」「ユーザ」のように別の書き方をします。

- `eval-data generate` を `qwen3:4b` で試しましたが、使えませんでした。質問の多くは文書の文の写しか見出しで、種類はほぼすべて `lexical` でした。`variant` と `paraphrase` は作れませんでした。
- そこで、ケースはエージェント（Claude）が文書を読んで書き、別のエージェントが確認しました（`input_by: agent`、`reviewed_by.type: agent`）。
- 引用は文書の中に1度だけ現れる300文字以内の文です。ほかの文書に同じ答えが書かれている事実は避けました。
- 質問と引用の重なりが低いのに `lexical` とされていた7件は `paraphrase` に直しました。重なりの平均は `lexical` 0.50、`identifier` 0.46、`variant` 0.30、`paraphrase` 0.09 です。
- 人による確認はまだです。

**基準の値。** 2026年11月23日、コミット `c3067cd` に、このベンチマークを足す変更を加えた状態で測りました。環境は上と同じ Windows マシンです。`dev` の78件の値です。

| 設定 | 文脈の回収 | 回収@1 | 回収@3 | 回収@10 | MRR@10 | nDCG@10 | 根拠の割合 | 検索 p50 | 構築 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `keyword` | 0.513 | 0.513 | 0.628 | 0.859 | 0.597 | 0.658 | 0.007 | 1.9 ms | 0.3秒 |
| `hybrid` | 0.590 | 0.513 | 0.654 | 0.859 | 0.615 | 0.673 | 0.008 | 20 ms | 6.1秒 |

種類ごとの値（MRR@10 と文脈の回収）:

| 種類 | 件数 | 重なり | `keyword` MRR | `hybrid` MRR | `keyword` 文脈 | `hybrid` 文脈 |
| --- | --- | --- | --- | --- | --- | --- |
| `lexical` | 11 | 0.50 | 0.886 | 0.861 | 0.727 | 0.818 |
| `identifier` | 20 | 0.46 | 0.752 | 0.721 | 0.650 | 0.650 |
| `variant` | 19 | 0.30 | 0.599 | 0.680 | 0.526 | 0.684 |
| `paraphrase` | 28 | 0.09 | 0.371 | 0.400 | 0.321 | 0.393 |

- **ベクトル検索を足すと、文脈の回収が上がる。** 6件で良くなり、悪くなった質問はありません（p = 0.031）。MRR@10 は14件で良くなり16件で悪くなり、差は誤差と区別できません（p = 0.86）。回収@1 は同じです。
- **言い換えと表記ゆれが弱い。** `paraphrase` の MRR は `lexical` の半分以下です。`variant` は、キーワード検索だけでは `lexical` より0.29低くなります。ベクトル検索で0.08上がりますが、差は残ります。同義語と表記ゆれへの対策は、`variant` の行で測れます。
- **見つからなかった根拠のほとんどは、文脈の予算が足りなかったもの。** `keyword` で見つからなかった38件のうち、35件が `over_budget` で、`not_retrieved` は3件です（`hybrid` では32件と0件）。抜粋は行の単位で広がり、これらの文書は段落を1行に書くので、1つの抜粋が1500文字ほどになります。4000文字の文脈には2〜3件しか入りません。根拠の割合が1%に満たないのも、そのためです。チャンクを行の途中で止める、文脈の予算を増やす、の効果は、この行で測れます。
- **Ollama は `127.0.0.1` で指定する。** `http://localhost:11434` と書くと、この Windows マシンでは、検索のたびの埋め込みの要求に約2秒かかりました（検索 p50 は2073 ms）。`127.0.0.1` では20 ms で、値は同じです。

`test` の分割は、手法を選び終えた後の確認に取っておきます。

## JMTEB の検索タスク

`tools/jmteb` は、JMTEB の検索タスクで、公開されているモデルと同じデータ・同じ採点の値を出します。タスク・データ・採点は [jmteb-rust](https://crates.io/crates/jmteb-rust) が持ち、この道具は `nest` の CLI で索引を作って検索します。上の自前のベンチマークと同じ設定ファイルを使います。 [使い方と、公平に比べるための決まり](../tools/jmteb/README.md)

```sh
npm run build
cargo run --release --manifest-path tools/jmteb/Cargo.toml -- \
  --config benches/retrieval/vector.yaml --config benches/retrieval/hybrid.yaml \
  --config benches/retrieval/keyword.yaml \
  NLPJournalTitleAbsRetrieval.V2 JaGovFaqsRetrieval
```

`benches/retrieval/vector.yaml` は、`hybrid.yaml` からキーワード検索と融合を除いた、ruri-v3 のベクトル検索だけの設定です。

**最初の値。** 2026年11月29日、コミット `247407e` に `vector.yaml` を足した状態で測りました。環境は上と同じ Windows マシンです。分割は test、`--top-k 100`、`--jobs 8` です。公開値は ruri-v3-310m（MTEB、元の重み）の nDCG@10 です。

| タスク | 設定 | nDCG@10 | Recall@10 | MRR@10 | 公開値 | 構築 | 検索 p50 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `NLPJournalTitleAbsRetrieval.V2` | `vector` | 0.983 | 0.996 | 0.979 | 0.978 | 17秒 | 152 ms |
| `NLPJournalTitleAbsRetrieval.V2` | `hybrid` | 0.969 | 0.996 | 0.960 | 0.978 | 18秒 | 168 ms |
| `NLPJournalTitleAbsRetrieval.V2` | `keyword` | 0.964 | 0.990 | 0.955 | 0.978 | 0.5秒 | 127 ms |
| `JaGovFaqsRetrieval` | `vector` | 0.762 | 0.885 | 0.722 | 0.773 | 442秒 | 446 ms |
| `JaGovFaqsRetrieval` | `hybrid` | 0.690 | 0.879 | 0.627 | 0.773 | 486秒 | 437 ms |
| `JaGovFaqsRetrieval` | `keyword` | 0.611 | 0.762 | 0.563 | 0.773 | 9.2秒 | 212 ms |

`vector` を基準にした nDCG@10 の差（同じ質問どうし）:

| タスク | 設定 | 差 | 95%区間 | 良くなった / 悪くなった質問 | 符号検定の p |
| --- | --- | --- | --- | --- | --- |
| `NLPJournalTitleAbsRetrieval.V2` | `hybrid` | −0.014 | −0.023 〜 −0.007 | 8 / 30 | < 0.001 |
| `NLPJournalTitleAbsRetrieval.V2` | `keyword` | −0.019 | −0.030 〜 −0.010 | 8 / 28 | 0.001 |
| `JaGovFaqsRetrieval` | `hybrid` | −0.073 | −0.082 〜 −0.063 | 167 / 768 | < 0.001 |
| `JaGovFaqsRetrieval` | `keyword` | −0.151 | −0.166 〜 −0.136 | 200 / 734 | < 0.001 |

- **ベクトル検索は、ruri-v3 の力をほぼそのまま出せている。** `vector` は公開値と TitleAbs で +0.005、JaGovFaqs で −0.010 の差です。jmteb-rust の Ollama の例（JaGovFaqs 0.766）とも近く、差は量子化（Q8_0）の範囲です。チャンクに分けても、短い文書のタスクでは値を損なっていません。
- **キーワード検索は、文字2文字組の BM25 と同じ水準。** jmteb-rust の README の値（TitleAbs 0.966、JaGovFaqs 0.607）とほぼ同じです。
- **JMTEB では、融合するとベクトル検索だけより下がる。** JaGovFaqs で −0.073、悪くなった質問が良くなった質問の4倍以上です。言い換えの多いタスク（質問と正解の重なり 0.40）で、重みが同じ RRF では、キーワード検索の順位が強く効きすぎています。
- **自前のベンチマークでは、逆にベクトル検索だけが大きく劣る。** 上の `benches/retrieval.mjs` の `dev` 78件で、`vector` は `hybrid` より文脈の回収が 0.205 低い値でした（20件で悪くなり4件で良くなった、p = 0.002）。nDCG@10 も平均で 0.168 低くなりましたが、質問の数では30件で悪く22件で良く、符号検定では差と言えません（p = 0.33）。識別子（`identifier`）と言葉どおりの質問（`lexical`）で特に弱くなります。製品の文書には型番や設定名が多いので、キーワード検索は外せません。
- **融合の重みは、`dev` で決める。** 検索モジュールの `weight`（`fusion.rrf` で各順位に掛ける重み）で、ベクトル検索を重くする余地があります。JaGovFaqs には test しかないので、この値を見て重みを決めてはいけません。自前の `dev` と MLDR の dev で重みを選び、JaGovFaqs の test は選んだ後に一度だけ確かめます。
- **JaGovFaqs の3問は、キーワード検索が受け付けない。** 上限（64語）を超える長い質問で、`INVALID_ARGUMENT` を返します。`keyword` と `hybrid` はこの3問で何も返さず、道具はそれを何も見つからなかった質問として数えています（平均への影響は最大 0.0015）。`vector` はこの3問にも答えます。
- 検索の時間は、1回ごとに CLI を起動する時間を含みます。`vector` と `hybrid` の構築の時間は、ほぼすべてが Ollama での埋め込みです。
