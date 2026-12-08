# Knowledge-Nest の索引の層

2026年12月5日

## 1 この文書について

この文書は、流れの3つ目のステージである索引（Index）の層を定める。保管、型、Snapshot、RunLog、モジュールとエンジンは [フレームワーク](framework.md) に、受け取る `Document` は [取り込みの層](extract.md) と [変換の層](transform.md) に従う。

| 範囲 | 内容 |
| --- | --- |
| 定める | 索引の型、索引の Snapshot の中身（作り方と、チャンクごとの特徴）、実体と実装のインターフェース、検索とのつなぎ（`Slot`、`SlotSet`、`Hit`）、絞り込みの写しと属性の一覧、検索の設定と Bundle、ステージの名前 |
| 定めない | 検索の各モジュールの手順（融合、並べ替え、文脈の組み立て）と、絞り込みの書き方。検索のステージで決める。各実装の中の作り方 |

- **層のインターフェースは、入るデータと出るデータだけで決める。**
- **設定ファイルの方式は変えない。** 索引は今までどおり `index` の区切りに、検索は `search` の区切りに、`use` と `with` でモジュールを並べる。

## 2 流れ

```
 Snapshot（Documents）  ← 変換の最後の出力。ステージの名前 transform が指す
 index.keyword（モジュール）  → Snapshot（Bm25Index<tokenizer>）          作り方と、チャンクごとの語の並び
 index.vector（モジュール）   → Snapshot（VectorIndex<text, model, dims, metric>）  作り方と、チャンクごとのベクトル
 index.outline（モジュール）  → Snapshot（OutlineIndex）                  作り方と、コードと Markdown のファイルごとの定義の一覧
 index.catalog（層）          → Snapshot（AttributeCatalog）              属性の一覧
 index.settings（層）         → Snapshot（SearchSettings）                設定ファイルの search
 index.bundle（層）           → Snapshot（Bundle<[索引の型, …]>）          検索に使うものの組
```

| 部品 | 作る人 | 入力 | 出力 | ステップ |
| --- | --- | --- | --- | --- |
| `index.keyword`、`index.vector` | モジュール | `Documents` | 索引の型 | モジュールごとに1つ。どれも同じ `Documents` を受け取る |
| `index.outline` | モジュール | 取り込みの `Documents`（チャンクの `Documents` の元） | `OutlineIndex` | 1つ。ファイルの全体から読む（4.3節） |
| `index.catalog` | 層 | `Documents` | `AttributeCatalog` | 1つ |
| `index.settings` | 層 | なし（設定の `search` を引数に取る） | `SearchSettings` | 1つ |
| `index.bundle` | 層 | `SearchSettings`、`AttributeCatalog`、各索引 | `Bundle` | 1つ |

- **1つのモジュールが1つのステップである。** 同じ種類の索引を複数作ってよい。例えば `tokenizer` の違う2つの `index.keyword` である。
- **索引の Snapshot は、実体ではなく中身を持つ。** Tantivy のフォルダ、hannoy のファイル、pgvector の表は、中身から作る実体である（5節）。
- **serve と eval は、Bundle を1つ受け取るだけでよい。** 検索の設定と索引がそろっている（7節）。

## 3 索引の型

| 型 | 型引数 | 一覧の項目 | 読む検索モジュール |
| --- | --- | --- | --- |
| `Bm25Index` | `tokenizer`（`lindera`、`trigram`、`word`、`code`） | 作り方、チャンクごとの語の並び | `retrieval.keyword` |
| `OutlineIndex` | なし | 作り方、コードと Markdown のファイルごとの定義の一覧 | `retrieval.outline`、`knowledge.tree`、`knowledge.grep`（[コードを扱う](code.md)） |
| `VectorIndex` | 埋め込んだもの（`text`）、`model`、`dims`、`metric` | 作り方、チャンクごとのベクトル | `retrieval.vector` |
| `AttributeCatalog` | なし | 属性の一覧のオブジェクト1件 | 属性を教える道具（`knowledge.attributes` など） |
| `SearchSettings` | なし | 検索の設定のオブジェクト1件 | 検索の層 |
| `Bundle` | 索引の型の並び | `SearchSettings`、`AttributeCatalog`、各索引（Snapshot） | serve、eval |

例：`Bm25Index<lindera>`、`VectorIndex<text, ruri-v3, 768, cosine>`、`Bundle<[Bm25Index<lindera>, VectorIndex<text, ruri-v3, 768, cosine>]>`。

- **型引数には、問い合わせとの組み合わせを決めるものだけを入れる。** `tokenizer` は問い合わせの語の分け方を、`model`、`dims`、`metric` は問い合わせの埋め込みを決める。
- **実装（`backend`）は型に入れない。** 作り方の項目に入れる（4.1節）。検索モジュールは型で索引を選ぶので、どの実装の索引でも同じモジュールで検索できる。`hannoy.search` のような実装ごとの検索モジュールは要らない。
- **`VectorIndex` の最初の型引数は、何を埋め込んだかである。** 今は `text` だけである。後で `questions`（想定質問）、`image`、`summary` を足せる（11節）。
- **`dims` は実行して初めて決まる。** 予定の型では `?` になる（[フレームワーク](framework.md) 6.1節）。

## 4 索引の Snapshot の中身

`Bm25Index` と `VectorIndex` の一覧は、最初の項目が作り方で、2つ目からがチャンクごとの特徴である。

```
Bm25Index<lindera>
  一覧: [ 作り方, 語の並び（チャンク0）, 語の並び（チャンク1）, … ]
VectorIndex<text, ruri-v3, 768, cosine>
  一覧: [ 作り方, ベクトル（チャンク0）, ベクトル（チャンク1）, … ]
```

### 4.1 作り方

索引モジュールの引数から作るオブジェクトである。

```json
{ "backend": "hannoy", "ef_construction": 100, "seed": 0, "document_prefix": "検索文書: " }
{ "backend": "tantivy", "dictionary": [["保全計画", "ホゼンケイカク"], …] }
```

- **作り方が違えば、別の Snapshot になる。** Snapshot の同一性は (型, 一覧) なので、実装や作るときの調整を変えると、別の索引になる。評価して良かった索引が、そのまま同じ作り方で使われる。
- **利用者の辞書は、中身を作り方に入れる。** 問い合わせも、同じ辞書で語に分ける。辞書のファイルの場所ではなく中身を入れるので、ファイルを書き換えると別の索引になる。
- **作り方には、ほかのオブジェクトの ID を入れない。** 保管どうしの移行では、一覧しか書き直さないためである（[フレームワーク](framework.md) 14節）。

### 4.2 チャンクごとの特徴

- **特徴は、チャンクの `Documents` の一覧と同じ順に並べる。** n 番目の特徴は、`Documents` の n 番目のチャンクのものである。
- **検索する本文は、`context`、空行、`text` の順につなげたものである。** 索引は、いつも `context` を本文の前に付け、キーワードの索引と埋め込みの両方で検索する。付けたくなければ、変換で `chunk.context` を並べなければよい。索引に引数は要らない。根拠として返すのは `text` だけである。
- **`Bm25Index` の特徴は、検索する本文を語に分けた並びである。** 語の並びを Snapshot に持つので、どの実装でも、分け直さずに実体を作れる。
- **`VectorIndex` の特徴は、検索する本文（`document_prefix` を前に付ける）の埋め込みである。** 形は、型の版で決める（今は little-endian の f32 の並び）。
- **ゼロのベクトルが返ったら、その文だけを1件ずつ頼み直す。** Ollama の Qwen3-Embedding は、まとめて頼むと、ときどきゼロのベクトルを返す（[コードを扱う](code.md) 8.1節）。ゼロのベクトルは向きを持たず、コサイン類似度を計れない。1件ずつ頼み直すと正しいベクトルが返るので、文ごとに3回まで頼み直し、それでもゼロなら誤りにする。例：64件の窓をまとめて頼み、17番目がゼロなら、17番目の文だけを頼み直し、返ったベクトルを17番目に置く。問い合わせの埋め込みも同じである。値が有限でないベクトルや、数の合わない返事は、頼み直さずに誤りにする。
- **チャンクごとに `Produced` を記録する。** `Produced { input: チャンクの Document, output: 特徴 }` である。チャンクが変わらなければ、前の結果を引く。
- **`backend` と実装の調整は、`ProcessId` に入れない**（[フレームワーク](framework.md) 9.1節の `process_args`）。実装を替えても、語の並びとベクトルは `Produced` から引く。埋め込みは計算し直さない。`tokenizer`、辞書、`model`、`document_prefix` は `ProcessId` に入る。
- **モデルの中身の識別子が取れるときは、それも `ProcessId` に入れる。** 例えば Ollama の digest である。同じ名前のまま中身の変わったモデルで、古いベクトルを引かないためである。
- **検索する本文がないチャンクも、空の特徴を持つ。** 番号をそろえるためである。

### 4.3 定義の一覧

`OutlineIndex` の一覧も、最初の項目が作り方で、2つ目からがファイルごとの定義の一覧である。番号の基準は、チャンクではなくファイルである。

```
OutlineIndex
  一覧: [ 作り方, 定義の一覧（ファイル0）, 定義の一覧（ファイル1）, … ]
```

```rust
pub struct Outline {
    pub source: String,
    pub path: String,
    pub language: String,     // rust、python、markdown など
    pub lines: u32,           // ファイルの行の数
    pub definitions: Vec<Definition>,
}

pub struct Definition {
    pub name: String,         // check
    pub kind: String,         // function、method、class、struct、enum、interface、trait、impl、module、heading
    pub label: String,        // fn check(&self) -> bool、## Setup。最初の行、120字まで
    pub lines: [u32; 2],      // 1から数える。終わりの行を含む。直前のコメントを含む
    pub parent: Option<u32>,  // 囲む定義の、この一覧での位置
}
```

- **入力は、取り込んだ Document である。** チャンクではなく、ファイルの全体から読む。チャンクの `Documents` の元になった、取り込みの `Documents` のうち、`format` が `code` で、Tree-sitter で読める言語の文書と、`format` が `markdown` の文書を読む。読めない言語のコードと、ほかの文書は、一覧に入らない。
- **Markdown は、見出しを `heading` の定義にする。** 範囲は、見出しの行から、同じかより上の段の次の見出しの前の行までである。囲む見出しを `parent` にする。読むのは、変換の `chunk.structure` と同じ pulldown-cmark で、コードの囲みの中の `#` は見出しにしない。
- **作り方は、Tree-sitter と各言語の文法の版、pulldown-cmark の版である。** 定義の決め方は、変換の `chunk.code.tree_sitter` と共通である（[変換の層](transform.md) 7.7節）。
- **ファイルごとに `Produced` を記録する。** `Produced { input: 取り込んだ Document, output: 定義の一覧 }` である。ファイルが変わらなければ、前の結果を引く。
- **定義は、ファイルの中の位置の順に並べる。** 囲む定義は、囲まれる定義より前に来る。

### 4.4 番号

```rust
pub struct Slot(pub u32);          // チャンクの Documents の一覧での位置
pub struct SlotSet(/* ビットマップ */);
pub struct Hit { pub slot: Slot, pub score: f32 }
```

- **`Slot` は、索引と検索の層のデータオブジェクトである。** 保管の層は知らない。
- **絞り込みの結果は `SlotSet` で、キーワード検索とベクトル検索の両方に渡す。** 検索の結果は `Hit` で、融合も番号どうしで行う。
- **実装の中では、別の番号を使ってよい。** 文書が途中に増えると `Slot` はずれるので、差分で更新する実装（5.1節）は、チャンクのオブジェクトから自分の番号を引く対応表を持つ。`Slot` に直すのは、読み手が結果を返すときである。

## 5 実体と実装

### 5.1 実体

- **実体は記録しない。** 置き場所は、Snapshot の ID と実装の名前で決まる。例えば `.knowledge-nest/indexes/20.hannoy/` や、DB の中の決まった名前の表である。Snapshot にも RunLog にも入れない。
- **なければ作る。** 索引のステージで作っておくので、serve はすぐに開ける。別のマシンでは、共有の DB から中身を読んで、手元で作る。埋め込みは計算し直さない。
- **作り直しても、同じものができなければならない。** HNSW のように乱数を使う実装は、作り方の `seed` で固定する。決まった結果を出せない実装は、今は入れない（13節）。
- **差分で更新できる。** 実装の `build` に、前の索引の Snapshot を渡す。実装は、前の実体を写して、チャンクのオブジェクトどうしの差分だけを足し引きしてよい。今の `hannoy.index` の差分の更新を引き継ぐ。
- **同時に作っても壊れない。** ファイルの実体は、一時的な置き場に作ってから名前を付け替える。DB の実体は、決まった名前で作り、ほかのプロセスが先に作っていれば、それを使う。ロックは使わない。
- **名前から辿れない実体は、片付けで消す。** 名前（`index`、`release`、タグ）が指す Bundle の索引の実体は残す。片付けの手順は、フレームワークの回収と合わせて決める。

### 5.2 実装のインターフェース

```rust
pub trait KeywordBackend: Send + Sync {
    fn name(&self) -> &str;
    fn build(&self, index: &Snapshot, previous: Option<&Snapshot>, cx: &IndexContext) -> IndexResult<()>;
    fn open(&self, index: &Snapshot, cx: &IndexContext) -> IndexResult<Box<dyn KeywordReader>>;
    fn remove(&self, index: &Snapshot, cx: &IndexContext) -> IndexResult<()>;
}
pub trait KeywordReader: Send + Sync {
    fn search(&self, terms: &[String], k: usize, within: Option<&SlotSet>) -> IndexResult<Vec<Hit>>;
}
// VectorBackend と VectorReader も同じ形である。VectorReader::search は、問い合わせのベクトルと、
// 検索のときの調整（ef_search など）を受け取る。
// FilterBackend と FilterReader は、絞り込みの写しを作り、Filter を SlotSet に変える（6節）。
```

- **実装は、作り方の `backend` の名前で選ぶ。** 実装は登録しておき、扱えない型なら `IndexError::Unsupported` を返す。受け取れる型は宣言させない。エンジンが Snapshot を渡せば、実装は型を見て判断できる。
- **`IndexContext` からは、ObjectStore と SnapshotStore を読める。** 実体の置き場所（フォルダか DB）も、ここから受け取る。
- **読み手は、番号と点数（`Hit`）だけを返す。** 本文は、チャンクの `Documents` から引く（7.3節）。
- **`within` の扱いは、実装の中に閉じる。** hannoy は、集合が小さいときに総当たりに切り替える。pgvector は `WHERE` で絞る。呼ぶ側には同じに見える。

| 型 | 今の実装 | 後で足す実装 |
| --- | --- | --- |
| `Bm25Index` | `tantivy` | `pg_search` |
| `VectorIndex` | `exact`、`hannoy` | `pgvector` |
| 絞り込みの写し | Tantivy の FAST フィールド | PostgreSQL の jsonb |

## 6 絞り込みと属性の一覧

- **絞り込みの意味は、`Filter` が1か所で決める。** 書き方は、検索のステージで決める。候補は、MongoDB に似た形（`$eq`、`$in`、`$gte`、`$prefix` など）である。
- **絞り込みは、型にしない。** チャンクの `Documents` の `attributes`、`path`、`source` から、実装（`FilterBackend`）が写しを作る。写しは実体と同じく、記録せず、なければ作る。置き場所はチャンクの `Documents` の Snapshot で決まる。
- **キーワード索引のないビルドでも、絞り込める。** 写しは索引とは別に作るためである。
- **属性の一覧は、`index.catalog` が `AttributeCatalog` に集める。** エージェントが、どのキーで絞れるかを知るためである。

| 一覧に入るもの | 内容 |
| --- | --- |
| キーごと | 型ごとの件数、属性を持つ文書の数、多い値の上位20件と件数、数値と日付の最小と最大 |
| フォルダ | 上から2階層までのフォルダと、それぞれの文書の数 |

## 7 検索の設定と Bundle

### 7.1 SearchSettings

- **設定ファイルの `search` の区切りを、そのままオブジェクトにする。** 検索のモジュールと引数の並びである。`top_k`、重み、`ef_search`、`fusion.rrf`、`context.assemble` の引数など、検索のときの調整はすべてここに入る。
- **検索モジュールは、索引を ID ではなく型で指す。** 例えば `tokenizer: trigram` の `retrieval.keyword` は `Bm25Index<trigram>` を、`model: ruri-v3` の `retrieval.vector` は `VectorIndex<text, ruri-v3, _, _>` を読む。オブジェクトに ID を入れないためである。
- **`index.settings` は、入力のないステップである。** 外の世界は読まないので、`StepKey` を持ち、検索の設定が同じなら再利用する。

### 7.2 Bundle

```
Bundle<[Bm25Index<lindera>, VectorIndex<text, ruri-v3, 768, cosine>]>
  一覧: [ SearchSettings, AttributeCatalog, Bm25Index<lindera>, VectorIndex<…> ]
```

- **Bundle は、一覧の項目がほかの Snapshot である Snapshot である**（[フレームワーク](framework.md) 6.3節）。検索に使うものの組を表す。
- **serve と eval は、Bundle を1つ受け取る。** serve は、設定ファイルの `search` を読まない。リリースした検索の仕方は、設定ファイルを書き換えても変わらない。評価のレポートに Bundle の ID を残せば、何で測ったかを再現できる。
- **`index.bundle` は、組が正しいかを確かめる。**
  - 検索の設定の各検索モジュールに、型の合う索引がちょうど1つあること。なければ `TYPE_MISMATCH` で止める。
  - 索引がどれも同じチャンクの `Documents` から作られていること。RunLog のステップの入力でたどって確かめる。番号の意味をそろえるためである。
  - `OutlineIndex` は、そのチャンクの `Documents` の元になった取り込みの `Documents` から作られていること。`OutlineIndex` は1つまでである。
- **Bundle に入れないもの。** チャンクの `Documents` と取り込みの `Documents` は、RunLog の系譜でたどる（7.3節）。Bundle は「何でできているか」を表し、「何から作ったか」は RunLog だけが持つ。実体も入れない。

### 7.3 根拠のたどり方

```
Hit { slot: 5 }
 → 索引の Snapshot を作ったステップの入力    → チャンクの Documents の5番目のチャンク
 → チャンクの origin                          → 取り込んだ Document の範囲
 → 取り込みのステージの出力の Documents から、source と path で取り込んだ Document を引く
 → 本文、行、ページ（locations）
```

- **系譜は、名前が指す Bundle の分だけは消さない。** 片付けでステップを消すと、根拠をたどれなくなるためである。

### 7.4 長い質問

- **`retrieval.keyword` は、長すぎる質問を拒む。** 重ならない語が64を超える質問と、240バイトを超える語を含む質問は、`INVALID_ARGUMENT` で止まる。`lindera` では、形態素に分けて軽い語（「する」など）を除いた後の語で数える。論文の概要（中央値445字）を質問にすると、60件中42件が拒まれた（JMTEB の `NLPJournalAbsIntroRetrieval.V2` の質問）。
- **引数 `long_query` で、拒むか縮めるかを選ぶ。**

| 値 | 動き |
| --- | --- |
| `refuse`（省いたとき） | 今と同じく拒む |
| `trim` | 語を選んで、64語に収めてから検索する |

- **`trim` は、珍しい語を残す。**
  1. 240バイトを超える語と、索引のどのチャンクにも（見出しにも本文にも）現れない語を除く。現れない語は、どのチャンクにも当たらないからである。
  2. 残りが64を超えるなら、現れるチャンクの数が少ない順に64語を残す。数が同じなら、質問の前にある語を残す。
  3. 残した語は、質問の中の順に並べる。`lindera` の隣り合う2語の句は、残した語と軽い語だけでできた句を使う。
- **64語に収まる質問は、`trim` でも動きを変えない。** 拒まれなかった質問の結果は、`refuse` と同じである。
- **4096バイトの上限は、`trim` でも変えない。** 質問が大きすぎるのは、語の数とは別の誤りだからである。
- **`long_query` を省けば、設定 ID は今と同じである。** `trim` を書くと、検索の設定が変わる。

例：概要の質問から、重ならない語が70語取れたとする。そのうち2語はどのチャンクにも現れないので除き、68語が残る。そこから、現れるチャンクの数が多い「研究」「手法」「提案」「本稿」の4語を除き、64語で検索する。句は、除いた6語を含まないものだけを使う。

## 8 ステージの名前と操作

| ステージの名前 | 型 | 指す Snapshot |
| --- | --- | --- |
| `index` | `Bundle` | 最後に索引を作ったときの Bundle |

- **`nest index` は、ステージの名前 `transform` が指す `Documents` を入力にする。** 索引、属性の一覧、検索の設定、Bundle を作り、成功したら `index` を動かす。
- **`nest build` は、走査から1つの計画で流し、`files`、`source`、`transform`、`index` をまとめて動かす。**
- **`nest release` は、名前 `release` を Bundle に動かすだけである。** 索引を作り直さない。
- **検索の設定だけを変えたときは、索引は再利用され、`SearchSettings` と `Bundle` だけが新しくなる。** 評価で `--config` に別の検索の設定を渡すと、同じ索引と新しい検索の設定で Bundle を作って評価する。良ければ、その Bundle に `release` を動かす。評価したものが、そのままリリースになる。
- **辞書を変えたときは、`build --from index` で語の並びを作り直す。** 語に分けるのは速い。新しい `Bm25Index` と Bundle ができる。
- **名前を動かす決まり**（プロジェクトの設定ファイルで流した実行だけ、`--tag` には使えない）は、ほかのステージと同じである。

## 9 例

変換の出力 `Documents` #18 に、チャンクが3件（maintenance.md の2件、filter.html の1件）ある。

| ステップ | Snapshot に入るもの | RunLog にだけ残るもの |
| --- | --- | --- |
| `index.keyword` | `Bm25Index<lindera>` #19：作り方（`tantivy`、辞書）、語の並び3件 | `Produced`：チャンク → 語の並び（3件） |
| `index.vector` | `VectorIndex<text, ruri-v3, 768, cosine>` #20：作り方（`hannoy`、`ef_construction`、`seed`）、ベクトル3件 | `Produced`：チャンク → ベクトル（3件） |
| `index.catalog` | `AttributeCatalog` #21 | — |
| `index.settings` | `SearchSettings` #22 | — |
| `index.bundle` | `Bundle` #23：[#22, #21, #19, #20] | 名前 `index` → #23 |

実体の `.knowledge-nest/indexes/19.tantivy/` と `20.hannoy/` は、Snapshot にも RunLog にも入らない。

続けて、次のように変えたときの動きである。

| 変えたもの | 作り直すもの | 新しい Snapshot |
| --- | --- | --- |
| 設定の `search` の `ef_search` | なし（索引は `Reused`） | `SearchSettings` #24、`Bundle` #25 |
| `index.vector` の `backend` を `pgvector` に | 作り方の項目と実体だけ。ベクトルは `Produced` から引く | `VectorIndex` #26、`Bundle` #27 |
| maintenance.md を書き換え、チャンクが1件変わった | そのチャンクの語の並びとベクトルだけ。実体は前の実体からの差分 | 各索引、`AttributeCatalog`、`Bundle` |

## 10 モジュール

| モジュール | 作る型 | 引数 |
| --- | --- | --- |
| `index.keyword` | `Bm25Index<tokenizer>` | `tokenizer`（既定 `lindera`）、`user_dictionary`、`short_query`、`backend`（既定 `tantivy`） |
| `index.vector` | `VectorIndex<text, model, ?, cosine>` | `model`（必須）、`document_prefix`、`backend`（`exact` か `hannoy`。既定 `exact`）、`ef_construction`（hannoy）、`seed`（hannoy） |
| `index.outline` | `OutlineIndex` | なし |

- **名前にライブラリを付けない。** 取り込みのローダーと違い、どの実装でも作る特徴（語の並び、ベクトル）は同じで、違うのは実体だけだからである。実装は `backend` で選ぶ。
- **`hannoy.index` と `hannoy.search` はなくす。** `hannoy.index` は `index.vector` の `backend: hannoy` に、`hannoy.search` は `retrieval.vector` になる。`ef_search` は `retrieval.vector` の引数になる。`nest validate` は、古い名前を新しい書き方を添えて誤りにする。
- **同じモジュールを複数並べてよい。** `tokenizer` の違う2つの `index.keyword` を並べれば、Lindera と trigram の両方を引いて融合できる。辞書にない語、型番、略語の取りこぼしが減る。
- **`metric` は、今は `cosine` だけである。**
- **`tokenizer: code` は、識別子を分けて、全体も残す。** 英数字と `_` の続きを1つの識別子とし、小文字にした全体と、`_`、`-`、大文字の始まり、文字と数字の境目で分けた部分を、同じ位置に置く。例：`getUserName` → `getusername`、`get`、`user`、`name`。`pump_check` → `pump_check`、`pump`、`check`。識別子でない日本語などの続きは、`lindera` で分ける（`user_dictionary` は読まない）。問い合わせも同じ規則で分け、識別子ごとに、全体か、部分のすべてに合うチャンクを引く。部分の1つ（`check` など）だけに合うチャンクは引かない。全体に合うチャンクは部分にも合うので点が高く、`pump_check` で探すと、全体の合う定義が上に来る。`display` で `displayName` も引ける。ソースコードのリポジトリのために使う（[コードを扱う](code.md)）。
- **`index.outline` は、取り込んだコードの定義の一覧を作る**（4.3節）。名前にライブラリを付けないが、読むのはコードの Tree-sitter と、Markdown の見出しの pulldown-cmark だけである。別の読み方（ctags など）を足すときは、作り方に読み方を入れ、同じ型を作る。

## 11 今の範囲と、これから足す索引

| 索引 | 型の例 | 今回 |
| --- | --- | --- |
| Lindera の BM25 | `Bm25Index<lindera>` | 設計して実装する |
| trigram の BM25 | `Bm25Index<trigram>` | 設計して実装する |
| テキストのベクトル | `VectorIndex<text, …>` | 設計して実装する |
| コードの識別子を分けた BM25 | `Bm25Index<code>` | 前の仕組みに入れた（[コードを扱う](code.md) 9節） |
| コードの定義の一覧 | `OutlineIndex` | 前の仕組みに入れた（[コードを扱う](code.md) 9節） |
| 学習した疎ベクトル（SPLADE、BGE-M3 の sparse） | `SparseIndex<model>` | 型の形だけ決める。チャンクごとの特徴（語と重み）を持ち、同じ番号で融合できる |
| 想定質問のベクトル | `VectorIndex<questions, …>` | 型の形だけ決める。変換の doc2query と合わせる |
| ColBERT、画像、要約の階層（RAPTOR）、語どうしのつながり（GraphRAG） | — | 未決事項に残す |

- **画像と要約の階層は、番号の基準がチャンクではない。** 図ごと、文書ごとの番号になる。融合の前にチャンクの番号に写す手順が要るので、入れるときに決める。

## 12 今の実装

- **この文書の索引は、まだ実装していない。** `nest index` と `nest build` の索引は、前の仕組み（`src/index_stage.rs`、埋め込みは `state.sqlite`、索引のフォルダはそのまま手元のファイル）で動く。
- **新しい保管での試作（`src/index.rs`）がある。** キーワード索引だけで、索引の Snapshot は説明のオブジェクトを1件持つ。この文書の形に作り直す。
- **ゼロのベクトルの頼み直し（4.2節）は、前の仕組みの埋め込み（`src/embed.rs`）に入れた。** 索引、検索、変換の埋め込みは、どれもここを通る。
- **`long_query`（7.4節）は、前の仕組みの検索に入れた。** 新しい保管の設定（`src/settings.rs`）は、今は `retrieval.keyword` の `top_k` だけを受け付ける。検索を新しい保管に移すときに `long_query` も入れる。

## 13 未決事項と次に決めること

- **決まった結果を出せない実装。** hannoy に乱数の種を渡せるか、pgvector の HNSW を並列に作ったときに同じ結果になるかを確かめる。出せない実装を入れるときは、作った実体を固めて ObjectStore に置く形と、その置き場所の記録の仕方を決める。
- **保管の大きさ。** 10万チャンクで、768次元のベクトルが約300MB、語の並びが本文とほぼ同じ大きさになる。まず今の形で測り、重ければ、ベクトルを半精度で持つか、数百件ずつまとめたオブジェクトにする。まとめると、1件ごとの使い回しが粗くなる。
- **モデルの中身の識別子が取れないとき。** OpenAI 形式の API は digest を返さない。名前だけで版が分からないモデルの扱いを、変換の未決事項と合わせて決める。
- **CLI で Bundle を指す方法。** `--build`、`--input`、`nest release` の引数を、Bundle の ID とタグでどう読むかを、変換の `--input` と合わせて決める。
- **評価と最適化を Bundle に移す。** 評価のレポートと最適化の試行を、Bundle の ID で記録する。評価の層は、検索を `Searcher` として受け取る（[評価の層](eval.md) 6.2節）。
- **実体の片付けの手順。** フレームワークの回収と合わせて決める。
- **番号の基準が違う索引の融合**（11節）。
- **Late chunking。** 文書の全体を埋め込んでから、チャンクごとに分ける。トークンごとの出力が取れるモデルが要る。
- **検索のステージ。** 絞り込みの書き方、融合、並べ替え、文脈の組み立てを決める。
