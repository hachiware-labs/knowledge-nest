# Knowledge-Nest の評価の層

2026年12月6日

## 1 この文書について

この文書は、評価データの作り方と、評価の流し方を定める。外のベンチマーク（jmteb-rust、pinpoint-bench）で測ることと、それらを最適化の目的に使うことも定める。保管、型、Snapshot、RunLog、モジュールは [フレームワーク](framework.md) に従う。評価する検索は、[索引の層](index.md) の Bundle と、今のビルドの両方である（6.2節）。今の流れでの使い方は [評価の手順](evaluation.md) と [ガイド](guide.md) にある。

| 範囲 | 内容 |
| --- | --- |
| 定める | 評価データの型（ケース、根拠、分類、状態）、サンプルの有無に応じた作り方、作るときと流すときに加味する点、流すことと採点の分け方、判定と指標、比べてよい条件、外のベンチマークの測り方（`Measure`）、最適化の目的の書き方、ステージの名前 |
| 定めない | 検索の各モジュールの手順。答えの良し悪し（生成した回答の評価）。エージェントが自分の評価データで道具を使う測り方（14節） |

- **層のインターフェースは、入るデータと出るデータだけで決める。** 評価は、検索を `Searcher`（6.2節）として受け取るので、検索の作り方を知らない。
- **設定ファイルとコマンドの方式は変えない。** 今あるキーとコマンドの意味は変えずに、足すだけにする。評価データを作るモジュールは、新しい区切り `eval_data` に `use` と `with` で並べる。外のベンチマークは、今の `eval` の区切りに並べる。
- **点数は、比べるために使う。** 生成した質問で測った点数は、絶対値としては高めに出る。仕組みどうしの順位は、それほど狂わない（Rahmani ら 2025）。レポートは、生成したケースの割合と、本物の質問だけの値を並べて出す（6.6節）。

## 2 流れ

```
 サンプルのファイル                 eval.import   → Snapshot（EvalCases）     本物の質問（あれば根拠も）
 EvalCases + Searcher              eval.label    → Snapshot（EvalCases）     質問だけのサンプルに根拠の候補を付ける
 Documents + EvalCases             eval.generate → Snapshot（EvalCases）     足りない分類と文書の分だけ作る
 EvalCases + Documents             eval.check    → Snapshot（EvalCases）     機械的な検査と、モデルによる確認
 確認のファイル + EvalCases        eval.review   → Snapshot（EvalCases）     人の確認を取り込む
 EvalCases                         eval.split    → Snapshot（EvalCases）     dev と test に分ける
 EvalCases（+ 安い基準の EvalReport） eval.profile → Snapshot（EvalProfile）   評価データのレポート
 ─────────────────────────────────────────────────────────────────────
 Searcher + EvalCases              eval.run      → Snapshot（EvalRun）       ケースごとの候補と文脈
 EvalRun + EvalCases               eval.score    → Snapshot（EvalReport）    判定と集計
```

| 部品 | 作る人 | 入力 | 出力 | 外の世界を読むか |
| --- | --- | --- | --- | --- |
| `eval.import` | 層 | なし（ファイルの場所を引数に取る） | `EvalCases` | 読む（ファイル） |
| `eval.label` | 層 | `EvalCases`、検索 | `EvalCases` | モデルを呼ぶ |
| `eval.generate` | 層 | `Documents`、`EvalCases` | `EvalCases` | モデルを呼ぶ |
| `eval.check` | 層 | `EvalCases`、`Documents` | `EvalCases` | モデルを呼ぶ |
| `eval.review` | 層 | `EvalCases` | `EvalCases` | 読む（確認のファイル） |
| `eval.split` | 層 | `EvalCases` | `EvalCases` | 読まない |
| `eval.profile` | 層 | `EvalCases`、任意で `EvalReport` | `EvalProfile` | 読まない |
| `eval.run` | 層 | 検索、`EvalCases` | `EvalRun` | 読まない（検索だけ） |
| `eval.score` | 層 | `EvalRun`、`EvalCases` | `EvalReport` | 読まない |

- **評価データの Snapshot は、ステップごとに新しくなる。** どのステップも、受け取った `EvalCases` のケースに、足したり状態を変えたりしたケースを並べて返す。前の版は残るので、いつでも戻れる。
- **モデルを呼ぶステップも `StepKey` を持つ。** 同じ入力と引数なら、モデルを呼び直さずに前の結果を使う。評価データを固定するためである。作り直したいときは、引数の `seed` を変える。
- **流すことと採点を分ける**（B12）。判定の決まりや指標を変えても、検索を流し直さずに `eval.score` だけをやり直せる。

## 3 型

| 型 | 型引数 | 一覧の項目 |
| --- | --- | --- |
| `EvalCases` | なし | ケース（4節）のオブジェクト。ID の順 |
| `EvalProfile` | なし | 評価データのレポートのオブジェクト1件（5.5節） |
| `EvalRun` | なし | 最初の項目が流し方（どの検索で、何件まで、どの数え方で）、2つ目からがケースごとの記録（6.1節） |
| `EvalReport` | なし | 最初の項目が測り方（6.5節）、2つ目が集計、3つ目からがケースごとの結果 |

- **型引数は持たない。** 評価データと評価の結果は、ほかの Snapshot と組み合わせるときに型で選ぶことがないためである。何で測ったかは、`EvalRun` の流し方の項目と RunLog の系譜で分かる。
- **外のベンチマークの結果も `EvalReport` である。** ケースは、ベンチマークの質問か課題である（7節）。同じ形なので、比較とブートストラップの区間を同じ仕組みで出せる。

## 4 評価データのケース

### 4.1 ケース

```json
{
  "id": "pump-check",
  "question": "ポンプって月に何回見ればいい？",
  "evidence": [
    {
      "document": "docs:manuals/pump.md",
      "range": { "quote": "ポンプの点検は毎月最初の営業日に行う。", "prefix": "## 点検\n", "suffix": "" },
      "relevance": 1,
      "document_hash": "b3:5f1c…"
    }
  ],
  "answerable": true,
  "categories": { "user": "保守担当者", "answer": "fact", "wording": "paraphrase", "evidence": "single" },
  "origin": "generated",
  "state": "reviewed",
  "split": "dev",
  "group": "docs:manuals/pump.md",
  "checks": { "closed_book": false, "overlap": 0.18, "agent": { "verdict": "ok", "model": "luna" } },
  "review": { "by": "保守担当A", "type": "human" },
  "generation": { "model": "gpt-6-luna", "request": "b3:9a0e…" }
}
```

| 項目 | 意味 |
| --- | --- |
| `id` | ケースの ID。プロジェクトの中で一意 |
| `question` | 質問 |
| `evidence` | 根拠の並び（4.2節）。答えられない質問では空 |
| `answerable` | 資料で答えられるか。`false` は答えられない質問（A3、B6） |
| `categories` | 分類の軸ごとの値（4.3節） |
| `origin` | 出どころ。`sample`（利用者の本物の質問）、`generated`（モデルが作った）、`external`（外のデータ） |
| `state` | 状態（4.4節） |
| `split`、`group` | `dev` か `test` と、分けるときのまとまり。同じ `group` は同じ側に入る（A11） |
| `checks` | 機械的な検査とモデルの確認の結果（5.2節） |
| `review` | 人かエージェントが確かめたこと |
| `generation` | 生成したモデルと、依頼のオブジェクトの ID（5.2節） |

### 4.2 根拠

根拠は、文書と、その中の範囲と、関連度で表す（A17）。自前の評価データ、JMTEB、pinpoint-bench の3つの形を1つの型で持てる。

| 出どころ | `document` | `range` | `relevance` |
| --- | --- | --- | --- |
| 自前の評価データ | `docs:manuals/pump.md` | `{ "quote": "…", "prefix": "…", "suffix": "…" }` | 1 |
| JMTEB | `jmteb:MultiLongDocRetrieval/12345` | なし（文書の全体） | 1 |
| pinpoint-bench の考え方 | `src:src/run.rs` | `{ "lines": [560, 562] }` | 1 |

- **`document` は、`source` の名前と文書の位置をつないだものである。** 今の文書 ID と同じである。
- **`range` は、引用（`quote` と前後の文字列）か、行（`lines`）か、なしのどれかである。** なしなら、文書のどこかに届けばよい。引用には、今と同じく `page` と `heading` を添えてよい。
- **`relevance` は、今は 1 だけを使う**（関係あり）。型には 2 以上の段階を入れられる。JMTEB の関連度を取り込むときに使う。
- **`document_hash` は、根拠を書いたときの文書の本文のハッシュである。** 文書が変わったかを見つけるのに使う（B10）。
- **範囲の位置は、ケースには持たない。** 引用が文書のどこにあるかは、文書の版ごとに `eval.run` が探す（今の `evidence_match.rs`）。ケースは文書の版によらない。

### 4.3 分類

分類は、軸と値の組である。軸は設定で決める（5.2節）。既定の軸は次の4つである。

| 軸 | 値 | 根拠になる研究 |
| --- | --- | --- |
| `user` | 設定の `purpose.users` の名前 | DataMorgana、Ragas のペルソナ |
| `answer` | `fact`（1つの事実）、`summary`（まとめ）、`reasoning`（推論）、`unanswerable`（答えられない） | Know Your RAG |
| `wording` | `lexical`、`paraphrase`、`identifier`、`variant`（今の `kind` と同じ） | — |
| `evidence` | `single`（根拠が1つ）、`multiple`（複数の文書にまたがる） | Ragas、MHTS |

- **分類は細かくしすぎない。** 細かい分類は、人どうしでも判定が合わない（HieraRAG）。既定の軸は、どれも値が4つまでである。
- **今の `kind` は、`wording` の軸になる。**

### 4.4 状態と出どころ

| 状態 | 意味 | 評価の対象か |
| --- | --- | --- |
| `provided` | 利用者が渡した。根拠もある | なる |
| `needs_evidence` | 質問だけがある（サンプルの S2） | ならない |
| `generated` | モデルが作った、またはモデルが根拠を付けた | ならない（`include_generated` で含められる） |
| `reviewed` | 人かエージェントが確かめた | なる |
| `rejected` | 確かめて、使わないと決めた | ならない |
| `needs_review` | 根拠の文書が変わった（B10） | ならない。外した件数をレポートに出す |
| `inactive` | 利用者が外した | ならない |

`needs_evidence` のほかは、今の状態と同じである。

## 5 評価データを作る

### 5.1 サンプルの3つの状態

| 状態 | 手元にあるもの | 流れ |
| --- | --- | --- |
| S1 | 質問と根拠の組（FAQ、問い合わせと回答した資料） | `eval.import` で取り込む。状態は `provided` |
| S2 | 質問だけ（検索の記録、問い合わせの件名） | `eval.import` のあと、`eval.label` で根拠の候補を付け、人が確かめる |
| S3 | なし | `nest eval-data propose` で目的と分類をモデルに提案させ、人が直して設定に書く。それから `eval.generate` |

- **サンプルは、作るときの手本になる。** S1 と S2 のサンプルがあれば、`eval.generate` は、その分類ごとの割合を目標の既定にし、言い回しと長さの例としてモデルに渡す（A2）。
- **S2 の根拠は、複数の検索から集める。** 1つの検索の候補だけから選ぶと、今の仕組みで見つかる根拠しか付かない。`eval.label` は、キーワード（Lindera と trigram）とベクトルの検索から多めに候補を取り、合わせてからモデルに選ばせる（TREC の pooling の考え方）。どの候補も根拠でなければ、答えられない質問の候補として `answerable: false` を付ける。
- **S3 の提案は、ステップではない。** `propose` は、利用者が書いた短い説明（誰が何のために使うか）と文書の一部をモデルに渡し、`eval_data` の区切りの案を YAML で書き出す。人が直して設定ファイルに書く。設定はバージョン管理できる。
- **サンプルは後から増やせる。** S3 から始めても、本物の質問が集まれば S2、S1 として取り込める。serve の問い合わせを記録して使う形は、利用者の許可の取り方と合わせて後で決める（14節）。

### 5.2 ステップと引数

```yaml
models:
  luna:
    provider: openai
    kind: chat
    model: gpt-6-luna
    api_key_env: OPENAI_API_KEY
eval_data:
  modules:
    - use: eval.import
      with: { path: ./eval/samples.yaml }
    - use: eval.generate
      with:
        model: luna
        count: 100
        purpose:
          use: 設備の点検と修理の手順を探す
          users:
            - { name: 保守担当者, share: 0.7, note: 現場で手順を確かめる }
            - { name: 新任者, share: 0.3, note: 用語に慣れていない }
        categories:
          answer: { fact: 0.6, summary: 0.2, reasoning: 0.2 }
          wording: { lexical: 0.2, paraphrase: 0.5, identifier: 0.15, variant: 0.15 }
          evidence: { single: 0.8, multiple: 0.2 }
        low_overlap: { below: 0.5, share: 0.5 }
        seed: 0
    - use: eval.check
      with: { model: luna, closed_book: true }
    - use: eval.split
      with: { test_ratio: 0.3, seed: 0 }
```

**`eval.generate`**

- **足りない分だけ作る。** 入力の `EvalCases` を数え、目標の割合に足りない分類と、ケースのない文書とフォルダから先に作る（A5）。`count` は足す件数である。
- **作る前に、依頼を決める。** 依頼は、文書（ID と本文のハッシュ）、割り当てた分類、その文書の何件目か、`seed` のオブジェクトである。分類の割り当ては `seed` で決まる。
- **依頼ごとに `Produced` を記録する。** `Produced { input: 依頼, output: ケース }` である。`count` や割合を変えても、残った依頼のケースは前の結果を引く。
- **`ProcessId` に入るのは、モデル（と、取れれば中身の識別子）、`purpose`、分類の軸の定義、依頼文の版である。** `count`、割合、`match` は依頼の決め方を変えるだけなので入れない（[フレームワーク](framework.md) 9.1節）。
- **言葉の写しを抑える**（A6）。作った質問と引用の重なり（文字2文字組の割合、今の定義）を測り、`low_overlap.below` 未満の質問が `share` に届くまで、重なりの高い分類の依頼を言い換えで作り直す。作り直しは依頼ごとに1回までとする。
- **長い文書は、位置を散らす。** 今のとおり、引用の少ない部分から、文書の中に散らばる順に読む。
- **答えられない質問は、今は作らない。** 型と別集計だけを入れる（B6）。

**`eval.check`**

- **機械的な検査**（A9）。引用が原文にある、文書の中で1つに決まる、300文字以下、ほかの質問とほぼ同じでない。通らないケースは落とし、理由ごとの件数を `counts` に出す。今の検査と同じである。
- **モデルによる確認。** 根拠で答えられるか、質問が自然か、申告した分類が合っているかを見て、`checks.agent` に書く。
- **文脈なしで答えられるかを見る**（A7）。根拠を渡さずにモデルに答えさせ、根拠と合う答えなら `checks.closed_book: true` を付ける。こうしたケースは、検索ではなくモデルの知識を測るので、比較の中心から外し、知識の確認の組に回す（A15）。
- **生成と確認のモデルが同じなら、記録する**（A8）。今の既定はどちらも `gpt-6-luna` である。同じモデルは自分の書いた質問を高く評価しやすいので、人の抜き取り（5.4節）を省かない。

### 5.3 作るときに加味する点

| # | 点 | どこで扱うか |
| --- | --- | --- |
| A1 | 目的（誰が、何のために聞くか） | `eval.generate` の `purpose`、ケースの `categories.user` |
| A2 | 本物の質問を手本にする | `eval.generate` が、入力の `origin: sample` のケースを例として渡す |
| A3 | 質問の分類と割合 | `categories` の割合、ケースの `categories` |
| A4 | 根拠の数 | `categories.evidence` |
| A5 | 文書の選び方と網羅 | `eval.generate` の依頼の決め方。網羅は `eval.profile` で確かめる |
| A6 | 言葉の写しを抑える | `low_overlap`、`checks.overlap` |
| A7 | モデルの知識だけで答えられる質問 | `eval.check` の `closed_book` |
| A8 | 生成に使うモデル | `generation.model`。`eval.profile` が流れの中のモデルとの重なりを出す |
| A9 | 機械的な検査 | `eval.check` |
| A10 | 人の確認 | `eval.review`（5.4節） |
| A11 | dev と test の分け方 | `eval.split`。`group` で分ける |
| A12 | データを固定する | `EvalCases` の Snapshot の ID。外のデータは出どころ、リビジョン、ハッシュを `origin` と一緒に残す |
| A13 | データの特色 | `eval.profile` |
| A14 | 安い基準で難しさを測る | `eval.profile` に安い基準（キーワード検索だけ）の `EvalReport` を渡す |
| A15 | 評価データの役割 | 確認用（小さく、ほぼ満点）、比較の中心、知識の確認を、別の名前（タグ）の `EvalCases` にする |
| A16 | 自前のデータに合わせすぎない | 外のベンチマークでも測る（7節） |
| A17 | 根拠の形を1つにする | 4.2節 |

### 5.4 人の確認

- **確認のファイルに書き出し、直してから取り込む。** `nest eval-data review <dataset> --export review.yaml` は、確かめるケースを YAML に書き出す。利用者は各ケースの `state` を `reviewed` か `rejected` にし、質問や根拠を直してよい。`nest eval-data review <dataset> --import review.yaml` が `eval.review` を流す。
- **全件は見せない。** 書き出すのは、モデルの確認で `ok` でなかったケースと、分類ごとに数件ずつの抜き取りである。抜き取りの件数は `--sample <n>` で決める（既定 3）。
- **抜き取りで落ちたケースが多ければ、残りも見る。** 抜き取りで `rejected` にした割合が分類ごとに出るので、高い分類は `--all` で全件を書き出す。
- **今の `--case` と `--state` の確認も残す。** 1件ずつ確かめたいときに使う。

### 5.5 評価データのレポート（EvalProfile）

評価データを使う前に確かめる。`nest eval-data profile <dataset>` が `eval.profile` を流す。

| 項目 | 内容 |
| --- | --- |
| 分類ごとの割合 | 軸ごとの件数と、目標の割合との差 |
| 質問の長さ、重なり | 分布。サンプルの質問との違いも並べる（A2） |
| 網羅 | 文書とフォルダのうち、ケースのあるものの割合 |
| ほぼ同じ質問 | 組の一覧 |
| 出どころと状態 | `sample`、`generated`、`external` の割合と、確認済みの割合。本物の質問がなければ、そのことを示す |
| モデル | 生成と確認のモデル。流れの中のモデル（`chunk.context`、リランカー）と同じかどうか（A8） |
| 文脈なしで答えられたケース | 件数と分類 |
| 安い基準の値 | 渡したときだけ。分類ごとの値で、満点に近い分類に印を付ける（A14） |

## 6 評価する

### 6.1 流すと採点

**`eval.run`** は、ケースごとに検索し、何が返ったかを記録する。

```json
{ "case": "pump-check",
  "stages": { "retrieval.keyword": [ { "document": "docs:manuals/pump.md", "range": { "chars": [120, 940] }, "score": 7.1 } ], … },
  "candidates": [ … ],
  "context": [ { "document": "docs:manuals/pump.md", "range": { "chars": [120, 940] }, "chars": 820, "o200k": 512 } ],
  "refused": null }
```

- **検索の段階ごとの候補、融合と並べ替えの後の候補、文脈を、文書と範囲で記録する。** 本文は持たない。範囲は、その版の文書での文字の位置である。
- **文脈の量を数える。** 文字数と、`o200k_base` のトークン数である（B13）。モデルによらない固定の数え方なので、比べられる。
- **かかった時間は、Snapshot に入れない。** 同じ結果が時間のせいで別の版になるためである。遅延の分位は、ステップの `stats` に残す（RunLog）。
- **受け付けなかった質問は `refused` に理由を書く**（B19）。語の数の上限などである。採点では失敗として数え、件数を別に出す。
- **`StepKey` は、検索の ID（Bundle の ID か、ビルドの ID）、`EvalCases` の ID、引数で決まる。** 同じ検索と評価データなら、流し直さない。

**`eval.score`** は、`EvalRun` とケースから判定し、集計する。指標は今のとおりモジュールで足す（`metric.evidence_recall`、`metric.evidence_rank`、`metric.context_share`、`metric.latency`）。新しく `metric.budget`（6.4節）を足す。

### 6.2 検索のインターフェース

```rust
pub trait Searcher: Send + Sync {
    /// 何で検索したか。Bundle の ID か、ビルドの ID。EvalRun の流し方に入る。
    fn describe(&self) -> serde_json::Value;
    fn search(&self, question: &str) -> Result<SearchTrace, EvalError>;
}
pub struct SearchTrace {
    pub stages: Vec<(String, Vec<Found>)>,  // 検索モジュールごとの候補
    pub candidates: Vec<Found>,             // 融合と並べ替えの後
    pub context: Vec<Found>,                // 文脈に入った抜粋
    pub refused: Option<String>,
}
pub struct Found { pub document: String, pub range: TextRange, pub score: Option<f32> }
```

- **評価は、検索の作り方を知らない。** 索引の層の Bundle を開く `Searcher` と、今のビルドを開く `Searcher` を差し替えられる。索引の層を実装する前から、新しい評価を今のビルドで使える。
- **根拠の文書を読む `DocumentSource` も分ける。** 引用を文書の版の中で探すのに使う。今は取り込みのステージの `Documents`（ステージの名前 `source`）か、今のビルドの文書を読む。
- **外のベンチマークの道具も、この上に作る。** JMTEB の `Retriever` と pinpoint-bench の `McpTool` は、どちらも `Searcher` か、serve と同じ道具を包む（7節）。

### 6.3 判定

- **届いたかは、文書と範囲で決める。** 文脈の抜粋が根拠と同じ文書にあり、根拠の範囲の `min_coverage`（既定 0.8）以上を覆えば、その根拠に届いたとする。今の判定と同じである。
- **範囲のない根拠は、その文書のどこかに届けばよい。**
- **あいまいな判定はしない**（B14）。引用が文書の中で1つに決まらないとき、短すぎるとき（`short_evidence_chars` 未満）は、届いたと数えない。今の `unresolved` の扱いを続ける。
- **根拠が複数あるケースは、3つの値を出す**（B15）。届いた根拠の割合（今の定義）、どれかに届いたか（`any`）、すべてに届いたか（`all`）である。

### 6.4 指標

| 指標 | 意味 | 今あるか |
| --- | --- | --- |
| `evidence_recall@context`、`@k` | 文脈か上位 k 件が覆った根拠の割合 | ある |
| `evidence_recall_any@…`、`evidence_recall_all@…` | どれかに、すべてに届いたケースの割合 | 足す |
| `mrr@k`、`ndcg@k` | 根拠の順位 | ある |
| `evidence_share@context` | 文脈のうち根拠が占める割合 | ある |
| 予算ごとの回収 | 文脈の予算（`o200k` で 2k、4k、8k、16k）ごとの回収の曲線 | 足す（`metric.budget`） |
| 遅延の分位 | 50、95、99 パーセンタイル | ある（RunLog の `stats`） |

- **RAG では、文脈に入る件数での回収を主に見る**（B16）。答えの良さに効くのは、文脈に入ったかどうかである。最適化の既定の主な値は `evidence_recall@context` で、同じ値なら `mrr@10` で比べる。
- **予算ごとの回収は、精度と量を並べる**（B13）。文脈を大きくすれば回収は上がるので、回収だけでは文脈の組み立ての良し悪しを決められない。

### 6.5 測り方と比べてよい条件

`EvalReport` の最初の項目は測り方である。今の `method_id` は、その正規の JSON の BLAKE3 である。

```json
{ "metrics": [ { "use": "metric.evidence_recall", "with": { "at": ["context", 10], "min_coverage": 0.8, "short_evidence_chars": 40, "unresolved": "count_as_missed" } } ],
  "count": { "tokens": "o200k_base" },
  "budgets": [2000, 4000, 8000, 16000],
  "include_generated": false,
  "harness": { "name": "eval.evidence", "version": "1" } }
```

- **比べてよいのは、同じ評価データ（`EvalCases` の ID）と同じ測り方のレポートどうしだけである**（B1、B17）。`report compare` は、違えば `comparable: false` にする。今と同じである。
- **判定を変えない指標を足しても、測り方は変わらない。** 今の `metric.evidence_rank` と同じ扱いである。
- **外のベンチマークの測り方には、クレートの版、データのリビジョン、手順の版、上限を入れる。**

### 6.6 流すときに加味する点

| # | 点 | どこで扱うか |
| --- | --- | --- |
| B1 | 何で測ったか | `EvalRun` の流し方（検索の ID）、`EvalReport` の系譜（`EvalCases` の ID）、測り方 |
| B2 | 点数は比べるために使う | 集計に、生成したケースの割合と、確認済みだけ、本物の質問だけの値を並べる |
| B3 | 分類ごとの値 | 集計の `breakdown` に、分類の軸ごと、フォルダごとの値を出す。今の `kind` と `overlap` を一般にする |
| B4 | 件数の少ない分類 | 分類ごとに件数と区間を出す。区間は `group` を単位に取る。件数が 20 未満なら注意を付ける |
| B5 | 根拠を失った段階 | 今の `stages.recall` と `stages.lost`。取り込みと変換で失ったもの（文書がない、チャンクにない）までさかのぼる |
| B6 | 答えられない質問 | 回収の平均に混ぜず、件数を別に出す。測り方は、答えの層と合わせて決める（14節） |
| B7 | 本物の質問 | `origin: sample` だけの値を、作った質問の値と並べる |
| B8 | 識別力 | 同じ評価データの多くのレポートから、どの試行でも結果が同じケースに印を付ける。後で足す（14節） |
| B9 | test を守る | `optimize` は `split: test` を受け付けない。`eval --split test` の回数を評価データごとに数え、2回目からは注意を出す |
| B10 | 評価データの鮮度 | `nest eval-data sync` が `document_hash` と今の文書を比べ、変わったケースを `needs_review` にする。外した件数を出す |
| B11 | 速さ | 遅延の分位（RunLog） |
| B12 | 流すことと採点を分ける | `eval.run` と `eval.score`（6.1節） |
| B13 | 精度と量を並べる | `metric.budget`、文脈の `o200k` |
| B14 | 判定はあいまいさを許さない | 6.3節 |
| B15 | 複数の根拠 | `any` と `all` |
| B16 | 文脈での回収を主に見る | 最適化の既定の主な値 |
| B17 | 比べてよい条件 | 測り方（6.5節） |
| B18 | 誤差の下限 | 最適化で、基準を `repeat` 回流してばらつきを測る（8節） |
| B19 | 受け付けなかった質問 | `refused` |
| B20 | 2つの測り方 | 今は決まった手順で検索だけを測る。エージェントが道具を使う測り方は、pinpoint-bench で測る（7.3節）。自前の評価データでの測り方は後で決める |

## 7 外のベンチマーク

### 7.1 Measure

最適化は、試行の設定を受け取り、ケースごとの値と費用を返すものを、目的として測る。

```rust
pub trait Measure: Send + Sync {
    fn name(&self) -> &str;                                   // "eval"、"jmteb"、"pinpoint"
    fn method(&self, args: &serde_json::Value) -> Result<serde_json::Value, MeasureError>; // 測り方（6.5節）
    fn measure(&self, trial: &Trial, args: &serde_json::Value, cx: &mut MeasureContext) -> Result<Measurement, MeasureError>;
}
pub struct Trial<'a> { pub settings: &'a Settings, pub bundle: Option<SnapshotId> }
pub struct Measurement {
    pub report: SnapshotId,                // EvalReport
    pub values: BTreeMap<String, f64>,     // 例 "ndcg@10"
    pub costs: Costs,                      // 秒、モデルの呼び出し回数、トークン数
}
```

| 実装 | 何を測るか | 置き場所 |
| --- | --- | --- |
| `EvalMeasure` | 自前の評価データ（`eval.run` と `eval.score`） | ライブラリ |
| `JmtebMeasure` | JMTEB の検索タスク | 例（`examples/bench/`）。jmteb-rust は開発用の依存である |
| `PinpointMeasure` | Issue を直す場所に、エージェントがどれだけ少ない量で届くか | 例（`examples/bench/`）。pinpoint-bench は開発用の依存である |

- **最適化は `Measure` だけを知る。** jmteb-rust と pinpoint-bench に依存するのは、2つの実装だけである。
- **2つの実装は、製品の `nest` には入らない。** `cargo run --example optimize -- tune.yaml` で、`nest optimize` と同じ最適化を、3つの `Measure` を登録して流す。`nest optimize` に `jmteb` や `pinpoint` を書くと、この例から流すように案内する誤りで止まる。
- **ケースごとの値を返す。** 試行どうしをケースの組で比べ、区間と符号検定を出せる。

### 7.2 JMTEB

- **タスクの文書を、試行の設定で索引する。** 取り込みの代わりにタスクの文書を `Documents` として渡し、試行の `transform`、`index`、`search` の区切りで作って検索する。埋め込みモデルは、試行の設定の `index.vector` のモデルである。
- **チャンクを返すので、文書の ID にまとめる。** 同じ文書の2件目以降は jmteb-rust が除く。
- **最適化で使えるのは dev だけである。** 既定は `MultiLongDocRetrieval` の dev（200件）である。長い文書の扱いの差が出る。`JaGovFaqsRetrieval` は test しかないので、最適化では使わない。採用の前の確かめに使う。
- **確認用には `NLPJournalTitleAbsRetrieval.V2` を使う。** ほぼ満点になるタスクなので、下がったら、つなぎ方の誤りを疑う（A15）。
- **今のビルドの上では、JMTEB を評価データとして取り込んで測る**（12.2節）。
- **測り方には、jmteb-rust の版と、データのリビジョンを入れる。**

### 7.3 pinpoint-bench

- **道具は、serve と同じ MCP の道具である。** pinpoint-bench は道具の説明と入力の定義も量に数えるので、serve が出すものと同じでなければならない。プロセスの中で serve の道具の処理を呼ぶ `McpTool` を作る。
- **課題のリポジトリを、試行の設定で索引する。** 課題ごとに、取り出したリポジトリのファイルを取り込む。試行の `index` と `search` の区切りを使い、取り込みと変換は、コード向けの基準の設定（`base` で渡す）を使う。文書向けの変換が、コードに合うとは限らないためである。
- **エージェントは、OpenAI の Responses API で `gpt-6-luna` を呼ぶ。** モデルは設定の `models` の名前で渡す。基準の道具（`FileSearch`）も、同じエージェントで測る。
- **エージェントの考えの要約を、記録に残せる（`--reasoning-summary`）。** 呼び出しの理由を、引数から推さずに、エージェント自身の言葉で読むためである（[コードを扱う](code.md) 8.1節）。
  - Responses API に考えの要約（`reasoning.summary` の `detailed`）を頼み、返った要約を、そのターンの `conversations.jsonl` に `assistant` の行として残す。行は、そのターンの使った量と呼び出しの前に置く。
  - 要約は、考えたターンにだけ付く。`gpt-6-luna` は、多くのターンで出力が40〜60トークンほどで、呼び出しを書くだけで考えないので、そのターンには要約が無い。`auto` でも `detailed` でも同じだった。
  - 次のターンに会話を送るときは、要約を外す。考えの本体は今までどおり暗号のまま戻すので、モデルに渡る会話は、要約を頼まないときと同じである。
  - 既定では頼まない。7.5節の実行は、どれも要約なしで流した。
- **Knowledge-Nest の道具の出力の形を、採点に教える。** pinpoint-bench は、道具の出力がどのファイルの何行目かを、`==> パス <==` の見出しと、`562| 本文` や `パス:562:本文` の形の行でしか読まない。それ以外の行は、リポジトリの中で本文が1か所にしかないときだけ数える。そこで、Knowledge-Nest の道具の出力を、採点のときだけ次のように読み替える。読み替えた行も、本文がその行と同じときだけ数えられるので、届いていない行が届いたことにはならない。
  - `knowledge.grep` のファイルの行（`docs:src/pump.rs`）を見出し（`==> docs:src/pump.rs <==`）にする。合った行と添えた行（`  L5  [impl Pump > … #L4-7]  本文`、`  L4-  本文`）は、行の形として `Judge::with_format` で渡す。
  - `knowledge.read` の最初の行（`docs:src/pump.rs#L4-7 (8 lines in the document)`）を見出しにする。下の行は `4| 本文` の形なので、そのまま読める。
  - `knowledge.search` の本文の前の行（`file:///…/src/pump.rs:4`）を、始めの行つきの見出し（`==> …/src/pump.rs:4 <==`）にする。
  - **消費量は、読み替える前の出力で数える。** 見出しの書き換えで、数える量を変えないためである。読み替えは、0.1.0 の `Runner` に渡す口がないので、例の側で、走らせた後に採点し直して行う。保存した結果も、`--rejudge` で採点し直せる。
- **最適化では、主な目的にしない。** 下がっていないかを見る側（`keep`）に置く。既定の評価セットは `core:smoke`（10件）、回数は 1 である。
- **測る前に、解く回数と費用の見込みを出す。** 解く回数は、課題の数 × 回数 × 道具の数 × 予算の数である。見込みのモデルの呼び出しが `limit.model_calls` を超えるなら、流さない。

### 7.4 ベンチ用の保管

- **リポジトリの外のキャッシュのフォルダに置く。** `<キャッシュ>/knowledge-nest/bench/` の下に、ベンチマークごとに1つの保管を作る。一時フォルダには置かない。
- **タスクや課題ごとに、プロジェクトを分ける。** 名前はプロジェクトの中で決まるので、1つの保管を分け合える（[フレームワーク](framework.md) 8.5節）。オブジェクトはプロジェクトを持たないので、試行どうしで `Produced` を引ける。埋め込みは、文書とモデルが同じなら計算し直さない。
- **pinpoint-bench のリポジトリの取り出しは、pinpoint-bench のキャッシュに任せる。** 課題ごとの一時フォルダは、取り込みが済めば消してよい。

### 7.5 測った結果（2026-12-06）

`Measure` を作る前に、今の CLI のまま2つのベンチマークを流した。`JmtebMeasure` と `PinpointMeasure` を作ったら、同じ条件で測り直して比べる。

**JMTEB**（`tools/jmteb`。jmteb-rust 0.1.0）

| タスク | 分割 | 設定 | nDCG@10 | Recall@10 | MRR@10 | 索引の時間 |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| `NLPJournalTitleAbsRetrieval.V2` | test | keyword | 0.9642 | 0.9902 | 0.9553 | 0.6秒 |
| `NLPJournalTitleAbsRetrieval.V2` | test | hybrid | 0.9693 | 0.9961 | 0.9600 | 22.7秒 |
| `MultiLongDocRetrieval` | dev | keyword | 0.6718 | 0.7250 | 0.6549 | 108秒 |

- **確認用のタスクは、ほぼ満点で、つなぎ方に誤りはない。** hybrid は keyword より +0.0051（95% 区間 +0.0017〜+0.0092、良い12件／悪い3件、符号検定 p = 0.035）である。
- **長い質問は、`long_query: trim` で測れるようになった**（[索引の層](index.md) 7.4節）。概要を質問にする2タスクでは、510問のうち372問（73%）を `retrieval.keyword` が拒み、値が 0.27 に落ちていた。`trim` では拒む質問がなくなり、jmteb-rust の文字2文字組の BM25（0.990、0.998）と並ぶ。長い質問のない `TitleIntro` は、`refuse` と同じ値である。結果は `target/bench/jmteb-long` にある。

| タスク | 分割 | `long_query` | nDCG@10 | Recall@10 | 拒んだ質問 |
| --- | --- | --- | ---: | ---: | ---: |
| `NLPJournalAbsIntroRetrieval.V2` | test | `refuse` | 0.2667 | 0.2667 | 372 |
| `NLPJournalAbsIntroRetrieval.V2` | test | `trim` | 0.9903 | 0.9961 | 0 |
| `NLPJournalAbsArticleRetrieval.V2` | test | `refuse` | 0.2679 | 0.2686 | 372 |
| `NLPJournalAbsArticleRetrieval.V2` | test | `trim` | 0.9937 | 0.9980 | 0 |
| `NLPJournalTitleIntroRetrieval.V2` | test | どちらも | 0.9624 | 0.9941 | 0 |

- **`MultiLongDocRetrieval` の keyword は、公開されている埋め込みモデルの値（ruri-v3 で 0.442）より高い。** 質問が文書の言い回しを写しているため、BM25 に有利である。長い文書の扱いを比べるには、ベクトルを入れた試行と並べる必要がある。ベクトルの索引は、200件の長い文書の埋め込みに数時間かかるので、まだ流していない。

**pinpoint-bench**（`examples/pinpoint.rs` の v3。pinpoint-bench 0.1.0、`core:smoke` 10件、回数 1、エージェントは `gpt-6-luna`）

| 道具 | 採点した課題 | 正解のファイルを全部当てた | 正解の hunk を当てた割合 | 正解の hunk に届いた割合 | 1課題の o200k（中央値） | 呼び出し（中央値） |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `file-search`（基準） | 10 | 100% | 77.8% | 95.7% | 14,729 | 8 |
| `knowledge-nest` | 10 | 100% | 45.9% | 47.6% | 15,541 | 9.5 |
| `file-search+knowledge-nest` | 10 | 100% | 71.6% | 95.3% | 17,811 | 11 |

- **ファイルの単位では、基準と並ぶ。** どの道具も10件すべてで正解のファイルを当てた。正解のファイルに届くまでの量の比は、基準を 1 として 1.00（95% 区間 0.69〜2.56）で、差は見えない。
- **行の単位では、基準より届かない。** `knowledge-nest` だけでは、正解の hunk に届いた割合が 48.1 ポイント低い（95% 区間 −71.2〜−25.3、悪い8件／良い1件、符号検定 p = 0.039）。検索が返すのはチャンクで、エージェントはそこから行を読みに行かない。`knowledge.read` で前後を読ませる説明か、行番号つきの結果が要る。（後に、v3 と v4 では `knowledge.read` の呼び出しがすべて誤りで返っていたと分かった。v5 を見よ。）
- **両方を渡すと、エージェントは `file-search` しか呼ばなかった**（呼び出しの 100%）。道具の説明だけでは、選ばれる理由にならない。
- **1回ずつなので、揺れが大きい。** 前の実行（v2）と比べると、同じ基準の道具でも、正解の hunk を当てた割合が 65.3% と 77.8% で違う。`keep` の判定には、8節の `repeat` で誤差の下限を測ってから使う。結果は `target/bench/pinpoint-v3` と `target/bench/pinpoint-v2` にある。

- **最初の実行では、10件中6件で Knowledge-Nest のプロジェクトを開けなかった。** 理由は製品の側にある。1 MiB を超えるファイル、UTF-8 でないファイル、本文のないファイルが1つでもあると、`--skip-unsupported` でもビルド全体が止まる。また、`loader.auto` は `.c`、`.h`、`.cpp`、`.rb`、`.php`、`.kt` などのコードを読まないので、C や Ruby のリポジトリでは本文がほとんど索引に入らなかった。
- **例の側で、2つを避けた。** ビルドを止めるファイルを先に調べて `exclude` に入れる。v3 では、コードを `loader.command` で本文のまま読んだ。v4 からは、[変換の層](transform.md) 7.7節の言語を `loader.code` で読み、`chunk.code.tree_sitter` で区切る。それ以外のコード（`.kt`、`.swift` など）は、今も `loader.command` で読む。製品の側で直すことは、14節に挙げる。

**pinpoint-bench、コードを構文で区切った実行（v4）**。v3 と同じ課題・エージェント・回数で、`knowledge-nest` の設定だけを変えた。対応する言語は `loader.code` で読み、`chunk.code.tree_sitter`（`max_chars` 1600）で関数やクラスの単位に区切る。各チャンクには、外側の定義（`impl Pump > fn check(&self) -> bool` など）を見出しと文脈として付ける。その後の `chunk.length`（800字）は、コードでない文書だけを区切る。

| 道具 | 採点した課題 | 正解のファイルを全部当てた | 正解の hunk を当てた割合 | 正解の hunk に届いた割合 | 1課題の o200k（中央値） | 呼び出し（中央値） |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `file-search`（基準） | 10 | 90% | 72.5% | 90.7% | 15,046 | 11 |
| `knowledge-nest` | 10 | 100% | 55.4%（v3 45.9%） | 52.0%（v3 47.6%） | 16,570 | 8.5 |
| `file-search+knowledge-nest` | 10 | 90% | 75.5% | 91.7% | 11,809 | 9 |

- **`knowledge-nest` だけの値は上がったが、揺れの中にある。** 正解の hunk を当てた割合は 45.9% から 55.4% に、正解の行のどこかに届いた課題は 80% から 90% になった。基準との差は、正解の hunk に届いた割合で −48.1 から −38.6 ポイント（95% 区間 −60.8〜−16.5、悪い6件／良い1件、符号検定 p = 0.125）に縮んだ。ただ、課題ごとに見ると、C++（0% → 100%）、TypeScript（50% → 100%）、Java（80% → 100%）で上がり、Python（63.6% → 0%）と Go（88.2% → 76.5%）で下がった。基準の道具も、同じ課題で正解の hunk を当てた割合が 77.8% から 72.5% に変わり、Go の課題では正解のファイルを外した。1回ずつの実行では、区切り方の効き目と答えの揺れを分けられない。
- **区切り方だけでは、行の単位の差は埋まらない。** `knowledge.search` の呼び出しは 75 回から 66 回に減り、`knowledge.read` は 37 回から 41 回に増えた。正解のファイルにはどの課題でも届くが、直す行の周りまで読みに行かない課題が残る。JavaScript、PHP、Rust の課題は、v3 でも v4 でも正解の hunk を当てた割合が 0% か 20% である。
- **両方を渡すと、エージェントは今回も `file-search` しか呼ばなかった**（呼び出しの 100%）。`file-search+knowledge-nest` の値は、基準の揺れと同じものと読む。
- 結果は `target/bench/pinpoint-v4` にある。

**pinpoint-bench、コードの道具を足した実行（v5）**。v4 と同じ課題・エージェント・回数で、`knowledge-nest` のプロジェクトを `nest init mcp --code` が書く設定のまま作った（[コードを扱う](code.md) 9節の段1）。道具は `knowledge.search`、`knowledge.read` に、`knowledge.tree` と `knowledge.grep` が加わる。設定は手で直していない。ビルドを止めていたファイルは、製品の側で飛ばすようになった。

| 道具 | 採点した課題 | 正解のファイルを全部当てた | 正解の hunk を当てた割合 | 正解の hunk に届いた割合 | 1課題の o200k（中央値） | 呼び出し（中央値） |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `file-search`（基準） | 10 | 100% | 66.9% | 84.8% | 14,770 | 9.5 |
| `knowledge-nest` | 10 | 90% | 53.6%（v4 55.4%） | 82.5% | 13,914 | 11 |
| `file-search+knowledge-nest` | 10 | 100% | 72.2% | 95.3% | 14,935 | 10.5 |

- **v3 と v4 では、`knowledge.read` が一度も動いていなかった。** エージェントは、省ける引数の `evidence` も空の値で埋めて `ref` と一緒に渡し、`knowledge.read` は「両方は渡せない」という誤りを返していた（v4 の `knowledge-nest` では 31 回すべて）。v5 では、`ref` があれば `evidence` を見ないようにした（[コードを扱う](code.md) 5.1節）。あわせて、MCP の引数の検査が真偽値を知らず、`knowledge.tree` と `knowledge.grep` の呼び出しがすべて弾かれていたのを直した。どちらも、モデルが引数をすべて埋めたときにだけ起きるので、テストに足した。
- **道具が動くと、エージェントは4つとも使う。** `knowledge-nest` だけのとき、113 回の呼び出しは `knowledge.grep` 34、`knowledge.read` 35、`knowledge.tree` 25、`knowledge.search` 19 だった（v4 は `knowledge.search` 56、`knowledge.read` 31 で、読むのはすべて誤り）。誤りは、ref でないパスを渡した `knowledge.read` の1回だけである。名前の正確な検索と、行を指して読むことが中心になり、基準の道具の使われ方（Grep と Read）に近づいた。
- **両方を渡すと、初めて Knowledge-Nest の道具も呼ばれた。** 呼び出しの 42.6% が Knowledge-Nest の道具（v3、v4 は 0%）で、そのほとんどは `knowledge.grep`、`knowledge.read`、`knowledge.tree` である。`knowledge.search` は3回だけだった。正解の hunk を当てた割合は 72.2% で、基準より +5.4 ポイント（95% 区間 −24.6〜+34.0、良い3件／悪い1件、符号検定 p = 0.625）である。PHP の課題は、基準も `knowledge-nest` だけも 0% だが、両方では 100% だった。差は揺れの中にある。
- **`knowledge-nest` だけでは、まだ基準に届かない。** 正解の hunk を当てた割合は −13.3 ポイント（95% 区間 −29.4〜+4.1、良い1件／悪い4件、p = 0.375）である。Go の課題では正解のファイルを外し、Python の課題では 0% だった。v4 と比べると、課題ごとの上下（Rust 0% → 60%、TypeScript 100% → 50% など）は、1回ずつの揺れと分けられない。
- **「届いた」の値は、Knowledge-Nest の出力の形を採点に教えてから数えた**（7.3節）。教える前は、`knowledge-nest` の正解の hunk に届いた割合が 47.4%、両方では 72.3% と出ていた。`knowledge.grep` の行と、`knowledge.read` の見出しの下のよくある行（`}` など）が、どのファイルの行か読まれず、数えられなかったためである。教えた後は、それぞれ 82.5% と 95.3% で、基準の 84.8% との差は −2.3 ポイント（95% 区間 −24.0〜+26.4）と +10.5 ポイント（+0.0〜+30.9）になった。正解の行のどこかに届いた課題は、どちらも 10件すべてである。採点し直しても、`file-search` の値と、どの道具の消費量も変わらない。「当てた」の値は、エージェントの答えで決まるので、もともと偏りはない。
- **届いてはいるが、答えに結びつかない。** `knowledge-nest` だけのとき、道具の結果は正解の hunk の 82.5% に届いているのに、エージェントが当てたのは 53.6% である（基準は 84.8% に届いて 66.9% を当てた）。正解のファイルのすべてに届くまでの量は、基準の 1.82 倍（95% 区間 1.23〜2.99、少ない0件／多い9件）だった。次の段で詰めるのは、結果の量と、どこを直すかを絞れる出し方である。
- **検索の結果の本文に、取り出した一時フォルダの絶対パスが出る。** `knowledge.search` の本文の前に `file:///C:/Users/…/Temp/pinpoint-bench-…/src/t_stream.c:672` の行が付く。`context.assemble` が、源の URL をそのまま書くためである。エージェントには要らない量で、手元のパスを外に見せる。
- 結果は `target/bench/pinpoint-v5`（採点し直したもの）にある。採点し直す前のものは `target/bench/pinpoint-v5-raw` にある。引数の検査で弾かれていた2回目の実行は、`target/bench/pinpoint-v5-failed` に残す（道具の名前を対応づけ損ねた最初の実行は消した）。

**pinpoint-bench、手数と量を減らした実行（v6）**。v5 と同じ課題・エージェント・回数で、[コードを扱う](code.md) 8.1節の A1〜A6 を入れた serve で流した。検索は場所を木の形で返して `path` で絞れ（A2、A3）、`knowledge.read` は `refs` でいくつもの場所を1回で読み（A4）、検索の説明にリポジトリの見取り図と勧める手順を書き（A5）、道具の定義を詰めた（A6）。

| 道具 | 正解のファイルを全部当てた | 正解の hunk を当てた割合 | 正解の hunk に届いた割合 | 1課題の o200k（中央値） | 呼び出し（中央値） | モデルの入力の合計 | キャッシュされない入力 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `file-search`（基準） | 100% | 75.4%（v5 66.9%） | 95.3% | 11,729 | 11.5 | 814,387（v5 791,714） | 172,031 |
| `knowledge-nest` | 100% | 69.8%（v5 53.6%） | 95.3%（v5 82.5%） | 10,346 | 8（v5 11） | 651,005（v5 1,161,151） | 153,331（v5 162,926） |
| `file-search+knowledge-nest` | 100% | 71.3%（v5 72.2%） | 94.8% | 12,658 | 8 | 579,219（v5 1,042,709） | 149,383（v5 143,657） |

- **`knowledge-nest` だけのモデルの入力の合計は、v5 の 56% になり、基準の 0.80 倍になった。** 道具の呼び出しは 113 回から 79 回に減った。正解のファイルのすべてに届くまでの量は、基準の 0.67 倍（95% 区間 0.44〜0.97、少ない9件／多い1件）で、v5 の 1.82 倍から逆転した。1課題の量の比は 0.85 倍（0.71〜1.17、少ない7件／多い3件）である。
- **当てた割合は、基準との差が揺れの中に入った。** `knowledge-nest` だけで 69.8%、基準は 75.4% で、差は −5.6 ポイント（95% 区間 −32.0〜+12.4、良い2件／悪い3件、p = 1.000）である。v5 の −13.3 ポイントから縮んだ。正解の hunk に届いた割合は、基準と同じ 95.3% だった。
- **PHP の課題（Carbon）の当て外しは、揺れだった。** v6 では `knowledge-nest` だけが 0% だったので、この課題だけを、どの組も3回ずつ解き直した（`target/bench/pinpoint-v6-php`）。当てたのは、基準、`knowledge-nest`、両方のどれも3回のうち2回で、v6 の1回を足すと、それぞれ4回のうち3回、2回、3回である。12回のすべてで、道具の結果に誤りの行が出ていた。
  - 正解は、`setUnitNoOverflow` が呼ぶ `mutateIfMutable` の中の1行（不変のインスタンスで `$date` でなく `$this` を返す）である。外した回は、どの組でも、誤りの行を読んだうえで、課題の題にある呼ぶ側の `setUnitNoOverflow` だけを答えに出していた。
  - `knowledge-nest` の外れの1回は、`Date::mutateIfMutable` を名指ししたが、行を付けなかった。pinpoint は hunk を行の重なりで判じ、この課題には正解のシンボルがないので、名前だけの答えは数えられない。
  - PHP の課題を4回の平均に置き換えると、正解の hunk を当てた割合は、基準 72.9%、`knowledge-nest` 74.8%、両方 68.8% になる。ほかの9課題は1回ずつのままである。v6 の表の差（−5.6 ポイント）のほとんどは、この課題の1回の外れから来ていた。
  - 1課題1回の実行では、課題ごとの当て外しを道具の違いと言えない。差を言うには、どの課題も複数回解く。
- **エージェントの手順が、勧めたとおりになった。** 20の実行のすべてで、初めの一手が `knowledge.search` だった（v5 では20のうち17が `knowledge.tree`）。`knowledge.tree` は 25 回から 2 回に減った。`knowledge.search` 29 回のうち 20 回は `path` で絞っていた。`knowledge.read` 26 回のうち 23 回が `refs` で複数を読み、1回で平均3つの場所を読んだ。
- **両方を渡すと、エージェントは Knowledge-Nest の道具だけを使った。** 呼び出しの 100% が Knowledge-Nest の道具（v5 は 42.6%）で、モデルの入力の合計は基準の 0.71 倍だった。誤りは、ref でないパスを渡した `knowledge.read` の1回だけである。
- **キャッシュされない入力は、あまり減らない。** 入力の合計が減った分の多くは、キャッシュされる、前のターンの文脈である。キャッシュされない入力は、基準より1割ほど少ない程度である。
- 結果は `target/bench/pinpoint`（v6）にある。

**pinpoint-bench、識別子を分けた索引と3回ずつの実行（v7）**。v6 の serve に、[コードを扱う](code.md) 9節の段2の `tokenizer: code` を足した。同じ課題・エージェントで、揺れを小さくするために、どの組も各課題を3回ずつ解いた（10課題 × 3回）。基準の道具は v6 と同じで、3回ずつ解き直した。

| 道具 | 正解のファイルを全部当てた | 正解の hunk を当てた割合 | 正解の hunk に届いた割合 | 1回の o200k（中央値） | 呼び出し（中央値） | モデルの入力の合計 | キャッシュされない入力 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `file-search`（基準） | 100% | 70.2% | 96.4% | 14,436 | 12 | 3,183,843 | 554,160 |
| `knowledge-nest` | 100% | 70.5% | 94.8% | 10,690 | 7.5 | 1,745,194（基準の 0.55 倍） | 381,886（0.69 倍） |
| `file-search+knowledge-nest` | 100% | 74.4% | 95.0% | 11,968 | 8 | 1,955,836（0.61 倍） | 382,940（0.69 倍） |

- **当てた割合は、基準と並んだ。** `knowledge-nest` だけで 70.5%、基準は 70.2% で、差は +0.3 ポイント（95% 区間 −13.0〜+18.0、良い2件／悪い3件、p = 1.000）である。両方を渡すと 74.4%（+4.2 ポイント、−10.1〜+21.8）だった。
- **量は、どの測り方でも基準より少ない。** `knowledge-nest` だけで、1課題の量の比は 0.69 倍（95% 区間 0.62〜0.84、少ない9件／多い1件）、正解のファイルのすべてに届くまでの量は 0.38 倍（0.20〜0.72、少ない10件／多い0件）である。両方を渡すと、それぞれ 0.75 倍と 0.54 倍だった。モデルの入力の合計は基準の 0.55 倍、キャッシュされない入力も 0.69 倍になった。
- **v6 との差のほとんどは、基準を3回ずつ測ったことから来る。** 基準の1回あたりのモデルの入力は、v6 の1回では 81,439、v7 の30回の平均では 106,128 だった。基準の道具は変えていないので、これは揺れである。`knowledge-nest` だけの1回あたりは 65,100 から 58,173 に（−11%）、呼び出しは 7.9 回から 7.8 回になった。`tokenizer: code` の効き目は、検索の順位では見える（[コードを扱う](code.md) 9節）が、エージェントの実行では揺れと分けられない大きさである。
- **PHP の課題（Carbon）は、`knowledge-nest` だけが3回のうち1回しか当てなかった。** 基準は2回、両方は3回である。外した2回は v6 と同じで、`Date::mutateIfMutable` を行なしで名指ししたものと、呼ぶ側の `setUnitNoOverflow` を出したものだった。3回とも、道具の結果に誤りの行（2968行目）が出ていた。道具が届けた行を、エージェントが答えに書かない外れである。
- **手順は v6 と同じだった。** 30の実行のすべてで、初めの一手が `knowledge.search` だった。`knowledge.search` 97 回のうち 72 回が `path` で絞り、`knowledge.read` 77 回のうち 63 回が `refs` で平均 2.3 の場所を読んだ。両方を渡すと、呼び出しの 96.4% が Knowledge-Nest の道具だった。
- 結果は `target/bench/pinpoint-v7` にある。

**pinpoint-bench、定義の名前で読む道具を足した実行（v8）**。v7 の serve に、[コードを扱う](code.md) 8.1節の B1（`knowledge.read` の名前の ref と `signatures`）を足し、v7 と同じく各課題を3回ずつ解いた。

| 道具 | 正解の hunk を当てた割合 | 正解の hunk に届いた割合 | 呼び出し（平均） | モデルの入力の合計 | キャッシュされない入力 |
| --- | ---: | ---: | ---: | ---: | ---: |
| `file-search`（基準） | 67.2%（v7 70.2%） | 92.2% | 11.9 | 2,973,418 | 506,179 |
| `knowledge-nest` | 75.3%（v7 70.5%） | 97.0% | 8.8（v7 7.8） | 2,198,668（基準の 0.74 倍） | 408,883（0.81 倍） |
| `file-search+knowledge-nest` | 68.3%（v7 74.4%） | 91.8% | 8.0 | 1,826,480（0.61 倍） | 373,067（0.74 倍） |

- **名前の ref も `signatures` も、一度も使われなかった。** 変わったのは道具の定義の量（902 から 983 トークン）だけで、エージェントの読み方は v7 と同じだった。B1 は取り下げた（[コードを扱う](code.md) 8.1節）。
- **v7 との差は、ほとんどが揺れである。** `knowledge-nest` の当てた割合は 75.3%（基準より +8.1 ポイント、95% 区間 −7.8〜+31.6）、1課題の量の比は 0.79 倍（0.68〜1.30、少ない7件／多い3件）、正解のファイルに届くまでの量は 0.45 倍（0.23〜0.78）だった。PHP の課題は、`knowledge-nest` が3回とも当て、基準は3回とも外した。v7 とは逆である。
- **v7 と v8 を合わせた60回ずつで見ると、`knowledge-nest` のモデルの入力の合計は基準の 0.64 倍、キャッシュされない入力は 0.75 倍である。** 道具がほぼ同じ2つの実行の組の平均が2割以上動くので、1つの実行（各30回）で言えるのは、2〜3割より大きい差だけである。
- 結果は `target/bench/pinpoint-v8` にある。

**pinpoint-bench、読んだ行が使う定義を添えた実行（v9）**。v7 の serve に、[コードを扱う](code.md) 8.1節の B2（`knowledge.read` の末尾に、読んだ行が使う同じファイルの定義を ref と見出しで添える）を足し、各課題を3回ずつ解いた。

| 道具 | 正解の hunk を当てた割合 | 正解の hunk に届いた割合 | 呼び出し（平均） | モデルの入力の合計 | キャッシュされない入力 |
| --- | ---: | ---: | ---: | ---: | ---: |
| `file-search`（基準） | 80.7%（v7 70.2%、v8 67.2%） | 96.1% | 12.1 | 2,788,018 | 523,392 |
| `knowledge-nest` | 74.8%（v7 70.5%、v8 75.3%） | 92.1% | 7.9 | 1,821,054（基準の 0.65 倍） | 391,271（0.75 倍） |
| `file-search+knowledge-nest` | 69.5%（v7 74.4%、v8 68.3%） | 92.1% | 7.2 | 1,737,241（0.62 倍） | 380,662（0.73 倍） |

- **添えた定義は使われた。** 60の実行（`knowledge-nest` と両方の各30）の `knowledge.read` 154回のうち102回に一覧が付き、並んだ488の定義のうち96（20%）を、エージェントが後で読んだ。2回目より後の行の範囲の読みのうち33は、一覧に出た定義を、間に検索も grep も挟まずに読んだものだった。一覧の量は1回の実行で約1,000字で、`knowledge.read` の出力の 4.4% である。
- **最初の読みの後の呼び出しは減ったが、揺れと分けられない。** 最初の `knowledge.read` の後の呼び出しは、v7 と v8 の 5.17 回に対して 4.62 回、そのうち検索と grep は 3.15 回に対して 2.83 回だった。差は標準誤差の 1.1 倍である。
- **基準に対するモデルの入力の比は変わらない。** `knowledge-nest` は基準の 0.65 倍で、v7 と v8 を合わせた 0.64 倍と同じである。今回は基準の入力も v7 と v8 の平均より1割少なく、当てた割合も 80.7% と高かった。
- **当てた割合の差は、1つの課題の1回の実行による。** `knowledge-nest` は基準より 5.9 ポイント低く（95% 区間 −13.3〜−1.2、悪い3件／良い0件）、1課題の量の比は 0.77 倍（0.65〜0.93、少ない9件／多い1件）、正解のファイルに届くまでの量は 0.38 倍（0.19〜0.61）だった。Python の課題（openlibrary）の1回が、7回の呼び出しで答え、正解の hunk の 14% にしか届かなかった。同じ課題のほかの2回は、v7 と v8 と同じく 82〜95% に届いている。
- 結果は `target/bench/pinpoint-v9` にある。

## 8 最適化の目的

```yaml
optimize:
  base: KnowledgeNestfile.yaml
  vary: …
  measure:
    eval: { data: default, split: dev }
    jmteb: { tasks: [MultiLongDocRetrieval], split: dev }
    pinpoint: { set: "core:smoke", base: bench/code.yaml, model: luna, runs: 1 }
  goal:
    main: eval.evidence_recall@context
    tie: eval.mrr@10
    keep:
      jmteb.ndcg@10: { drop: 0.01 }
      pinpoint.hit@file: { drop: 0.05 }
    limits: { eval.search_p95_ms: 200 }
  repeat: 2
  limit: { candidates: 20, model_calls: 2000 }
```

- **今の `eval` のキーは、`measure.eval` の短い書き方として残す。** `measure` を書かなければ、今のとおり自前の評価だけで測る。
- **`main` で並べ、`tie` で同じ値を分ける。** `keep` は、基準より `drop` を超えて下がった試行を外す。`limits` は、超えた試行を外す。
- **安い順に測る。** `eval`、`jmteb`、`pinpoint` の順に測り、前の測り方で基準より悪い試行や外れた試行は、後の測り方を流さない。
- **誤差の下限を測る**（B18）。基準を `repeat` 回流し、値のばらつきより小さい差は「差なし」とする。jmteb では埋め込みの量子化、pinpoint ではエージェントの答えの揺れがある。
- **試行の記録には、測り方ごとの `EvalReport` の ID を残す。** 何で測ったかを、試行ごとに再現できる。

## 9 ステージの名前と操作

| ステージの名前 | 型 | 指す Snapshot |
| --- | --- | --- |
| `default` | `EvalCases` | 最後に `eval_data` の流れで作った評価データ |

- **評価データの名前は、今と同じく `default` と `--tag` で付ける。** 設定の `data: default` の意味は変わらない。
- **評価のレポートには、ステージの名前を付けない。** 今のとおり `--tag` で付ける。
- **名前を動かす決まりは、ほかのステージと同じである。**

| コマンド | 変わること |
| --- | --- |
| `nest eval-data generate` | 設定の `eval_data` の区切りを流す。区切りがなければ、今の引数（`--model`、`--count`、`--kind`、`--doc`）から `eval.generate` と `eval.check` を組み立てる |
| `nest eval-data propose` | 足す。目的と分類の案を YAML で書き出す（5.1節） |
| `nest eval-data label <dataset>` | 足す。質問だけのケースに根拠の候補を付ける（5.1節） |
| `nest eval-data review` | `--export`、`--import`、`--sample`、`--all` を足す（5.4節） |
| `nest eval-data profile <dataset>` | 足す。評価データのレポートを出す（5.5節） |
| `nest eval` | `eval.run` と `eval.score` を流す。出力は今と同じ形に、6.4節の値を足す |
| `nest optimize` | `measure` と `goal` を読む（8節） |

## 10 例

保守の手引き3件（pump.md、filter.md、valve.md）がある。サンプルは、質問と根拠の組が2件ある（S1）。

| ステップ | Snapshot に入るもの | RunLog にだけ残るもの |
| --- | --- | --- |
| `eval.import` | `EvalCases` #40：サンプルの2件（`origin: sample`、`provided`） | 読んだファイルの観測 |
| `eval.generate` | `EvalCases` #41：#40 の2件と、作った10件（`generated`、分類つき） | `Produced`：依頼 → ケース（10件）。モデル、引数 |
| `eval.check` | `EvalCases` #42：12件。2件は落ち、各ケースに `checks` | 落とした理由ごとの件数（`counts`） |
| `eval.review` | `EvalCases` #43：抜き取りで見た4件の状態が `reviewed` か `rejected` に | 読んだ確認のファイルの観測 |
| `eval.split` | `EvalCases` #44：`split` つき | 名前 `default` → #44 |
| `eval.profile` | `EvalProfile` #45：割合、重なり、網羅、モデル | — |
| `eval.run` | `EvalRun` #46：流し方（Bundle #23、`o200k_base`）、ケースごとの候補と文脈 | 遅延の分位（`stats`） |
| `eval.score` | `EvalReport` #47：測り方、集計、ケースごとの結果 | タグ `baseline` → #47 |

続けて、次のように変えたときの動きである。

| 変えたもの | やり直すもの | 新しい Snapshot |
| --- | --- | --- |
| 指標に `metric.budget` を足した | `eval.score` だけ（`eval.run` は `Reused`） | `EvalReport` |
| 検索の設定の `top_k` | `eval.run` と `eval.score` | `EvalRun`、`EvalReport` |
| `eval.generate` の `count` を 10 から 20 に | 足りない10件の依頼だけ。前の10件は `Produced` から引く | `EvalCases` から後 |
| pump.md を書き換えた | `eval-data sync` で、pump.md の根拠を持つケースが `needs_review` になる | `EvalCases` |

## 11 モジュール

| モジュール | 作る型 | 引数 |
| --- | --- | --- |
| `eval.import` | `EvalCases` | `path`（必須）、`origin`（既定 `sample`） |
| `eval.label` | `EvalCases` | `model`（必須）、`pool`（検索ごとの件数。既定 30） |
| `eval.generate` | `EvalCases` | `model`（必須）、`count`、`purpose`、`categories`、`low_overlap`、`match`、`seed` |
| `eval.check` | `EvalCases` | `model`、`closed_book`（既定 `true`） |
| `eval.review` | `EvalCases` | `path`（必須） |
| `eval.split` | `EvalCases` | `test_ratio`、`seed` |
| `eval.profile` | `EvalProfile` | `baseline`（安い基準の評価レポート。任意） |
| `eval.run` | `EvalRun` | `split`、`include_generated`、`budgets` |
| `eval.score` | `EvalReport` | 指標のモジュールの並び |

- **`eval.evidence` は、`eval.run` と `eval.score` を続けて流す短い書き方として残す。** 今の設定の `eval: - eval.evidence: { data: default, split: dev }` は、そのまま動く。
- **`eval.jmteb` と `eval.pinpoint` は、例の中でだけ使える**（7.1節）。

## 12 今の実装と移し方

| 今あるもの | 場所 | 移し方 |
| --- | --- | --- |
| 従来の流れの評価データと評価 | `src/eval_data.rs`、`src/eval_generate.rs`、`src/eval_stage.rs`、`src/evidence_match.rs`、表 `evaluation_datasets` | ケースを新しい形に読み替えて、`EvalCases` に入れる。判定と区間の計算は使い回す |
| 新しい保管での試作 | `src/assess.rs`（`eval.evidence`） | この文書の `eval.run` と `eval.score` に作り直す |
| 最適化 | `src/optimize.rs` | 試行の測り方を `Measure` にする。今の回収と MRR は `EvalMeasure` になる |
| JMTEB の道具 | `tools/jmteb`（CLI を包む） | 残す。`JmtebMeasure` は CLI を通さずに測る |

**ケースの読み替え**

| 今の項目 | 新しい項目 |
| --- | --- |
| `doc`、`quote`、`prefix`、`suffix`、`page`、`heading` | `evidence[].document`、`evidence[].range` |
| `original_hash` | `evidence[].document_hash` |
| `kind` | `categories.wording` |
| `input_by`、`generation` | `origin`、`generation` |
| `reviewed_by` | `review` |
| ガイドの形の `source`、`document`、`quote` | `evidence[].document`（`source:document`）、`evidence[].range.quote` |

- **読み替えた評価データは、ケースの中身が変わるので、新しい ID になる。** 前の評価レポートとは比べられない。移したときに、前の基準を新しい形で測り直す。

### 12.1 先に従来の流れへ入れたもの

新しい保管とフレームワークの上の `eval.*` ステップを作る前に、作り方と測り方の中身を、従来の流れ（`nest init` のプロジェクト、`state.sqlite`）に入れた。ケースは今の形のまま、項目を足している。新しい形への読み替えは、12節の表のとおり後で行う。

**設定**

従来の流れは区切りの `modules` を持たないので、5.2節のステップの引数を、`eval-data` の下にステップごとのキーで書く。`use` は今のとおり選んでいる評価データの名前である。

```yaml
eval-data:
  use: default
  generate:            # eval.generate の引数。purpose があるときだけ、目的つきで作る
    model: luna
    purpose: 設備の点検と修理の手順を探す
    users:
      - { name: 保守担当者, share: 0.7, note: 現場で手順を確かめる }
      - { name: 新任者, share: 0.3, note: 用語に慣れていない }
    categories:
      answer: { fact: 0.6, summary: 0.2, reasoning: 0.2 }
      wording: { lexical: 0.2, paraphrase: 0.5, identifier: 0.15, variant: 0.15 }
      evidence: { single: 0.8, multiple: 0.2 }
    low_overlap: { below: 0.5, share: 0.5 }
  check:               # eval.check の引数
    model: luna
    closed_book: true
```

**コマンド**

| コマンド | すること | 置き場所 |
| --- | --- | --- |
| `nest eval-data generate [--count <n>]` | `generate.purpose` があれば、利用者と分類の割合で足りない分から作り、`categories` と `checks.overlap` を付ける。`--kind` か `--doc` を付けると今の作り方になる | `src/eval_purpose.rs` |
| `nest eval-data check [<dataset>] [--all]` | `generated` のケースを8件ずつモデルに確かめさせ、`checks.agent` と `checks.closed_book` を書く。`--all` は全件 | `src/eval_quality.rs` |
| `nest eval-data profile [<dataset>]` | 5.5節のレポート（状態、分類ごとの割合と目標、重なり、ほぼ同じ質問、確認の結果、モデル、網羅）を出す | `src/eval_quality.rs` |
| `nest eval-data export <dataset> --output <file> --review [--sample <n>]` | 5.4節の抜き取り。確認で引っかかったケースと、答えの型ごとに `n` 件（既定 3）を書き出す | `src/eval_quality.rs` |
| `nest eval` | 回収の主な値に `evidence_recall_any@k` と `evidence_recall_all@k` を足し、内訳に `user`、`answer`、`evidence`、`origin` の軸を足す | `src/eval_stage.rs` |

- **作ったケースを評価に含めるには、`eval.include_generated: true` を書く。** 今のとおり、既定では人の確かめていないケースを数えない。
- **`check` は、今の版の確認がまだのケースだけを見る。** 確認の依頼を変えて版を上げると、もう一度すべてを見る。記録には、設定の別名（`model`）と、実際の提供元とモデル（`provider_model`、例 `openai:gpt-6-luna`）を残す。生成と確認が同じモデルかは、`provider_model` で比べる。
- **抜き取りのファイルは、今の `export` と同じ JSON Lines である。** 5.4節の YAML の確認ファイルと `--import` は、まだない。
- **まだないもの。** `Searcher`、`Measure` と最適化の `measure`／`goal`、`eval.label`、`propose`、答えられない質問の型、関連度、`metric.budget`、`Produced` による引き直し。

**`gpt-6-luna` で通した結果**（`benches/retrieval/corpus` の23文書、keyword の設定）

| 手順 | 結果 |
| --- | --- |
| `generate --count 24` | 24件（引用が抜き出しにない3件は落とした）。利用者、答えの型、言い回し、根拠の数の割合は、目標との差が 0.03 以内。引用との重なりが 0.5 未満の質問は 92% |
| `check` | 確認の版 1 では 12件 ok／12件 要確認。半分は、引用と一般語が1語重なるだけで paraphrase に合わないとした。paraphrase の定義を「キーワード検索が当たる特徴的な語を避ける」に直した版 2 では、15件 ok／9件 要確認。文脈なしで答えられたケースは 0件 |
| `generate --count 8`（版 6）と `check` | 8件を足し、32件で 25件 ok／7件 要確認 |
| `profile` | 網羅は23文書中14文書。生成と確認が同じモデルである旨と、人の書いた質問がない旨を `notes` に出す |
| `eval` | `evidence_recall@context` 0.281、`evidence_recall@10` 0.688。答えの型では fact 0.421、summary 0.143、reasoning 0.000（@context）。届かなかった根拠の26件は、多くが上位10件に入ったのに文脈の 4000 文字に入らなかった（`over_budget`） |

- **文脈に入らない理由を確かめる。** 1位の根拠でも `over_budget` になるケースがある。`fill_budget` で1件目の前後が予算を埋めている可能性がある。評価の層ではなく、検索の層の課題として調べる。
- **生成の依頼の版は 6、確認の依頼の版は 2 である。** 依頼の中身を変えたら、版を上げる。

### 12.2 今のビルドの上の最適化

新しい保管の索引には、まだベクトル索引がない（[索引の層](index.md) 12節）。そのため、最適化の土台（`Measure` と `goal`）は、6.2節のとおり今のビルドの上に先に作る。索引の層ができたら、Bundle を開く `Searcher` に替える。

**試行**

- **試行では `transform`、`index`、`search` を変えられる。** 先に各プロジェクトで `nest build` を実行する。最適化の開始時に、使うビルドの ID をプロジェクトごとに固定する。各試行で変える区切りは丸ごと置き換える。
- **`search` だけを変えるときは、基準の索引を再利用する。** 問い合わせの埋め込みは各試行で求める。
- **`transform` を変えるときは基準の文書から、`index` だけを作り直すときは基準のチャンクから始める。** `nest build --from <段階> --input <基準のID> --config <試行の設定>` と同じ処理で候補を作り、そのビルドを評価する。作業中のファイルは読み直さず、利用中のビルドも切り替えない。モデルを使う設定では新しいチャンクの埋め込みなどに費用がかかることがある。
- **指示の書き方は変えない。** 選択肢は、今のとおり短い書き方（`- retrieval.vector: { weight: [1, 2, 4] }`）で区切りを書き、その区切りを置き換える。今のプロジェクトの形（`modules` に `use` と `with`）に直して当てる。
- **基準の設定ファイルが今のプロジェクトの形なら、`nest optimize` はこの流れで動く。** 新しい保管の形なら、今のとおりに動く。
- **長文検索での実行例。** [チャンク長の比較](../benches/retrieval/optimize-length.yaml)を `nest optimize` に渡す。基準が800字、重なり100字なら、重なりの比率を保ったまま400字と1600字を比べられる。
- **コード検索での実行例。** [定義の長さと識別子の分け方の比較](../benches/retrieval/optimize-code.yaml)は、`nest init mcp --code` のプロジェクトで、定義を区切る上限3通りと `code`、`lindera` の2通りを組み合わせる。`index.outline` はどの候補にも残す。開発用の質問に根拠の行を引用し、文脈に入った割合で選ぶ。文書名だけで測ると、同じファイルの別の関数を返しても正解になる。
- **結果の見方。** `.knowledge-nest/trials/<名前>/results.json` の `best_trial` は、条件を満たす試行のうち順位が最も高い番号である。同点なら番号が小さい方を選ぶ。0 は基準、該当する試行がなければ `null` になる。各試行の `builds` に測り方ごとのビルド ID、`reports` にレポート ID を残す。検索設定は同じビルドでも異なるので、再測定には同じフォルダーの `<測り方>-<番号>.yaml` も使う。

**測り方**

- **`EvalMeasure` は、1つのプロジェクトの、1つの評価データと分割で測る。** 値は、ケースごとの `evidence_recall@context`、`mrr@10`、`ndcg@10` と、それぞれの平均である。
- **指示の `measure` に、名前を付けて並べる。** 各測り方は、自分のプロジェクトの基準のビルドを持つ。試行で置き換える区切りは、どの基準のビルドにも同じものを当てる。そのため、検索で使うモデルの名前は、どのプロジェクトにもなければならない。
- **`goal` は8節のとおりである。** 値の名前は「測り方の名前.指標」である。`main` で並べ、`tie` で同じ値を分け、`keep` で基準より `drop` を超えて下がった試行を外す。
- **`measure` を書かなければ、今のとおりである。** `eval` の評価データで、回収と MRR で比べる。
- **`measure` は書いた順に実行する。** 短時間で測れる `keep` の対象を先に置く。基準はすべて測り、候補は許容幅を超えた時点で残りの測定を省く。許容幅と同じ低下なら次に進む。`keep` を指定して基準の測定に失敗した場合は、候補を測らない。
- **途中で外した候補も記録する。** `results.json` の `left_out` に理由を残し、`values` と `reports` には測定済みの結果だけを残す。下の例で基準の回収率が 0.42 なら、0.41 の候補は `mldr` まで測り、0.40 の候補は `own` で止める。
- **後で足すもの。** `repeat`（誤差の下限）、`limits`（8節）。

```yaml
optimize:
  base: KnowledgeNestfile.yaml
  vary:
    - name: fusion
      options:
        rrf:
          search:
            - query.normalize: { unicode: nfkc }
            - retrieval.keyword: { top_k: 100 }
            - retrieval.vector: { model: ruri, top_k: 100, weight: [1, 2, 4], query_prefix: "検索クエリ: " }
            - fusion.rrf: { k: [20, 60] }
            - context.assemble: { budget_chars: 4000 }
  measure:
    own: { data: default, split: dev }
    mldr: { project: ../mldr, data: default, split: dev }
  goal:
    main: mldr.ndcg@10
    tie: own.evidence_recall@context
    keep:
      own.evidence_recall@context: { drop: 0.01 }
```

**JMTEB は評価データとして取り込む**

- **タスクの文書と質問を、プロジェクトの文書と評価データに書き出す例を作る**（`examples/jmteb_project.rs`）。jmteb-rust は開発用の依存のままで、製品には入らない。
- **文書は `docs/` に1件1ファイルで書く。** ケースの根拠は文書の全体（4.2節の `range` なし）で、関連度は1である。分割は、タスクの分割の名前（`dev` か `test`）をそのまま使う。
- **調整には `MultiLongDocRetrieval` の dev（200問、文書10,000件）を使う。** `JaGovFaqsRetrieval` は test だけを取り込み、選んだ後に1回だけ測る（B9）。
- **7.2節の `JmtebMeasure` は未実装である。** 今は評価データとして取り込んだプロジェクトで索引も比較できる。最終的な値は `tools/jmteb` で確認する。Pinpoint のエージェント実行と採点は別に行う。

**文書の全体を根拠にするケース**

- **今の評価データは、根拠に引用を求める。引用のない根拠（`doc` だけ）も受け付ける。**
- **引用のない根拠は、文脈か上位 k 件に、その文書の抜粋が1つでもあれば、届いたとする。**
- **順位は、文書ごとにまとめて数える。** 結果の並びから、同じ文書の2件目以降を除いた順位である。jmteb-rust（MTEB）と同じ数え方なので、関連度が1だけのとき、`ndcg@10` は JMTEB の nDCG@10 と同じ値になる。
- **例。** 検索が A#1、A#2、B#1、C#1 の順に返し、正解が B なら、順位はチャンクの順の3ではなく2である。`mrr@10` は 0.5、`ndcg@10` は 1/log2(3) = 0.63 である。
- **上位10件の文書をそろえるには、`top_k` を大きくする。** 長い文書では、1つの文書が多くのチャンクを占めるためである。JMTEB の道具（`tools/jmteb`）と同じく、100 にする。
- **MLDR の長い質問も最後まで評価するには、基準と候補の両方で `retrieval.keyword` に `long_query: trim` を指定する。** `nest eval` は検索の失敗で止まる。`tools/jmteb` は拒否された質問を0点で数えるので、比較するときはこの設定をそろえる。
- **引用のある根拠は、今のとおりチャンクの順で数える。**

**流れの例**

| 手順 | 作るもの | 作らないもの |
| --- | --- | --- |
| 基準を `nest build` で作る（own と mldr の各プロジェクト） | 索引、埋め込み | — |
| 試行1（`weight: 2`、`k: 60`）を `own` で測る | 評価のレポート1件 | 索引、埋め込み |
| 試行1を `mldr` で測る | 評価のレポート1件 | 索引、埋め込み。問い合わせの埋め込みは毎回求める |
| 試行を並べる | 試行の記録（測り方ごとのレポートの ID と値） | — |

### 12.3 MCP の用途ごとに設定を選ぶ

文書とコードは別のプロジェクトで最適化し、設定と採用の判断を分ける。片方の点数で他方の低下を埋め合わせない。

| MCP | 開発時の比較 | 採用の判断 |
| --- | --- | --- |
| 文書 | [チャンク長の比較](../benches/retrieval/optimize-length.yaml)で文書単位の順位を測る | jmteb-rust の nDCG@10 を同じ質問で基準と比較する。Recall@10 と MRR@10 も記録する |
| コード | [コードの設定](../benches/retrieval/optimize-code.yaml)で根拠の行が文脈に入るかを測り、dev のツール呼び出しを再生する | pinpoint-bench で同じ課題を同じモデル・予算で複数回解く。主指標は最終回答で当てた修正箇所の割合（`hunk_hit_recall`）。到達率（`hunk_recall`）、入力トークン、呼び出し回数も比較する |

**文書 MCP のチャンク長の比較（2026-12-12）**

`tools/jmteb` で MultiLongDocRetrieval の dev 200問、文書1万件を測った。`benches/retrieval/keyword.yaml` のチャンク長と重なりだけを変えた。Lindera、検索上限100件。どの設定も長い質問1件が拒否され、0点に含めた。

| 長さ / 重なり（字） | nDCG@10 | 基準との差の95%区間 | Recall@10 | MRR@10 |
| --- | ---: | ---: | ---: | ---: |
| 800 / 100（基準） | 0.67184 | — | 0.725 | 0.65485 |
| 400 / 50 | 0.66028 | −0.0330〜+0.0071 | 0.715 | 0.64294 |
| 1600 / 200 | 0.67110 | −0.0155〜+0.0145 | 0.730 | 0.65249 |

基準の800字を維持する。どちらの差の区間も0を含む。3設定とも上位10文書に正解がある質問が140問、一度もない質問が49問だった。そのうち34問は上位100件まで広げても見つからない。次は、この34問で別の検索方法が正解を候補に加えられるかを測る。記録は `target/bench/mldr-dev-113842` にある。

**コード MCP の定義の長さの比較（2026-12-12）**

pinpoint-bench の v9 の記録から dev の OpenLibrary だけを取り出し、`--replay` で同じ呼び出しを再生した。`nest init mcp --code` の設定で `chunk.code.tree_sitter.max_chars` だけを変えた。`knowledge-nest` 単独の3回で比べる。

| 定義の上限（字） | 修正箇所への到達率 | ツール出力のトークン数（中央値、o200k_base） |
| --- | ---: | ---: |
| 800 | 63.6% | 19,534 |
| 1600（基準） | 63.6% | 19,216 |
| 2400 | 63.6% | 19,117 |

基準の1600字を維持する。1課題で到達率は同じであり、エージェントが最終回答で当てた割合は再測定していない。再生では、検索結果が変わっても次に読む場所は変わらない。記録は `target/bench/pinpoint-dev-length` にある。

v9 全体は設定の選択から外し、同じ設定で再生の確認をした。`knowledge-nest` 単独の10課題×3回で、到達率は92.1%のまま、ツール出力の中央値は11,373.5から10,987トークンになった（`target/bench/check-replay-v9`）。7.3節のモデル入力の合計とは集計対象が異なる。

**文書 MCP でのベクトル検索の予備比較**

MLDR dev の全1万文書の先頭180字と200問を Ollama の `ruri-v3-310m`（Q8_0）で埋め込み、内積で文書を並べた。チャンク長3通りで上位100件に正解が入らなかった34問のうち、4問はベクトル検索の上位100件に、1問は上位10件に入った。先頭だけの検索の nDCG@10 は0.35248だった。

800字のキーワード検索と先頭のベクトル検索からそれぞれ上位10文書を取り、文書 ID で RRF を計算した。重み4通り × 定数3通りで最高はベクトルの重み0.25、定数1の0.67452。基準との差は+0.00268で、質問単位のブートストラップ95%区間は−0.0003〜+0.0069だった。dev 上で選んだ最高値で、優位性はまだ確認できない。

[ハイブリッド検索の探索例](../benches/retrieval/optimize-hybrid.yaml)は同じ12通りとキーワード単独を、構築済みの `ruri` 索引で比較する。`fusion.rrf` はチャンク単位、`fusion.document` は文書単位で融合する。両方式で重み4通りと定数3通りを試し、基準・キーワード単独を合わせて26試行になる。製品では文書全体のチャンクに対して検索するため、上記の冒頭180字の予備比較とは別に測る。MLDR の場合は基準の検索にも `long_query: trim` と `top_k: 100` を設定する。

**コード MCP での一致語による並べ替え**

[一致語の比較](../benches/retrieval/optimize-code-coverage.yaml)は、キーワード検索の上位50件に [rerank.code_coverage](modules.md#rerankcode_coverage) を適用する。OpenLibrary の dev 3回の各2回目の検索で、修正対象ファイルの最初の順位は基準で4・12・9位、`boost: 5` で1・7・3位、`boost: 15` で1・1・1位だった。初回検索ではいずれも上位10件に入らなかった。固定した呼び出しで修正箇所に届いた割合は3設定とも63.6%。この段階では任意の設定とし、既定値は変えない。

**定義名による検索と文書単位の融合（2026-12-12）**

[定義検索の比較](../benches/retrieval/optimize-code-outline.yaml)は、`index.outline` とキーワード索引を持つビルドで行う。OpenLibrary の dev 3回を再生し、検索結果のうち修正対象ファイルが最初に現れた場所の順位を調べた。初回は上位10件、2回目は上位20件で、圏外は「—」とした。融合は `fusion.rrf`、定数10、キーワードの重み1。

| 定義名の重み | 初回の順位 | 2回目の順位 | 修正箇所への到達率 |
| --- | --- | --- | ---: |
| 定義検索なし | —・—・— | 4・12・9 | 63.6% |
| 0.25 | —・—・— | 3・12・10 | 63.6% |
| 1 | —・—・— | 1・10・9 | 63.6% |
| 2 | 8・8・8 | 5・14・9 | 63.6% |
| 2 と `rerank.code_coverage` の `boost: 15` | 7・7・— | 2・2・1 | 63.6% |

重み2で初回の候補に修正対象が加わった。ただし、再生ではその後の呼び出しと最終回答は固定されている。既定の検索方法は維持する。記録は `target/bench/pinpoint-dev-length/outline-*` にある。

文書 MCP の `fusion.document` は各検索結果の先頭から、ソース ID、文書 ID、版が同じものを1件にまとめて順位を付ける。各文書の得点は検索ごとの `weight / (k + 順位)` の和で、最も大きな加点を与えた抜粋を返す。検索1種類でも文書の重複を取り除ける。同じ文書の複数の抜粋を文脈に含めたい場合はチャンク単位で比較する。2文書の動作確認で26試行が完了した。MLDR での精度は未測定である。

### 12.4 文書 MCP の複数クエリ検索（2026-12-12）

MultiLongDocRetrieval の dev 200問・1万文書を `examples/jmteb_project.rs` で取り込んだ。800字・重なり100字の Lindera 索引を固定し、[探索設定](../benches/retrieval/optimize-multi-query.yaml)を `nest optimize` で比較した。すべての試行で `top_k: 100` と `long_query: trim` を使った。12.3節で拒否された長い質問1件はこの基準でも1位に入るため、比較の起点は0.67684になる。

| 設定 | nDCG@10 | MRR@10 | 正解が上位10文書にある質問 | 正解が上位100文書にある質問 |
| --- | ---: | ---: | ---: | ---: |
| キーワード検索（基準） | 0.67684 | 0.65985 | 146 | 160 |
| 珍しい語を2語 | 0.67284 | 0.64594 | 151 | 162 |
| 珍しい語を4語 | 0.68055 | 0.65660 | 151 | 162 |
| 節の分割 | 0.67463 | 0.65381 | 148 | 160 |
| 3語と節、k=1、原文の重み2 | 0.68664 | 0.66752 | 149 | 163 |
| 3語と節、k=1、原文の重み4 | **0.68690** | 0.66527 | 151 | 162 |
| 3語と節、k=10、原文の重み2 | 0.68278 | 0.65812 | 152 | 163 |
| 3語と節、k=10、原文の重み4 | 0.68490 | 0.66569 | 149 | 162 |

- **[最良の設定](../benches/retrieval/multi-query.yaml)** は元の質問を重み4で残し、出現チャンクの少ない3語と、末尾から取り出した節で合計最大4回検索する。結果は文書単位で融合する。外部モデルは使わない。
- **何が変わったか。** 基準から nDCG@10 が上がった質問は10問、下がった質問は5問。上位10文書には新たに5問が入り、外れた質問はなかった。12.3節の34問のうち、長い質問の切り詰めで1問、追加検索でさらに2問が上位100文書に入った。後者の2問は上位10文書には届いていない。
- **採用の判断。** nDCG@10 の差は+0.01006。質問単位の対応付きブートストラップ95%区間は+0.00131〜+0.01986（1万回、乱数の種123）。同じ dev で7候補から選んだ後の区間で、選択の影響を補正していない。未知の質問での優位性はまだ確認できないので、既定の検索設定は維持する。
- **再測定。** 文書全体が根拠のとき、`evidence_recall@k` も文書の重複を除いた順位で判定するように直した。引用はチャンク単位で、文脈への回収は実際の文脈で判定する。基準、基準に `fusion.document` だけを追加したもの、最良の設定を再測定し、順に Recall@10 は0.730、0.730、0.755。検索時間の95パーセンタイルは約126、121、156ミリ秒だった。他の処理も動いていたため時間は参考値である。
- **記録。** `target/bench/expand-dev-215155` の `base-final.json`、`doc-only-final.json`、`winner-final.json` が再測定の結果。初回の試行表の上位件数は、各質問で該当順位までの nDCG が0を超えた件数で数えた。どの質問も正解文書は1件である。

- **jmteb-rust との照合。** 最良の設定を `tools/jmteb` で別に構築し直して採点した。拒否された質問は0件。200問すべてで nDCG@10、MRR@10、Recall@10 が `nest eval` の再測定と一致した。これは同じ dev データ上での採点方法の確認である。

## 12.5 文書とコードの最適化の追加検証（2026-12-12）

### 文書検索

[文書の比較設定](../benches/retrieval/optimize-document-proximity.yaml)は、12.4節と同じ索引・評価指標で使う。基準、前回の設定、追加検索4通り、文字2文字組の近接度を使う並べ替え4通りを比較する。上位30件の並べ替えでは120字、重み1で dev の nDCG@10 が0.68510となり、前回の0.68690を超えなかった。追加検索では、出現チャンクが少ない5語、節、原文を合わせて最大4回、原文の重み1、文書単位の RRF の定数1で0.68760を得た。これを固定してから、別に取り込んだ test を `nest eval --split test` で測った。

| MLDR test（200問） | nDCG@10 | MRR@10 | Recall@10 | 文脈に正解文書を含む割合 |
| --- | ---: | ---: | ---: | ---: |
| キーワード検索、長い質問を切り詰め | 0.66837 | 0.64844 | 0.730 | 0.675 |
| 追加検索、5語と節 | 0.67374 | 0.65120 | 0.745 | 0.705 |

nDCG@10 は9問で上がり、12問で下がった。差の平均は+0.00537、質問単位の対応付きブートストラップ95%区間は−0.00956〜+0.02137（1万回、Python の乱数の種123）。上位10件に新たに3問が入り、外れた質問はなかった。目標の0.700には届いておらず、既定値は維持する。test を今後の設定選びに使うと、同じ test では汎化性能を検証できなくなる。記録は `target/bench/proximity-test/{base,tuned}.json` にある。

### FAQ検索

JaGovFaqsRetrieval の test 2,048問・22,794文書に対し、MLDRで選んだ設定を最初に測定した。言い換えの影響を調べるため、[ハイブリッドの比較設定](../benches/retrieval/optimize-hybrid.yaml)から文書単位の融合も追加で測った。Linderaのキーワード検索に Ollama の Ruri v3 310M（Q8_0、23,482チャンクの厳密検索）を重み2で加え、各100件、RRFの定数10とした。長い質問には `long_query: trim` を適用した。

| JaGovFaqs test | nDCG@10 | MRR@10 | Recall@10 | 検索時間の中央値 |
| --- | ---: | ---: | ---: | ---: |
| 追加検索、5語と節 | 0.60217 | 0.55252 | 0.75684 | 13.1 ms |
| キーワードと Ruri の文書単位の融合 | 0.74968 | 0.70471 | 0.88721 | 48.1 ms |

記録は `target/bench/proximity-faq/{tuned,semantic-final}.json`。同じ test の初回結果を見て追加した比較で、汎化性能の確認には別の質問が必要。FAQ用の最適化には手元の dev 質問を使う。目標の0.800には届いていない。時間は他の評価も並行していたため参考値。

### コード検索

[修正箇所とファイル順位の比較設定](../benches/retrieval/optimize-code-localization.yaml)には `index.keyword`、`index.outline`、`metric.evidence_rank`（10位）と `metric.evidence_recall`（context）が必要。修正前のコードで作った同じビルドに対し、次の2種類の dev データを取り込む。タグは `nest eval-data tag files <id>` と `nest eval-data tag places <id>` で付ける。

- `files` は正解ファイルを `doc` で指定する。ファイルの nDCG@10 が基準を下回る候補を除く。
- `places` は同じ質問とファイルに対し、修正前の該当箇所を `quote` で指定する。文脈に回収した引用の割合を優先し、同点のときにファイルの nDCG@10 で選ぶ。

OpenLibrary の dev 1課題で v9 の単独実行3回から得た11件の検索文を使い、各検索文に同じ正解ファイルと、差分の前後の行を含めた修正前の10範囲を対応付けた。これは検索の代理指標で、11件は独立な課題ではない。pinpoint-bench が判定する22箇所の到達率、最終回答で特定できた割合とは分けて扱う。

40候補中、定義の重み2、RRFの定数10、上位50件で `rerank.proximity` の `unit: identifier`、120字、重み15が選ばれた。基準に比べてファイルの nDCG@10 は0.4992から0.7601、上位10ファイルへの回収は6/11から10/11、引用の文脈への回収は4/110から5/110になった。記録は `target/bench/proximity-code/fixed.json`。これは各検索の結果をファイル単位にまとめて採点した値であり、MCPの表示件数とは異なる。

v9の10課題×3回で同じ設定を再生すると、単独で修正箇所に到達した割合は92.1%のまま、ツール出力の中央値は11,373.5から11,190トークンになった（`target/bench/proximity-best/replay.md`）。dev を除く test 9課題×3回でも到達率は95.2%のままだった。固定した呼び出しでは再検索や読む範囲の変更を測れない。実エージェントでの再測定は API の利用残高不足で中断し、失敗した呼び出しは成績に含めていない。

通常の `nest eval --config` ではプロジェクトが選択中の評価データを使う。`nest optimize` で `measure.<名前>.data` を指定した場合に限り、その評価に指定のデータを使うよう修正した。修正前は複数のタグを指定しても選択中のデータで採点していたため、上記の比較は修正後にやり直した。

## 12.6 キーワードの表記統一と検索拡張（2026-12-13）

[比較設定](../benches/retrieval/optimize-mldr-spelling.yaml)で MLDR 日本語の dev 200問と1万文書を測定した。索引は12.4節と同条件。表記統一は6規則、検索拡張は5つの置換規則と希少な5語、節を使い、原文を含めて最大4検索、原文の重み1、文書単位の RRF の定数1とした。規則の作成には dev の語彙を参照した。

| 設定 | nDCG@10 | Recall@10 | MRR@10 |
| --- | ---: | ---: | ---: |
| 基準 | 0.67684 | 0.730 | 0.65985 |
| 表記統一のみ | 0.67618 | 0.730 | 0.65901 |
| 検索拡張のみ | 0.68825 | 0.745 | 0.66976 |
| 表記統一と検索拡張 | 0.68725 | 0.745 | 0.66851 |

試行000と001は同一設定。全5試行で異なるビルドは2件。検索拡張だけの変更では同じ索引を再利用した。今回の表記統一で上位10文書の回収率は変わらず、検索拡張のみの設定が最良だった。12.5節の追加検索（0.68760）との差は小さい。未知の質問での改善は未確認のため、既定値は維持する。記録は `target/bench/expand-dev-215155/spelling-dev.json` にある。

## 12.7 検索失敗から抽出した辞書の検証（2026-12-13）

[失敗例からの辞書抽出](optimization.md#dev-で見つからなかった根拠から辞書を作る)を、MLDR 日本語と OpenLibrary の dev レポートで実行した。抽出元はどちらもキーワード検索。Ollama の `qwen3:4b` では照合を通る規則が残らなかった。次にローカルの `gemma4:31b-it-qat` を使った。表記統一の候補はなく、以下は検索拡張の検証になる。test からは候補を抽出していない。

### 文書 MCP

MLDR dev の200問のうち、上位100件にも正解が入らない40問から12問を抽出に使った。残った候補は `反ナチス運動 => 反ナチ派` の1組。12.5節の追加検索（希少な5語と節、原文を含めて最大4検索、原文の重み1、RRF の定数1）にこの規則だけを加えた。dev では1問が上位100件に入り、nDCG@100 は0.70012から0.70124へ上昇した。nDCG@10 は両方とも0.68760だった。

test 200問では辞書の左辺に一致した質問が0件だった。`nest eval` の nDCG@10 は両方とも0.67374、MRR@10 は0.65120、Recall@10 は0.745、文脈への回収率は0.705。`tools/jmteb` から jmteb-rust 0.1.0 を使い、1万文書を各設定で構築し直して採点した。両設定とも拒否された質問は0件。200問の質問別スコアは全件一致し、上記の順位指標3つは `nest eval` とも一致した。採点記録は `target/bench/miss-eval/jmteb/{ref,treatment}` にある。

### コード MCP

pinpoint-bench の v9 で OpenLibrary を単独で調べた3回の記録から、12.5節と同じ11検索と修正前の10範囲を使った。候補3組のうち、一般的な検索結果の処理を特定の関数 `read_facets` に置換する規則を外した。`search service output` と `search results service output` から `solr_result` への2規則を固定した。OpenLibrary の検索実装に依存するため、他のプロジェクトの共通辞書には採用しない。

| dev の検索設定 | 11検索の nDCG@10 | 文脈での根拠回収率 | 再生での修正箇所到達率 |
| --- | ---: | ---: | ---: |
| キーワード検索 | 0.08868 | 3.64% | 63.6% |
| 複数クエリ検索で一致する規則なし | 0.06003 | 2.73% | 63.6% |
| 複数クエリ検索に2規則を適用 | 0.07978 | 2.73% | 63.6% |

複数クエリ検索は `strategy: synonyms`、最大4検索、原文の重み2、RRF の定数10。辞書だけの差を見るため、同じ設定で検索文に存在しない語を指定した対照も測った。11検索中5件が規則に一致した。同じ検索方式の中では順位が上がったが、元のキーワード検索を超えなかった。11件は1課題内の検索であり、独立した11課題ではない。

### 固定した呼び出しでの比較

pinpoint-bench の `core:smoke` 10課題を各3回、ツール構成ごとに基準と候補で再生した。以下は OpenLibrary を除いた test 9課題の結果。到達率は各実行でツールが返した修正箇所の割合を平均した。トークン数は課題ごとに3回のツール出力消費量を平均してから中央値を取り、整数に丸めた。

| ツール構成 | 辞書に一致した検索 | 到達率（基準 → 候補） | トークン数（基準 → 候補） |
| --- | ---: | ---: | ---: |
| Knowledge-Nest 単独 | 0 / 86 | 95.24% → 95.24% | 11,952 → 12,073 |
| file-search 併用 | 0 / 68 | 95.24% → 95.24% | 11,639 → 11,764 |

全10課題でも両構成の到達率は92.1%のままで、ツール実行の失敗は0件。検索方式も変わるので、トークン数の変化を辞書単独の効果とは解釈できない。エージェントが検索結果を見て行動を変える効果や、最終回答が修正箇所を当てた割合は再測定していない。

今回の規則はどちらの test にも適用機会がなかった。既定設定は変えない。次回は dev 内で抽出用と確認用の質問を分け、抽出に使わなかった質問でも繰り返し現れる語を優先する。記録は `target/bench/miss-eval` の `gemma.log`、`*-reviewed.yaml`、`dev-*.json`、`code-*.json`、`{ref,treatment}.json`、`{base,control,candidate}/replay.md` にある。

## 12.8 コーパス全体からの辞書抽出と選定（2026-12-13）

[全件抽出と規則選定](optimization.md#コーパス全体から規則を抽出しdev-で選ぶ)を使った。文書とコードのコーパスは別々に走査し、dev に現れる規則を最大10件ずつ比較した。主指標は nDCG@10。基準に比べて文脈への根拠回収率が下がる規則も除外する。抽出件数は双方向の置換を2件として数えた。test の質問は抽出や候補の順番決めに使っていない。

### MLDR 日本語と jmteb-rust

dev の1万文書から4,993規則を抽出した。dev 200問で一致した23規則を質問数の多い順、同数なら抽出順に並べた。既定の上限である10件を試し、1件を採用した。残り13件は未評価。検索は12.5節と同じ希少な5語と節の組み合わせを基準にした。

| dev 200問 | nDCG@10 | MRR@10 | Recall@10 | 文脈への根拠回収率 |
| --- | ---: | ---: | ---: | ---: |
| 基準 | 0.68760 | 0.66893 | 74.5% | 72.5% |
| 10規則を一括適用 | 0.68825 | 0.66976 | 74.5% | 72.5% |
| 選定後の1規則 | 0.69010 | 0.67226 | 74.5% | 72.5% |

`ジェントリ => ジェントリー` で正解文書が3位から1位に上がった。逆に `A-10 => A10` は別の質問で1位から2位に下げたため不採用とした。選定後に順位が改善したのは1問で、同じ dev を選定にも使っている。

test 200問に対して、10件中いずれかの規則の左辺が含まれる質問は3問、採用した規則では0問。基準、10件一括、選定後のいずれも `nest eval` で nDCG@10 は0.67374、MRR@10 は0.65120、Recall@10 は74.5%、文脈への回収率は70.5%だった。10件一括と選定後については `tools/jmteb` から jmteb-rust でそれぞれ1万文書を再構築して採点した。拒否された質問は両方とも0件で、12.7節の基準と200問すべての質問別スコアが一致した。未知の質問での改善は確認できなかった。

### OpenLibrary と pinpoint-bench

OpenLibrary の1,317文書から2,357規則を抽出した。dev の11検索に一致した4規則は `search results => search_results`、`work_search => worksearch`、`fulltext => full-text`、`fulltext search => fulltext_search`。1件ずつ追加しても4件を一緒に使っても、修正前の10範囲に対する nDCG@10 は0.08868、文脈への根拠回収率は3.64%だった。採用は0件。

12.7節の基準と同じ v9 記録を、4規則を有効にして再生した。チャンク単位の RRF、原文の重み2、定数10、最大4検索とした。表の到達率は Knowledge-Nest 単独で各課題3回の平均。

| 対象 | 一致した検索 | 基準 | 4規則を一括適用 |
| --- | ---: | ---: | ---: |
| dev 1課題 | 8 / 11 | 63.64% | 63.64% |
| test 9課題 | 0 / 86 | 95.24% | 95.24% |
| 全10課題 | 8 / 97 | 92.1% | 92.1% |

file-search 併用でも test の68検索のうち適用は0件で、到達率は95.24%のままだった。両構成を合わせて `knowledge_search` は174回、失敗は0件。ツールの呼び出しは固定されているため、最終回答の正確さは測っていない。

記録は `target/bench/corpus-eval` にある。選定結果は `mldr2.json` と `code2.json`、比較した候補は `*-matched.yaml`、採用した追加規則は `mldr2-best.yaml`、再生結果は `raw/replay.md`、文書の採点結果は `jmteb/{mldr-raw,mldr-best}`。採用が0件の場合は基準の構成を維持する。比較元の記録は12.7節の `target/bench/miss-eval` にある。

## 12.9 文書検索で候補を増やす効果と並べ替えの効果を分けて測る（2026-12-13）

**既定の検索設定を維持する。** 融合で nDCG@10 は0.00296上がったが、差の95%区間は −0.00020〜+0.00778 で、改善を確認できなかった。文書の冒頭を使った並べ替えでは3方式とも順位の得点が下がった。

| 検索方法 | nDCG@10 | Recall@10 | Recall@100 | p95 | 得点が改善／悪化／不変の問数 | nDCG@10 の差の95%区間 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| キーワード | 0.67684 | 73.0% | 80.0% | 830 ms | 基準 | — |
| ベクトル | 0.35248 | 43.0% | 62.0% | 40 ms | 9／90／101 | −0.38772〜−0.26297 |
| 融合 | 0.67980 | 73.5% | 81.5% | 867 ms | 4／3／193 | −0.00020〜+0.00778 |
| キーワードを並べ替え | 0.39691 | 58.5% | 80.0% | 1,143 ms | 11／91／98 | −0.33891〜−0.22211 |
| ベクトルを並べ替え | 0.31417 | 41.5% | 62.0% | 393 ms | 15／30／155 | −0.06764〜−0.01060 |
| 融合を並べ替え | 0.37049 | 54.5% | 81.5% | 1,174 ms | 11／96／93 | −0.36911〜−0.25091 |

表の右2列は、上の3行ではキーワード単独との差、下の3行ではそれぞれ同じ候補を並べ替える前との差を示す。

**候補の数による違い。** キーワードで返った文書は0〜92件、中央値68件。0件の1問も分母に含めた。融合で正解が上位100件に入った質問は160問から163問に増えた（差の95%区間は0〜+3.5ポイント）。各問でキーワードが返した文書数までにそろえると、融合は161問（同0〜+1.5ポイント）。増えた3問のうち2問の正解は86位と93位で、上位20件の並べ替えでは届かない。

**次の判断。** 例えば平泉についての2問目では、正解の岩手県の文書が1位から14位に下がった。冒頭は県の概要で、検索に一致した箇所と異なる可能性がある。次に切り分けるなら、キーワードの候補とモデルを固定し、冒頭と実際に一致した箇所を同じ文字数で比べる。今回の結果だけでは、入力箇所とモデルのどちらが順位を下げたかは分からない。

### 比較した条件

[調査の第6節](rag-optimization-survey.md#6-次の対応を決めるための比較案)に沿い、12.4節の MLDR 日本語 dev 200問、1万文書、各問に正解1文書を使った。今回の仮の採用条件は、キーワード単独と比べて nDCG@10 が0.01以上上がり、差の95%区間の下限が0を超え、検索時間の95パーセンタイル（p95）の増加が1秒以内に収まること。推論はローカルで行った。

- キーワードは800字、重なり100字の Lindera 索引で原文を1回検索し、長い質問には `long_query: trim` を使う。最大100件から同じ文書を最初の1件にまとめる。12.5節の追加検索は含まない。
- ベクトルは12.3節の Ruri Q8_0 で文書の冒頭180字を埋め込んだものを使う。各質問を改めて埋め込み、内積の上位100文書を取る。全文のベクトル索引への効果は分からない。
- 融合は両方の結果を文書単位で合わせて上位100文書を取る。12.3節で選んだ設定を固定し、1位から数えてキーワードの `1 / (1 + 順位)` とベクトルの `0.25 / (1 + 順位)` を足す。見つからなかった側は0点とする。
- 並べ替えには各方式の上位20文書を使う。同じ文書にはどの方式でも冒頭180字を渡し、質問との組を最大256トークンに切って Cross-Encoder で採点する。同点なら元の順を保ち、21位以降は動かさない。

質問ごとに同じ組を保って1万回復元抽出し、平均差の2.5、97.5パーセンタイルを示す（乱数の種は20261213）。重みの選定にも使った dev での探索結果で、未知の質問への効果や複数の設定から選んだ影響は評価していない。

時間は準備運転後に各問を1回測った。キーワードは Node.js の CLI 起動を含み、ベクトルはローカルの Ollama への問い合わせとメモリー上の検索を含む。融合は各問の両時間と統合処理の和、並べ替え後はさらに CPU での字句分割と推論の時間を足してから p95 を求めた。索引やモデルの準備時間は含まない。常駐する MCP の応答時間は別に測る必要がある。

### 再実行するには

[比較用のスクリプト](../tools/jmteb/compare_mldr.py)をリポジトリのルートから実行する。Python 3.12、NumPy 2.5.5、PyTorch 2.15.0（CPU）、Transformers 4.57.3 を使用。12.4節の構築済みプロジェクトと Ollama の `hf.co/Targoyle/ruri-v3-310m-GGUF:Q8_0` を用意する。第2引数には `hotchpotch/japanese-reranker-cross-encoder-xsmall-v1` の版 `8547ac84ae5aee35387aad7000b379bd1b968dc6` のモデルとトークナイザーを置く。

```sh
python -B tools/jmteb/test_compare_mldr.py
python -B tools/jmteb/compare_mldr.py target/bench/expand-dev-215155 target/bench/doc-compare-model target/bench/doc-run --cache target/bench/mldr-dev-113842
```

`--cache` は同じ文書順で保存した32件ごとの `ruri-lead180-*.npy` に使う。省くと1万文書を埋め込み直す。第3引数の下に候補と時間を `candidates.jsonl`、各問の採点結果を `scored.jsonl`、集計を `summary.json` として保存する。今回の記録は順に `target/bench/doc-candidates.jsonl`、`target/bench/doc-scored.jsonl`、`target/bench/doc-summary.json`。

## 12.10 並べ替えに渡す文章を冒頭から検索箇所に変える（2026-12-13）

**同じモデルでも、検索箇所を渡すと冒頭を渡したときの得点低下はほぼ解消した。** 一方、元のキーワード順位を上回る効果は確認できなかった。既定の設定を維持する。

| 入力 | nDCG@10 | 正解が1位の問数 | 正解が上位10件の問数 | 採点時間の p95 |
| --- | ---: | ---: | ---: | ---: |
| 並べ替え前 | 0.67684 | 125 | 146 | — |
| 文書の冒頭 | 0.39691 | 53 | 117 | 343 ms |
| 検索箇所 | 0.67289 | 121 | 147 | 331 ms |

検索箇所を使うと、冒頭と比べて nDCG@10 は **+0.27597**（差の95%区間 +0.21866〜+0.33443）。200問のうち改善93問、悪化15問、不変92問だった。並べ替え前と比べると **−0.00395**（−0.03554〜+0.02794）で、改善20問、悪化20問、不変160問。区間は12.9節と同じく質問ごとに組を保って1万回復元抽出した。

冒頭を使って得点が下がった91問に限ると、検索箇所に変えて87問で得点が上がり、80問で元の得点以上に戻った。例えば平泉についての2問目では、岩手県の文書が1位から14位に下がり、観光業についての箇所を渡すと1位に戻った。この91問は以前の結果で選んだため、全体への効果は200問で判断する。

### どこを変えたか

12.9節のキーワード検索を再実行し、全200問で索引、設定、候補の順序が一致することを確認した。上位20文書までの計3,969件で、各文書が最初に返った範囲を原文と照合した。同じ Cross-Encoder と最大256トークンの設定で採点し、冒頭を使った順位は全問で前回と一致した。

各文書の冒頭180字と、検索で返った範囲内で質問と共通する連続2文字の種類が最も多い180字を比べた。同点なら最初の箇所を使う。範囲が180字未満の6件は前後から補い、両条件で文字数をそろえた。正解情報は選択に使っていない。3,969件のうち3,945件で開始位置が変わった。

各問で採点の順を交互に入れ替え、字句分割と推論を各1回測った。検索箇所を選ぶ時間の p95 は別途5.3 ms。表は検索やファイルの読み込みを含まない。今回分かるのは、このモデルと dev での入力箇所の効果まで。別のモデルによる差を測るなら、今回の検索箇所を固定して比べる。

### 再実行と記録

12.9節の環境と採点記録を使う。再実行先は今回の記録と分けている。

```sh
python -B tools/jmteb/compare_mldr.py target/bench/expand-dev-215155 target/bench/doc-compare-model target/bench/input-run --compare-inputs target/bench/doc-scored.jsonl
```

今回の記録は `target/bench/` の `doc-hits.jsonl`（検索範囲）、`doc-inputs.jsonl`（開始位置と両条件の採点）、`doc-input-summary.json`（集計）にある。

## 12.11 検索箇所を固定して並べ替えモデルを比べる（2026-12-13）

**small の平均点が最も高かったが、既定の検索設定を維持する。** 並べ替え前に対する nDCG@10 の差は +0.00860。12.9節の仮の目安である +0.01 に届かず、差の95%区間も0を含む。small の採点時間は xsmall の約2倍だった。

| 方法 | nDCG@10 | 正解が1位の問数 | 正解が上位10件の問数 | 採点時間の中央値 | 採点時間の p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| キーワード検索のまま | 0.67684 | 125 | 146 | — | — |
| xsmall | 0.67289 | 121 | 147 | 226 ms | 325 ms |
| small | 0.68544 | 123 | 150 | 440 ms | 632 ms |

| 比較 | nDCG@10 の差 | 差の95%区間 | 改善／悪化／不変の問数 |
| --- | ---: | ---: | ---: |
| small と xsmall の差 | +0.01255 | −0.00381〜+0.02950 | 17／9／174 |
| small と並べ替え前の差 | +0.00860 | −0.01861〜+0.03620 | 22／17／161 |
| xsmall と並べ替え前の差 | −0.00395 | −0.03554〜+0.02794 | 20／20／160 |

small で新たに正解が1位になったのは12問、1位から下がったのは14問だった。上位10件に正解が入る質問は差し引き4問増えた。次に確かめるなら、今回の条件を固定し、未使用の質問で上位10件への回収と1位の維持を別々に測る。

### 比較条件と再実行

12.10節の MLDR 日本語 dev 200問で、キーワード検索の上位20文書までの計3,969件を使った。保存した候補の順序と検索範囲を照合し、保存した開始位置から同じ180字を両モデルに渡した。候補0件の1問も分母に含めた。xsmall の順位は全問で前回と一致した。差の95%区間は12.9節と同じく、質問ごとに組を保って1万回復元抽出した。

前回の `hotchpotch/japanese-reranker-cross-encoder-xsmall-v1`（6層）と、同じ系列の `hotchpotch/japanese-reranker-cross-encoder-small-v1`（12層、版 `d7462bce0b065e0624028b412693dec055d719a0`）を使用。両者のトークナイザーのファイルは一致した。最大256トークン、CPU 6スレッドで準備運転後、各問で先に採点するモデルを交互に替えた。時間は各問1回の字句分割と推論で、常駐 MCP の応答時間は含まない。

12.9節の環境で、small のモデルとトークナイザーを `target/bench/doc-small-model` に置く。最後の引数には `doc-scored.jsonl`、`doc-hits.jsonl`、`doc-inputs.jsonl` を含む前回の記録先を指定する。

```sh
python -B tools/jmteb/compare_mldr.py target/bench/expand-dev-215155 target/bench/doc-compare-model target/bench/model-run --compare-models target/bench/doc-small-model target/bench
```

今回の質問別の入力ハッシュ、採点と時間は `target/bench/doc-models.jsonl`、集計は `target/bench/doc-model-summary.json` にある。例では再実行先を `model-run` に分けた。

## 12.12 P0 の失敗分析と P1 の効果測定（2026-12-13）

**文書では元順位を半分残す方法を候補に残す。コードでは既定の表示を維持する。** [調査レポート第6節](rag-optimization-survey.md#6-次の対応を決めるための比較案)に沿って、追加検索を基準に文書の順位と回収の差を測り、コードは固定した呼び出しで実際に渡った行を調べた。

### 文書 MCP

jmteb-rust から取り込んだ MLDR 日本語の dev・test 各200問、各1万文書。12.5節の複数クエリ検索の上位20文書を12.11節の small で再採点した。`match_window: true` で質問と共通する文字2文字組の種類数が最大の本文180字を渡す。`original_percent` を p として、元順位とモデル順位（1始まり）を `p/(1+元順位) + (100-p)/(1+モデル順位)` で融合する。同点は元順位を優先し、21位以降は動かさない。

| MLDR dev | 追加検索 | モデルのみ | 元順位25% | 元順位50% | 元順位75% |
| --- | ---: | ---: | ---: | ---: | ---: |
| nDCG@10 | 0.68760 | 0.68921 | 0.69609 | **0.70265** | 0.69523 |

dev の50%は20問改善・11問悪化。差の95%区間は −0.00294〜+0.03481。別に12.9節の冒頭180字の Ruri 候補と追加検索を融合した12条件の最高値は0.68861（ベクトル重み0.25、定数1）。MLDR 全文のベクトル索引は未測定。全文のチャンクとの融合は JaGovFaqs の構築済み索引で測った。

| test・nDCG@10 | 比較元 | P1 | 差と95%区間 | 改善／悪化／不変 |
| --- | ---: | ---: | --- | --- |
| MLDR・追加検索 → 元順位50% | 0.67374 | **0.69192** | +0.01818（+0.00370〜+0.03501） | 16／7／177 |
| JaGovFaqs・キーワード＋Ruri → 追加検索＋Ruri | 0.74968 | **0.75425** | +0.00457（+0.00066〜+0.00856） | 134／103／1,811 |

- MLDR は1位が121→126問（新規7、降格2）。上位10件は149問、11〜100位は17問、圏外は34問のまま。文脈への回収は70.5%→73.5%。保存済み採点の比較と実装後の `nest eval` で50%の nDCG@10 が一致した。
- MLDR の検索時間は初回の並行実行で p95 が1,148 ms。基準・候補の順で改めて測ると中央値93→536 ms、p95 は295→922 ms（+627 ms）。再測定では test の改善幅と遅延が暫定条件に収まった。dev の区間は0を含むため、一般向けの既定設定は変更しない。
- JaGovFaqs は22,794文書・23,482チャンク、2,048問。12.5節と同じ Ruri 重み2・定数10でキーワード側だけを差し替えた。Recall@10 は88.72%→88.96%。p95 は過去の57 ms に対し今回168 ms。ほかの処理と並行したため時間は参考値。公式 dev がなく、test での追加探索は行わない。
- 区間は同じ質問の差を文書グループごとに1万回復元抽出したもの。複数の条件を確認した既知の test による回帰比較であり、公表モデルを上回ったとは判断できない。両タスクとも内部目標には未達。

### コード MCP

OpenLibrary dev 1課題・11検索の[13条件](../benches/retrieval/optimize-code-context.yaml)でファイルの nDCG@10 は0.4992→0.7601。正解範囲の引用回収は基準4/110、定義検索＋識別子近接度で同じ4,000字なら5/110、8,000字なら7/110。前後3行・8行の追加は改善せず、予算を増やした効果は区別する。

コード MCP の `knowledge.search` は独自の表示を使う。`context.assemble.focus_code: true` で、検索範囲内の識別子完全一致を加点して所属定義を選び、最も一致した行と、それを補う別の質問語を含む行を優先する。1箇所あたり最大2行を維持した。[設定例](../benches/retrieval/pinpoint-focused.yaml)には定義重み2、RRF 定数10、上位50件の識別子近接度（120字、重み15）も含む。

| pinpoint-bench v9 固定再生・単独利用 | 修正箇所到達率 | 出力トークン中央値 |
| --- | ---: | ---: |
| 現行版 | 92.1% | 10,987 |
| 定義検索＋近接度（12.5節） | 92.1% | 11,190 |
| 定義検索＋近接度＋行選択 | 92.1% | 11,255.5 |

10課題×3回。現行版の延べ192箇所のうち、正解ファイル未到達0、範囲未到達33、提示されたが保存済み回答に含まれない箇所33、提示され回答にも含まれた箇所126。dev 1課題では未到達24・回答漏れ12、test 9課題では未到達9・回答漏れ21。件数は各箇所を合算し、到達率は各試行の割合を平均する。複数リポジトリの独立した dev は保存済みの呼び出しに含まれていない。test を調整には使わない。

新旧で段階が変わった箇所は0件。最初に到達したツールは search が17→14、read が139→142、grep は3件のままだった。固定再生のため再検索や最終回答の変化は測れない。外部の有料モデルは呼んでいない。次の候補は `knowledge.read` での範囲指定の改善と、複数ファイルにまたがる候補の提示方法。ファイル自体の未到達が少ない現状では、逆参照索引の優先度を上げる根拠は弱い。

### 再実行と診断

- 文書では[元順位の探索](../benches/retrieval/optimize-document-blend.yaml)と[複数クエリとベクトルの融合](../benches/retrieval/optimize-multi-hybrid.yaml)を別の指示ファイルにした。前者はローカルの TEI 互換サーバー、後者は Ruri のモデルと索引を使う。`nest optimize` は dev のあるプロジェクトで実行する。
- [候補収集](../tools/jmteb/collect_multi.py)は12.5節の検索設定を使う。[比較](../tools/jmteb/compare_stages.py)は各問の正解順位・失敗段階・1位の出入りとグループ別の比較区間を出す。下の `tuned.yaml` は対象プロジェクトの評価データを指すものを使う。[ローカル評価](../tools/jmteb/eval_rerank.py)は12.11節の small を一時的にループバックで起動する。
- コードでは `--diagnose` がファイル・修正範囲・最初に到達した記録・保存済み回答との一致を JSONL に出す。上限内の保存済みログを対象とし、公式の予算制限や提出範囲の切り詰めを再適用しない。正式な到達率は `replay.md` を参照する。[比較](../tools/compare_pinpoint.py)は課題・試行・ファイル・修正箇所を照合し、dev と test を分ける。

```sh
python -B tools/jmteb/collect_multi.py PROJECT/MultiLongDocRetrieval-dev.jsonl PROJECT/tuned.yaml multi.jsonl --small SMALL
python -B tools/jmteb/compare_stages.py multi.jsonl --vectors target/bench/doc-candidates.jsonl
python -B tools/jmteb/eval_rerank.py TEST_PROJECT TEST_PROJECT/tuned.yaml SMALL --split test > after.json
python -B tools/jmteb/compare_stages.py before.json --after after.json
cargo run --release --example pinpoint -- core:smoke BASE --replay target/bench/pinpoint-v9
cargo run --release --example pinpoint -- core:smoke FOCUS --replay target/bench/pinpoint-v9 --config benches/retrieval/pinpoint-focused.yaml
cargo run --release --example pinpoint -- core:smoke --diagnose BASE/knowledge-nest/transcripts.jsonl > base.jsonl
cargo run --release --example pinpoint -- core:smoke --diagnose FOCUS/knowledge-nest/transcripts.jsonl > focus.jsonl
python -B tools/compare_pinpoint.py base.jsonl focus.jsonl
```

## 12.13 追加の検索モジュール8種類を比較する（2026-12-13）

既存のキーワード索引と定義索引を使い、[探索ファイルの書き方](optimization.md#既存の索引で追加手法を比較する)と[モジュール仕様](modules.md#queryfeedback)を更新した。評価結果から既定設定への自動反映は行わない。

### 文書 MCP の14条件

[文書用の設定](../benches/retrieval/optimize-document-fields.yaml)を MLDR 日本語 dev 200問・1万文書に対して実行した。指標は nDCG@10。追加検索は12.5節の複数クエリ、融合は経路別にスコアを0〜1に正規化して文書ごとに合算する方式である。

| 方式 | 条件数 | dev の最高値 | 選ばれた条件 |
| --- | ---: | ---: | --- |
| キーワード | 1 | 0.67684 | 基準 |
| 追加検索 | 1 | 0.68760 | 原文重み1、RRF 定数1 |
| BM25F | 8 | 0.68414 | k1 が1.2、b が0.3。タイトル重み0と2は同点 |
| 初回結果からの再検索 | 2 | 0.67684 | 追加語2語、上位3文書 |
| 追加検索と BM25F の融合 | 2 | **0.69255** | 追加検索1、BM25F 0.25。BM25F は k1 が1.2、b が0.75、タイトル重み2 |

dev で選んだ融合を test 200問で確認すると、追加検索単独の0.67374から0.67144に低下した。改善2問、悪化3問、不変195問。差の95%区間は −0.00748〜+0.00136。上位10件への回収も149問から147問に減った。MLDR のファイル名は連番で、題名そのものが本文に入る。実際の見出しが索引のタイトルに入るプロジェクトではタイトル重みを再評価する。

[再採点を組み合わせる設定](../benches/retrieval/optimize-fields-rerank.yaml)も確認した。12.12節と同じ small・元順位50%での上積みは以下の通り。

| 方式 | dev | test | test の Recall@10 |
| --- | ---: | ---: | ---: |
| 追加検索 | 0.68760 | 0.67374 | 74.5% |
| 追加検索＋再採点 | 0.70265 | 0.69192 | 74.5% |
| 追加検索＋BM25F 融合＋再採点 | **0.70735** | **0.69450** | **75.0%** |

再採点ありの2方式の差は test で +0.00258（改善3問、悪化2問、不変195問）。文書単位の対応を保った復元抽出1万回の95%区間は −0.00366〜+0.01055。上積みは未確定で、0.700まで約0.00550を残す。繰り返し参照した test での回帰比較に限る。時間は並行実行のため採否に使っていない。

### コード MCP の33条件

[コード用の設定](../benches/retrieval/optimize-code-references.yaml)は12.12節と同じ OpenLibrary dev 1課題・11検索を使う。正解ファイルの順位を基準以上に保ち、文脈の引用回収を優先した。

| 方式 | 文字予算 | ファイル nDCG@10 | 引用回収 |
| --- | ---: | ---: | ---: |
| キーワード | 4,000 | 0.4992 | 4/110 |
| 定義と識別子近接度（12.12節） | 8,000 | 0.7601 | 7/110 |
| 定義・識別子近接度＋呼び出し重み0.25 | 4,000 | 0.7875 | 5/110 |
| 同じ構成で予算を拡大 | 8,000 | 0.7875 | **8/110** |
| 定義とキーワードの動的融合、文書数別の予算 | 最大4,000 | **0.9545** | 3/110 |

行を狭く切り出す `context.code_focus` 単独では半径2・5・10行のどれも0/110。正解の引用は6〜112行にわたり、短い範囲だけでは長い引用を回収できない。ファイル順位だけを最適化すると、修正範囲を含む候補がかえって減ることがある。

[選定した設定](../benches/retrieval/pinpoint-calls.yaml)で pinpoint-bench v9 の10課題×3回を固定再生した。単独利用の到達率は現行版と同じ **92.1%**。出力トークン中央値は10,987→11,181。修正範囲の引用回収の改善は固定再生の到達率には現れなかった。MCP のコード検索は独自に表示するため、8,000字は評価用の文脈予算である。外部の有料モデルは呼んでおらず、新たな最終回答の特定率は測定していない。

段階別の比較でも、延べ192箇所すべてで分類が変わらなかった。最初に到達したツールは search が17→14、read が139→142、grep が3→3だった。既定設定を維持する。

### 実行手順

```sh
nest optimize benches/retrieval/optimize-document-fields.yaml --project DOC_PROJECT --name modules-doc --json
nest optimize benches/retrieval/optimize-code-references.yaml --project CODE_PROJECT --name modules-calls --json
cargo run --release --example pinpoint -- core:smoke REPLAY --config benches/retrieval/pinpoint-calls.yaml --replay target/bench/pinpoint-v9
```

文書の選定結果は `DOC_PROJECT/.knowledge-nest/trials/modules-doc/eval-013.yaml`。別の test プロジェクトで評価する際は `eval-data.use` をそのプロジェクトのデータに合わせる。追加の再採点は12.12節の `eval_rerank.py` で同じ small、元順位50%に固定する。コードの段階別確認も12.12節の `--diagnose` を使う。

## 12.14 pinpoint-bench の最終回答を再測定（2026-12-13）

12.13節の[呼び出し検索を含む設定](../benches/retrieval/pinpoint-calls.yaml)を使い、v9 と同じ core:smoke 10課題を gpt-6-luna（Responses）で各方式3回解いた。上限は30呼び出し、100,000トークン（o200k_base）、600秒。全90試行で回答を提出した。OpenLibrary の先行3試行もこの数に含む。v9 は課題と条件の照合に使い、比較対象の file-search も今回解き直した。前回からの変化にはモデルの出力の揺れも含まれ、呼び出し検索だけの効果は分離できない。

**test では併用が最も高く、全体では file-search が最も高い。** 併用は両方の道具を選べる条件。ログ上、30試行すべてで Knowledge-Nest を使い、file-search も使ったのは Svelte の1試行だけだった。両方を呼び出すことの効果は確認できていない。既定設定は維持する。

| 対象 | 方式 | 最終回答の特定率 | 検索の到達率 | 平均呼び出し数 | ツール出力中央値 | API入力合計 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 全10課題 | file-search | **74.31%** | 93.43% | 13.33 | 13,760 | 3,419,231 |
| 全10課題 | Knowledge-Nest | 66.41% | 92.42% | 8.30 | 12,714 | 2,076,953 |
| 全10課題 | 併用 | 72.00% | 88.14% | 7.13 | 11,824 | 1,645,873 |
| test 9課題 | file-search | 75.83% | 93.71% | 12.26 | 12,143 | 2,468,754 |
| test 9課題 | Knowledge-Nest | 72.27% | **96.30%** | 8.11 | 12,474 | 1,783,751 |
| test 9課題 | 併用 | **80.00%** | 95.24% | 7.00 | 11,201 | 1,470,645 |

特定率（`hunk_hit_recall`）と到達率（`hunk_recall`）は各課題の3回平均を等重みで集計。出力中央値は課題ごとの平均消費トークンから計算した。test は選定に使った OpenLibrary を除く。過去にも測定した課題なので、未知のリポジトリへの一般化には追加検証が必要。

| 対象 | file-search に対する特定率の差 | 95%区間（ポイント） | 勝／分／負 |
| --- | ---: | ---: | ---: |
| 全体・単独 | −7.90ポイント | −25.81 ～ +7.75 | 3／3／4 |
| 全体・併用 | −2.31ポイント | −18.79 ～ +11.08 | 3／4／3 |
| test・単独 | −3.56ポイント | −22.08 ～ +11.22 | 3／3／3 |
| test・併用 | +4.16ポイント | −5.19 ～ +13.90 | 3／4／2 |

各課題での差を復元抽出したブートストラップ区間（1万回、seed 42）はすべて0を含む。test からさらに1課題ずつ除くと、併用の差は +0.52（Svelte を除外）～ +7.19ポイント。単独は Carbon を除くと +4.33ポイントまで変わる。下表は課題ごとの特定率。

| 課題 | file-search | Knowledge-Nest | 併用 |
| --- | ---: | ---: | ---: |
| OpenLibrary（dev） | 60.6% | 13.6% | 0.0% |
| Redis | 28.6% | 38.1% | 47.6% |
| fmt | 100% | 100% | 100% |
| Navidrome | 70.6% | 82.4% | 82.4% |
| Druid | 100% | 86.7% | 80.0% |
| Svelte | 66.7% | 100% | 100% |
| Carbon | 100% | 33.3% | 100% |
| fastlane | 50% | 50% | 50% |
| bat | 66.7% | 60% | 60% |
| Material UI | 100% | 100% | 100% |

### 失敗の内訳と次の検証

各方式の実行ログを12.12節の `--diagnose` で調べ、試行ごとの到達数と特定数が公式採点と一致することを確認した。以下は延べ箇所数で、課題ごとの平均とは重みが異なる。

| test の延べ126箇所 | 特定 | 表示したが回答から漏れた | ファイル内の範囲に未到達 | ファイル未到達 |
| --- | ---: | ---: | ---: | ---: |
| file-search | 86 | 24 | 9 | 7 |
| Knowledge-Nest | 91 | 28 | 7 | 0 |
| 併用 | 94 | 23 | 9 | 0 |

1. 単独の test で外した35箇所のうち28箇所は表示済み。Carbon は3回とも対象行を表示したが、1回は別の行範囲を、1回は該当関数名だけを提出した。次は読み取った定義に行番号を添え、提出前に候補範囲を照合する手順を dev で検証する。
2. 単独の test で範囲に届かなかった7箇所はすべて Redis。OpenLibrary では延べ66箇所中28箇所が範囲未到達、29箇所が表示後の漏れだった。修正箇所が分散する場合に、同一ファイル内の離れた候補を複数提示する効果を検証する。

### 利用量と再集計

90試行で入力7,142,057（うちキャッシュ読み取り5,822,851）、出力115,431トークン。疎通確認の入力9、出力5は別。単独と併用の全体入力は file-search 比でそれぞれ39.3%、51.9%少ない。キャッシュの割合が異なるため金額の削減率には換算していない。

[集計スクリプト](../tools/pinpoint_summary.py)は保存済みの run.json と tasks.jsonl を読み、課題、リポジトリ、モデル、予算、試行数を照合する。下記は API を呼ばない。先行分を先頭に置き、07 には OpenLibrary の残り2回を指定した。

```powershell
$folders = @('target/bench/paid-calls-dev') + @(1..10 | ForEach-Object { 'target/bench/paid-calls-{0:00}' -f $_ })
python -B tools/pinpoint_summary.py --reference target/bench/pinpoint-v9 @folders > target/bench/paid-calls-summary.json
```

## 12.15 コードの行範囲と回答への反映（2026-12-13）

[行範囲を提示する設定](../benches/retrieval/pinpoint-ranges.yaml)を Knowledge-Nest 単独で10課題×3回実行した。比較元は12.14節の単独30試行。モデルは gpt-6-luna、課題・コミット・プロンプトの版・予算は前回と同じ。新たな有料実行は30試行で全件提出、入力1,901,757（キャッシュ読み取り1,489,002）、出力33,733トークン。file-search と併用は再実行していない。

**既定設定を維持する。** test の特定率は +1.48ポイント、課題別には1勝6分2敗。課題単位の差の95%ブートストラップ区間は −5.19 ～ +10.37ポイントで、Carbon を除くと −2.50ポイントになる。前回の file-search 75.83%まで2.08ポイント残る。検索表示、読み取り時の照合、ツール説明をまとめて変えたため、個別の寄与は分からない。

| 対象 | 設定 | 特定率 | 到達率 | 平均呼び出し数 | API入力合計 |
| --- | --- | ---: | ---: | ---: | ---: |
| test 9課題 | 前回 | 72.27% | 96.30% | 8.11 | 1,783,751 |
| test 9課題 | 行範囲 | 73.75% | 93.02% | 6.74 | 1,697,103 |
| 全10課題 | 前回 | 66.41% | 92.42% | 8.30 | 2,076,953 |
| 全10課題 | 行範囲 | 68.50% | 88.71% | 6.83 | 1,901,757 |

### 変化した課題と失敗の内訳

| 課題 | 特定率の前回 → 今回 | 到達率の前回 → 今回 |
| --- | ---: | ---: |
| Carbon | 33.3% → 66.7% | 100% → 100% |
| Druid | 86.7% → 80.0% | 100% → 100% |
| bat | 60.0% → 46.7% | 100% → 80.0% |
| Redis | 38.1% → 38.1% | 66.7% → 57.1% |
| OpenLibrary（dev） | 13.6% → 21.2% | 57.6% → 50.0% |

残り5課題は両指標とも同じ。全試行について診断と公式採点の到達数・特定数が一致した。test の延べ126箇所では、表示して特定した箇所が91→89、表示したが回答から漏れた箇所が28→25、ファイル内で範囲に届かなかった箇所が7→12。到達した箇所に限ると回答への反映は91/119（76.5%）→89/114（78.1%）。課題を等重みとした特定率と実数が異なる方向に動いた。ツール失敗は1→4回。今回は grep の正規表現エラー2回と、read の参照にソース名を付けなかったエラー2回だった。

### 最適化での判定

[最適化ファイル](../benches/retrieval/optimize-code-ranges.yaml)で切り替えを検証した。OpenLibrary の延べ66箇所で、表示して回答にも含めた箇所は9→11。今回の回答で当てた14箇所のうち残り3箇所は表示を確認できず、主指標の `grounded_recall` には含めない。引用回収率は両方8/110。到達率の低下を許さない `goal.keep` により試行001を除外し、比較元の000を選んだ。選定には test を使っていない。次は表示量を抑える条件と読み取り時の照合だけを残す条件を分け、Redis と bat で複数の範囲を読み続けられるかを調べる。

保存済みの実行だけで[最適化を再現する手順](optimization.md#コード検索と最終回答を一緒に評価する)を記載した。以下の再集計もモデルを呼ばない。

```powershell
$before = @('target/bench/paid-calls-dev') + @(1..10 | ForEach-Object { 'target/bench/paid-calls-{0:00}' -f $_ })
$after = @(1..10 | ForEach-Object { 'target/bench/paid-ranges-{0:00}' -f $_ })
python -B tools/pinpoint_summary.py --reference target/bench/pinpoint-v9 @after --previous @before > target/bench/ranges-summary.json
```

新しい最終回答を測る場合は `pinpoint` の `--nest-only` で Knowledge-Nest 単独に限定できる。今回の計測は1課題ずつ `--runs 3` で行った。事前に OpenLibrary 先行分1試行の固定再生で表示を確認し、到達数は21/22のまま、ツール出力は19,721→20,774トークンだった。

## 12.16 行範囲の表示量と照合の比較（2026-12-13）

12.15節で到達率が下がった Redis、bat、OpenLibrary の各3試行を使った。保存された66回のツール呼び出しを、[表示と照合の組み合わせ](optimization.md#コード検索と最終回答を一緒に評価する)を変えて固定再生した。表はツール出力の合計（o200k_base、ツール定義を除く）。各設定で呼び出し失敗は0件。

| 検索表示 | 読み取り時の照合 | 出力トークン |
| --- | --- | ---: |
| 従来 | なし | 111,274 |
| 従来 | あり | 112,266 |
| 3か所、前後1行 | なし | 133,162 |
| 3か所、前後1行（保存ログ） | あり | 134,154 |
| 3か所、一致行のみ | あり | 120,874 |

いずれも到達率は Redis 57.1%、bat 80.0%、OpenLibrary 50.0%。照合のみの追加は992トークン（+0.9%）で、前後1行付きの候補表示は21,888トークンを追加した。照合を残して一致行だけにすると、保存ログより9.9%少なかった。

Redis では3試行とも `src/t_stream.c` の1138、1168、1277行に届かなかった。bat では最初の2試行で `src/printer.rs` の読み取りが248行以前で途切れ、次の表示範囲は296行または312行から始まり、289〜290行が抜けた。固定再生は次に読む範囲を変えられないため、表示量が探索に与える影響や最終回答の改善は未確認。次の比較候補は従来表示に照合だけを加えた設定とする。

## 12.17 JaGovFaqs の上位10件を再採点する（2026-12-13）

**比較元の追加検索＋Ruri を維持する。** 12.12節の JaGovFaqs test 2,048問で、正解が1位の質問は1,238問、2〜3位が402問、4〜10位が182問、11〜100位が139問、上位100件の圏外が87問。各問の正解は1文書なので、上位10件にある正解をすべて1位にできた場合の nDCG@10 の上限は0.88965。これは理論上の上限で、達成見込みを示す値ではない。

公式 dev がなく、既に test の結果を確認した後の探索的な比較である。元の索引・データ・採点方法・質問ID・正解文書を照合し、候補を1条件に固定した。12.11節の日本語 small モデルへ、質問と文字2文字組の重なりが多い最大180字を渡した。上位10件を元順位40%、モデル順位60%の重みで逆順位融合した（定数1）。上位10件の集合は変わらない。

| 指標 | 追加検索＋Ruri | 上位10件を再採点 |
| --- | ---: | ---: |
| nDCG@10 | 0.75425 | 0.74154 |
| MRR@10 | 0.70992 | 0.69301 |
| 正解が1位の質問 | 1,238 | 1,183 |
| Recall@10 | 88.96% | 88.96% |
| 検索時間の中央値 / p95 | 84 / 168 ms | 260 / 393 ms |

nDCG@10 の差は −0.01271（正解文書単位の対応ありブートストラップ1万回、95%区間 −0.01990 ～ −0.00545）。改善234問、悪化377問、変化なし1,437問。2〜3位から113問、4〜10位から18問が1位になった一方、1位から186問が降格した。時間は別実行のため参考値。今回のモデルと配分での結果で、ほかの再採点手法は未検証。

次は別途用意した FAQ の dev で、キーワードとベクトル検索の1位が一致した場合に維持する条件などを検証する。同じ test でしきい値を選ばない。採用時は新たな1位の件数と、もともと正しかった1位を落とした件数の両方を確認する。

### 再現手順

`PROJECT` は12.12節の FAQ プロジェクト、`BASE_CONFIG` はその検索設定、`BUILD` は比較元レポートの `data.build_id`、`SMALL` はモデルの保存先。既定のビルドがキーワード索引だけの場合も同じベクトル索引を指定する。比較には両方のレポートに `mrr@100` が必要。

```sh
python tools/jmteb/eval_rerank.py PROJECT BASE_CONFIG SMALL --build BUILD --split test --percent 40 --candidates 10 > after.json
python tools/jmteb/compare_stages.py before.json --after after.json --rank-bands
```

## 13 実装の順番

1. ケース、根拠、`EvalCases` の型と、今の評価データの読み替え（`eval.import`、`eval.split`）
2. `Searcher` と `DocumentSource` を、今のビルドの上に作る
3. `eval.run` と `eval.score`。`any`、`all`、`metric.budget` を足す
4. `eval.generate`、`eval.check`、`eval.review`（`gpt-6-luna`）
5. `eval.profile`
6. `Measure` と、最適化の `measure` と `goal`
7. 例の `JmtebMeasure` と `PinpointMeasure`
8. `eval.label` と `propose`

- **6 と 7 は、12.2節の形で、今のビルドの上に先に作る。** 索引の層ができたら、`Searcher` を替える。
- **各段で、今の評価と同じ値になることを確かめる。** 同じ評価データと同じビルドで、`evidence_recall` と `mrr` が変わらないことを試験にする。
- **生成の依頼文は、実際のモデルで試す。** 依頼文を変えたら、`gpt-6-luna` で数件を作って、写しの割合と分類の当たり方を見る。

## 14 未決事項と次に決めること

- **答えられない質問の測り方。** 検索だけでは、文脈を返さないことを測れない。点数のしきい値で測るか、答えの層で「断ったか」を測るかを、答えの層と合わせて決める。生成もそのときに足す。
- **識別力**（B8）。どの試行でも結果が同じケースの印の付け方と、評価データの見直しへの返し方。項目反応理論を使うかも決める。
- **serve の問い合わせを、サンプルとして集める方法。** 利用者の許可の取り方と、個人の情報の扱いを決める。
- **本物の質問を dev と test のどちらに入れるか。** 件数が少ないので、test に多めに残す案がある。
- **エージェントが道具を使う測り方を、自前の評価データでも行うか**（B20）。
- **関連度の段階。** JMTEB のように段階のある関連度を、自前の評価データでも使うか。
- **生成と確認のモデルを分けるか。** 今はどちらも `gpt-6-luna` である。確認を別の提供元のモデルにすると、自分に有利な偏りを減らせる。
- **CLI で Bundle を指す方法。** `eval --build` が Bundle の ID とタグをどう読むかを、索引の層の未決事項と合わせて決める。
- **ベンチマークで見つかった製品の課題**（7.5節）。1つのファイルを読めないとビルド全体が止まる（1 MiB 超、UTF-8 でない、本文がない）。`--skip-unsupported` で、これらも飛ばして件数を報告するか。コードの拡張子を `loader.code` で読む。文脈の予算に1位の根拠が入らないケースを調べる（12.1節）。
