# jmteb-rust 要件定義書

2026年11月28日 初版。

## 1 目的

Knowledge-Nest の検索を、JMTEB（Japanese Massive Text Embedding Benchmark）の検索タスクで測る道具を作る。

- **水準を知る。** 公開されているモデルやシステムの値と、同じデータ・同じ定義の nDCG@10 で並べる。`benches/retrieval.mjs` は自前の文書と評価ケースで手法同士を比べるもので、外の値とは比べられない。
- **手法の良し悪しを外のデータでも確かめる。** 辞書、ベクトル検索、融合、リランカー、チャンクの切り方を変えたとき、自前のベンチマークだけに合わせた変更になっていないかを見る。

## 2 位置づけ

| 項目 | 内容 |
| --- | --- |
| パッケージ名 | `jmteb-rust` |
| 置き場所 | `tools/jmteb-rust/` |
| 配布 | しない。製品（npm パッケージ）に含めない。`publish = false` |
| 依存の分離 | `tools/hannoy` と同じく、ルートのクレートのワークスペースに入れず、`Cargo.lock` も別に持つ。製品の依存は増やさない |
| 製品との関係 | 出荷する CLI（`nest`）を子プロセスとして動かす。製品のコードを直接リンクしない。製品の仕様は変えない |

## 3 範囲

### 3.1 対象タスク

件数は2026年11月28日に Hugging Face の MTEB の写しで確かめた値である。

| 段階 | タスク（MTEB の写し） | 文書 | 質問 | 中身 |
| --- | --- | --- | --- | --- |
| 1 | `mteb/NLPJournalTitleAbsRetrieval.V2` | 637 | test 510 | 論文の題から概要を探す |
| 1 | `mteb/NLPJournalTitleIntroRetrieval.V2` | 637 | test 510 | 題から序論を探す |
| 1 | `mteb/NLPJournalAbsIntroRetrieval.V2` | 637 | test 510 | 概要から序論を探す |
| 1 | `mteb/NLPJournalAbsArticleRetrieval.V2` | 637 | test 510 | 概要から本文を探す |
| 1 | `mteb/JaGovFaqsRetrieval` | 22,794 | test 2,048 | 行政の FAQ。質問から回答を探す |
| 2 | `mteb/MultiLongDocRetrieval`（`ja`） | 10,000 | dev 200 / test 200 | 長い文書 |
| 2 | `mteb/MintakaRetrieval`（`ja`） | 1,592 | test 2,312 | 知識の質問 |
| 将来 | JMTEB-lite の JAQKET・MIRACL・Mr.TyDi・JaCWIR | 6.6万〜30万 | | Wikipedia、Web の記事 |
| 将来 | 並べ替えのタスク（JQaRA など） | | | リランカーの評価 |

段階1と段階2のタスクは、JMTEB と JMTEB-lite で中身が同じである。lite で小さくしたコーパスの値は本家の値と一致しないので、絶対値の比較には使わない。

取得するリビジョンは、F8 の公開値を出したときのデータのリビジョン（F8 の表）に固定する。2026年11月28日の時点で、`JaGovFaqsRetrieval` と `NLPJournalTitleAbsRetrieval.V2` の最新のコミットは、そのリビジョンと同じだった。

NLP Journal の4タスクでは、ruri-v3 の nDCG@10 が0.97〜1.00 で、ほぼ上限に達している。手法の差は出にくいので、主に、キーワード検索が上限から大きく離れていないかを見るのに使う。手法の差を見るのは、JaGovFaqs・MLDR・Mintaka である。

### 3.2 含まないもの

- Python と、JMTEB・MTEB の評価スクリプト
- 回答の生成と、その正しさの評価（allganize の RAG 評価データは別に扱う）
- 製品への取り込み機能（`eval-data import --format beir` など）
- モデルの学習や微調整

## 4 用語

| 用語 | 意味 |
| --- | --- |
| タスク | 1つのデータセットの、コーパス・質問・正解の対応（qrels）の組 |
| 設定 | Knowledge-Nest の `KnowledgeNestfile.yaml`。検索の手法を決める |
| 実行 | 1つのタスクを、1つ以上の設定で構築・検索・採点すること |
| 基準 | 実行に渡した最初の設定。ほかの設定はこれと比べる |
| 公開値 | 比べる相手の、公開されているタスクごとの値 |

## 5 機能要件

### F1 タスク定義

- タスクごとに次を道具の中に固定して持つ。
  - 取得元：Hugging Face のリポジトリ、リビジョン（コミットのハッシュ）、config、split
  - 期待する件数：文書、質問、正解の対応
  - ライセンス
  - 題と本文のつなぎ方（F3）
  - 比べる公開値の版（F8）
- `jmteb-rust tasks` で一覧を表示する。
- 取得した件数が期待と違えば、そのタスクを止めて理由を表示する。黙って続けない。

### F2 取得

- parquet ファイルを HTTPS で取得し、キャッシュに置く。キャッシュはリポジトリの外とし、場所は環境変数かオプションで変えられる。
- 取得したファイルのハッシュを記録し、2回目からはキャッシュを使う。キャッシュが揃っていれば、ネットワークなしで実行できる。
- Hugging Face のトークンは要らない（公開データだけを扱う）。

### F3 変換

- コーパスの1行を、プロジェクトの `docs/` の1文書にする。
  - 書式は `.txt` とし、題と本文のつなぎ方はタスクの定義に従う。MTEB が埋め込みの入力にするのと同じつなぎ方にする。
  - 文書の ID を、使える文字だけのファイル名にする。ID とファイル名の対応を保存し、採点で使う。
- 質問と正解の対応は、道具の中の評価ケースとして持つ。Knowledge-Nest の評価データには取り込まない（F5）。
- 正解の関連度（qrels の score）は、そのまま採点に使う。

### F4 実行

```text
jmteb-rust run <task>... --config <file> [--config <file> ...] [--split <name>] [--nest <path>] [--jobs <n>] [--output <dir>]
```

- 設定ごとに一時フォルダに新しいプロジェクトを作り（`nest init`）、文書を置き、設定ファイルを置いて `nest build` する。
- 質問ごとに `nest search <question> --limit <n> --json` を実行し、結果の `data.results` を受け取る。
- 同時に走らせる検索の数を `--jobs` で指定できる。
- `--limit` の既定は、上位10件に別々の文書が10件揃うだけの数とする（たとえば50件）。揃わなかった質問の数を結果に出す。
- `nest` の場所は `--nest` で指定できる。省いたときは `node tools/rag/cli.mjs` を使う。
- `--split` を省いたときは test を使う。dev のあるタスクでは dev も指定できる。
- 構築と検索の失敗は、どのタスク・設定・質問で起きたかを示して止める。

### F5 採点

- 検索結果を文書の ID でまとめ、同じ文書の2件目以降を除いて、文書の順位を作る。
- 次の指標を、質問ごとと平均で出す。

| 指標 | 定義 |
| --- | --- |
| nDCG@10 | 正解の関連度を利得とし、順位 r の割引を 1 / log2(r + 1) とする。理想の並びを1とする。MTEB と同じ定義 |
| Recall@10 | 正解の文書のうち、上位10件に入った割合 |
| MRR@10 | 最初に現れた正解の順位の逆数。10位より後なら0 |
| 検索の時間 | p50 と p95。CLI の起動を含む時間と、`nest` が報告する検索の時間を分けて出す |
| 構築の時間 | `nest build` の全体と、段階ごとの時間（`data.stages.<段階>.elapsed_ms`） |

- 計算は、MTEB が使う pytrec_eval と同じ値になるようにする。少数の例で、手で計算した値と一致することを試験で確かめる。

### F6 比較

- 基準とほかの設定を、同じ質問の組で比べる。
- 指標ごとに、差、良くなった質問と悪くなった質問の数、符号検定の p 値、質問の組でのブートストラップによる95%区間を出す。
- 計算の仕方は、Knowledge-Nest の `report compare` に合わせる。

### F7 出力

- **Markdown の表。** タスク×設定で、nDCG@10・Recall@10・MRR@10・検索 p50・構築時間を並べる。`docs/benchmarks.md` にそのまま貼れる形にする。
- **JSON。** 次を入れる。
  - タスク：取得元、リビジョン、件数、ライセンス
  - 設定：ファイルの内容のハッシュ
  - 指標：平均と、質問ごとの値
  - 比較：F6 の結果
  - 環境：`nest` のバージョンとコミット、OS、CPU、メモリ、実行日時
- 同じ入力からは、時間の値を除いて同じ JSON になるようにする。

### F8 確認モード

- 測り方が正しいかを確かめるため、公開値と並べて差を出す。
  - 設定には、ruri-v3 のベクトル検索だけを使う。
  - タスクには、文書が短く、1文書が1チャンクに収まるもの（NLP Journal の題・概要、JaGovFaqs）を使う。
- 公開値は、出典の URL とともにタスクの定義に持つ。
- 差がどこまでなら許すかは、最初の実測で Ollama の GGUF（Q8_0）による誤差を見てから決める（9章）。
- 公開値の出典は、MTEB の結果のリポジトリ（[embeddings-benchmark/results](https://github.com/embeddings-benchmark/results)）の `results/cl-nagoya__ruri-v3-310m/18b60fb8c2b9df296fb4212bb7d23ef94e579cd3/<タスク>.json` である。MTEB 2.2.0 で測られている。
- この JSON には `NaN` が書かれている項目がある（`nauc_recall_at_100_max` など）。そのまま JSON として読むと失敗するので、`NaN` を受け付けて読む。

ruri-v3-310m の公開値（2026年11月28日に取得）:

| タスク | split | データのリビジョン | nDCG@10 | Recall@10 | MRR@10 |
| --- | --- | --- | --- | --- | --- |
| `NLPJournalTitleAbsRetrieval.V2` | test | `7ea085c4107e8554f92409193358790fe40516f8` | 0.978 | 0.992 | 0.974 |
| `NLPJournalTitleIntroRetrieval.V2` | test | `39b53c8298ce1948d2a4caaa55fee5b34eeb647e` | 0.965 | 0.994 | 0.956 |
| `NLPJournalAbsIntroRetrieval.V2` | test | `8a7ae2cbcd62a3df5a880f4e4afff30a977afe0d` | 0.991 | 0.996 | 0.989 |
| `NLPJournalAbsArticleRetrieval.V2` | test | `683ad149644acc21180dceeac3a5c57eac171df3` | 0.996 | 0.998 | 0.995 |
| `JaGovFaqsRetrieval` | test | `0726b2af53c907628067871e2e7c84e0d8e099c2` | 0.773 | 0.889 | 0.734 |
| `MultiLongDocRetrieval`（`ja`） | dev | `837028901907a7d419b4ab906f28e011ce1cc824` | 0.442 | 0.540 | 0.411 |
| `MultiLongDocRetrieval`（`ja`） | test | `837028901907a7d419b4ab906f28e011ce1cc824` | 0.437 | 0.540 | 0.404 |
| `MintakaRetrieval`（`ja`） | test | `43bc699486e768138ce3a6d4cd859da306ac9eef` | 0.335 | 0.494 | 0.286 |

- 確認モードに使うのは、文書が短い NLP Journal の題・概要（`TitleAbs`）と JaGovFaqs である。
- MLDR は、MTEB ではモデルの入力の上限で文書を切って埋め込む。Knowledge-Nest はチャンクに分けるので、同じ値にはならない。比べてよいが、確認には使わない。

## 6 非機能要件

| ID | 項目 | 要件 |
| --- | --- | --- |
| N1 | 再現性 | データのリビジョン、設定のハッシュ、`nest` のバージョンを結果に記録する。乱数を使う処理（ブートストラップ）はシードを固定する |
| N2 | 規模と時間 | 段階1の5タスクは、キーワード検索だけの設定なら、開発機1台で合わせて15分以内に終わる |
| N3 | データの扱い | データとキャッシュはリポジトリに入れない。結果にライセンスを表示する。NLP Journal、JaGovFaqs、Mintaka は CC BY 4.0、MLDR は MIT |
| N4 | 環境 | Windows と Linux で動く。Ollama は `127.0.0.1` で指定する前提で案内する。`localhost` だと、この Windows マシンでは検索のたびに約2秒かかった |
| N5 | 依存 | Rust の edition とツールチェーンは `tools/hannoy` に合わせる。依存は版を固定する。parquet の読み込みは `parquet` クレートを使い、要る機能だけを有効にする |
| N6 | 安全 | 一時フォルダは実行ごとに新しく作り、終わったら消す。消す前に、道具が作ったフォルダであることを確かめる（`benches/retrieval.mjs` と同じ） |
| N7 | 試験 | 変換と採点に単体試験を持つ。ネットワークを使わない小さい parquet の試験データで、取得から出力までを通す試験を持つ |

## 7 運用の決まり

- 公開値と比べるのは test だけとし、test の値を見て手法を調整しない。
- 手法の調整には、dev のあるタスク（MLDR）の dev と、`benches/retrieval/` の自前の評価ケースを使う。
- 測った値は `docs/benchmarks.md` に、日付・コミット・環境とともに記録する。

## 8 決めたこと

2026年11月28日に決めた。

| 項目 | 決め | 理由 |
| --- | --- | --- |
| 比べる公開値の版 | JMTEB v2（MTEB の写し）を使う。v1 の値と並べるときは、件数が違うことを結果に明記する | v2 は MTEB のリーダーボードにあり、タスクごとの値と、それを出したデータのリビジョンが公開されている。v1（sbintuitions のデータ）とは件数が違う。JaGovFaqs の test は v1 が3,420問、v2 が2,048問。Mintaka の文書は v1 の表が2,313件、v2 が1,592件 |
| 採点の場所 | 道具で採点する。製品に文書単位の根拠は足さない | 製品の仕様を変えずに始められる。根拠をどこで失ったかの診断が要るようになったら、製品の仕様として別に検討する |
| 文書の書式 | `.txt` | 題を見出しにした `.md` にすると、見出しの扱いがチャンクの切り方に効く |

## 9 未決事項

| 項目 | 内容 | 決め方 |
| --- | --- | --- |
| CLI 起動の費用 | 質問ごとに CLI を起動すると、2,048問で数分かかる見込み | 測ってから決める。遅すぎるときは `nest serve` の MCP で検索する方法を検討する |
| 確認モードの許容差 | ruri-v3 の公開値との差をどこまで許すか | 最初の実測を見て決める |
| 段階1の後 | lite の大きいタスクを、いつ要件に入れるか | 段階2が終わってから決める |

## 10 参考

- [JMTEB（GitHub）](https://github.com/sbintuitions/JMTEB)
- [JMTEB のデータセット](https://huggingface.co/datasets/sbintuitions/JMTEB)
- [JMTEB-lite](https://huggingface.co/datasets/sbintuitions/JMTEB-lite)
- [MTEB のベンチマーク一覧](https://docs.mteb.org/overview/available_benchmarks/)
- [ruri-v3-310m](https://huggingface.co/cl-nagoya/ruri-v3-310m)
- Knowledge-Nest の評価：[evaluation.md](../../docs/evaluation.md)、[benchmarks.md](../../docs/benchmarks.md)
