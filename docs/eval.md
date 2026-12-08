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

## 13 実装の順番

1. ケース、根拠、`EvalCases` の型と、今の評価データの読み替え（`eval.import`、`eval.split`）
2. `Searcher` と `DocumentSource` を、今のビルドの上に作る
3. `eval.run` と `eval.score`。`any`、`all`、`metric.budget` を足す
4. `eval.generate`、`eval.check`、`eval.review`（`gpt-6-luna`）
5. `eval.profile`
6. `Measure` と、最適化の `measure` と `goal`
7. 例の `JmtebMeasure` と `PinpointMeasure`
8. `eval.label` と `propose`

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
