# Knowledge-Nest でコードを扱う

2026年12月6日

## 1 この文書について

この文書は、ソースコードのリポジトリを Knowledge-Nest で検索するために、各ステージに足すものと、serve がエージェントに出す道具を定める。

**使い道。** エージェントが手元に取り出せないリモートのリポジトリを、Knowledge-Nest が代わりに持ち、定期的に新しくする。エージェントは、自分が書き換えるリポジトリは手元の道具（Grep、Read など）で読み、ほかのリポジトリは Knowledge-Nest の道具で読む。そのため、Knowledge-Nest の道具だけで、全体の形を見て、名前を探し、行を読めなければならない。保管、型、Snapshot、RunLog、モジュールは [フレームワーク](framework.md) に従う。ステージごとの細部は、[取り込みの層](extract.md)、[変換の層](transform.md)、[索引の層](index.md) に書く。

| 範囲 | 内容 |
| --- | --- |
| 定める | コードのために各ステージに足すモジュールと型、リモートのリポジトリの取り込みと定期的な更新、serve の道具（`knowledge.tree`、`knowledge.grep`、コードでの `knowledge.search` と `knowledge.read`）、道具を出す条件、`nest init mcp --code` が書く設定、測り方、実装の順 |
| 定めない | 検索の層の融合と絞り込みの書き方の一般形（検索のステージで決める）。言語サーバー（LSP）のような型の解決や、呼び出し元の追跡 |

- **設定ファイルと CLI の方式は変えない。** 足すのは、モジュール、引数の値、`nest init mcp` の `--code` だけである。
- **文書の道具はそのまま残す。** コードの道具は、索引にコードの定義の一覧（`OutlineIndex`、5節）があるときだけ出す。文書だけのプロジェクトの道具と、その説明の長さは変わらない。

## 2 なぜ要るか

pinpoint-bench（[評価の層](eval.md) 7.5節）では、`nest init mcp` の設定のままの Knowledge-Nest を、エージェントの道具として測った。

| 測ったこと | 基準（`file-search`：Glob、Grep、Read） | `knowledge-nest`（v4、構文で区切ったチャンク） |
| --- | ---: | ---: |
| 正解のファイルに届いた課題 | 90% | 100% |
| 正解の hunk に届いた割合 | 90.7% | 52.0% |
| 呼び出しの内訳 | Grep 53、Read 48、Glob 14 | search 66、read 41 |

- **ファイルには届くが、直す行まで降りられない。** エージェントは正解のファイルを見つけているが、その中の直す所を読みに行かない課題が多い。
- **基準の道具でいちばん使われたのは、名前の正確な検索（Grep）である。** 次が、行を指して読むこと（Read）である。Knowledge-Nest の `knowledge.read` は行を指して読めるが、名前を正確に探す道具と、リポジトリの形を見る道具がない。
- **今のキーワード検索は、識別子に弱い。** 4つの小さなファイルで確かめた（`lindera`）。
  - `pump_check` は `pump` と `check` に分かれる。`pump_check` で探すと、どちらかの語を含む4件すべてが返り、定義のある1件が上に来るとは限らない。
  - `displayName` は1語のままである。`display` で探しても見つからない。

そこで、全体の形を見る道具、名前を正確に探す道具、識別子を分けて引く索引を足す。

## 3 ステージごとに足すもの

| ステージ | 足すもの | 作る型 | 詳細 |
| --- | --- | --- | --- |
| 取り込み | `source.git`（リモートのリポジトリ）。`loader.code`（入れた）。`source.filesystem` の `gitignore`。一般的な外のコードと生成物の除外。`loader.auto` の `unsupported: text`。読めないファイルを飛ばす | `FileEntry`（`digest` つき）、`Document`（`format: code`） | 3.1節、[取り込みの層](extract.md) 3.1節、8節 |
| 変換 | `chunk.code.tree_sitter`（入れた）。定義の決め方を `index.outline` と共通にする | `Document`（チャンク） | [変換の層](transform.md) 7.7節 |
| 索引 | `index.keyword` の `tokenizer: code`。`index.outline` | `Bm25Index<code>`、`OutlineIndex` | [索引の層](index.md) 3節、10節 |
| 検索 | `retrieval.outline`。`knowledge.search` の `path` | `Hit`（チャンクの番号） | 6節 |
| serve | `knowledge.tree`、`knowledge.grep` | — | 5節 |

- **定義の一覧は、索引のステージで作る。** 取り込んだコードの本文から、`index.outline` が Tree-sitter で定義を読み、ファイルごとの一覧にする。検索の道具が読むものなので、Bundle に入れて serve に渡す（[索引の層](index.md) 7.2節）。
- **全文の検索（grep）は、索引を作らない。** 取り込んだ Document の本文を、問い合わせのたびに走査する。読むのは `knowledge.read` と同じ、索引したときの本文である。遅ければ、実体として trigram の写しを持つ（9節）。
- **読めないファイルは、そのファイルだけを飛ばす。** 今は、1 MiB を超えるファイル、UTF-8 でないファイル、本文のないファイルが1つでもあると、`--skip-unsupported` でもビルドが止まる。リモートのリポジトリは中を前もって確かめられないので、飛ばしたファイルを RunLog の `Failed` に残し、ビルドは続ける。
- **一般的な外のコードと生成物は、走査で除く。** リポジトリにコミットされた外のライブラリの写し（`vendor/` など）、圧縮した JavaScript、ロックファイルである。索引すると、grep と検索の結果に、そのリポジトリの人が書いたコードと並んで出て、上限を埋める。
  - `node_modules` は、どの源でも走査しない。`source.filesystem` は今もそうしている（[取り込みの層](extract.md) 8節）。
  - ほかは、`nest init mcp --code` が `exclude` に書く（7節）。組み込みの既定にはしない。何を除いたかが設定に見え、利用者が消したり足したりできるためである。
  - **一覧に入れるのは、中身が依存物、キャッシュ、ビルドの出力で、その名前がリポジトリ自身のコードに使われることがまず無いものである。** 言語ごとの依存物の置き場（Python の `.venv/` と `__pycache__/`、Ruby と PHP と Go の `vendor/`、Swift の `Pods/` など）、道具のキャッシュ（`.mypy_cache/`、`.gradle/` など）、ビルドの出力（Rust と Maven の `target/`、.NET の `obj/` など）、圧縮した JavaScript、ロックファイルである。
  - **名前がリポジトリ自身のコードに使われることがあるものは、一覧に入れない。** `build/`、`dist/`、`out/`（ビルドの道具のコードを置くことがある）、`bin/`（Ruby やシェルのスクリプトを置く）、`packages/`、`lib/`（モノレポのパッケージを置く）、`deps/`、`env/`、`third_party/`、`*.pb.go` などの生成されたコードである。要らなければ、利用者が `exclude` に足す。
  - **バイナリは、一覧に書かなくても読まない。** `*.pyc`、`*.class`、`*.jar` などは、`unsupported: text` が NUL を含むファイルとして飛ばす。フォルダごと一覧で除けば、走査も速くなる。
- **10の言語でもなく、`loader.auto` も読まないテキストは、テキストとして読む。** `.proto`、`.sh`、`Dockerfile`、`Makefile` などである。今の `nest init mcp --code` の設定では、これらは黙って飛ぶ。`loader.auto` の `unsupported` に `text` を足し、どのローダーにも振られなかったファイルのうち、UTF-8 で NUL を含まないものを `loader.text` と同じく読む（[取り込みの層](extract.md) 11節）。画像やバイナリは、今の `skip` と同じく飛ばし、RunLog に `Failed` を書く。ロックファイルや `.map` もテキストとして読めるようになるので、上の `exclude` で除く。
- **Markdown は、今も `loader.auto` が書いたままの本文で読む。** 行の番号はリポジトリのファイルと合い、`chunk.structure` が見出しで分ける。足すのは、見出しを定義と同じく一覧にすることである（5.2節、[索引の層](index.md) 4.3節）。README や設計の文書は、リポジトリの地図になるためである。
- **HTML は、タグを残したまま読む。** `loader.auto` は HTML から文章だけを取り出す（`loader.html.scraper`）。リポジトリの HTML はソースなので、それではタグや属性（`class="btn"`）を grep で探せず、行の番号もファイルと合わない。`nest init mcp --code` は、`match` で HTML を指した `loader.code` を `loader.auto` の前に並べる（7節）。`format` は `code` になり、Tree-sitter の文法が無いので、`chunk.structure` がテキストとして分ける。`.vue` や `.svelte` などは `loader.auto` が読まないので、`unsupported: text` で書いたまま読む。

### 3.1 リモートのリポジトリと定期的な更新

```yaml
source:
  modules:
    - use: source.git
      with:
        repos:
          - url: https://github.com/example/api.git
          - url: git@github.com:example/web.git
            branch: release/2026-12
            id: web
          - url: https://github.com/example/lib.git
            tag: v1.4.0
            id: lib-v1.4
          - url: https://github.com/example/sdk.git
            tags: "v*"
        exclude:   # 7節の一覧から抜粋
          - "**/{.venv,venv,__pycache__,.tox}/**"
          - "**/{vendor,.bundle}/**"
          - "**/*.lock"
    - use: loader.code
    - use: loader.auto
      with:
        unsupported: text
        ocr: none
```

- **`source.git` は、リポジトリの並びを1つのモジュールで持つ。** 源の名前は、リポジトリごとの `id`（既定はリポジトリの名前、例：`api`）である。ref は `api:src/pump.rs#L4-7` のように、どのリポジトリかを含む。源を複数の走査のステップに分ける形（[取り込みの層](extract.md) 12節の未決事項）を待たずに、1つの走査で複数の源の `FileEntry` を返す。
- **どの版を持つかは、3つの形から選ぶ。** 書けるのは `branch`、`tag`、`tags` のどれか1つである。名前を `ref` にしないのは、道具の返す場所（`api:src/pump.rs#L4-7`）を ref と呼ぶためである。

  | 形 | 書き方 | 源 | 更新で変わること |
  | --- | --- | --- | --- |
  | 既定のブランチだけ | 何も書かない | `api` | 既定のブランチ（`HEAD`、ふつうは `main`）の先頭を追う |
  | 決めた版だけ | `branch: release/2026-12` か `tag: v1.4.0` | `web`、`lib-v1.4` | ブランチなら、その先頭を追う。タグは動かないので、何も読み直さない |
  | 合うタグのすべて | `tags: "v*"`（すべてなら `"*"`） | `sdk@v2.3.1`、`sdk@v2.3.0`、… | 新しいタグを源として足し、消えたタグの源を除く。ほかのタグは読み直さない |

- **すべてのタグを持つときは、タグごとに源を分ける。** 源の名前は `<id>@<タグ>` である。版の間で変わらないファイルは、blob の ID が同じなので、同じ `FileEntry` になり、ローダーと変換は前の結果を引く。ただし、索引にはタグの数だけ同じチャンクが入るので、索引は大きくなる。
- **すべてのタグを持つ源は、既定ではいちばん新しいタグだけを探す。** そうしなければ、grep と検索の結果に、同じ行がタグの数だけ並ぶ。新しさは、タグの名前を版の番号として並べて決める（`git tag --sort=-v:refname` と同じ）。ほかのタグは、`path` の前に源を書いて探す（例：`sdk@v2.1.0:src`）。`knowledge.read` は、どのタグの ref でも読める。`knowledge.tree` は、`sdk: 24 tags (v2.3.1 … v1.0.0)` のように、タグを1行に並べる。
- **同じ URL を、版を変えて何度も並べてよい。** 手元のコードが使っている版（`lib-v1.4`）と、既定のブランチ（`lib`）を、別の源として並べて読める。`id` は重なってはならず、同じ URL を2回以上並べるときは `id` が要る。
- **`exclude` は、すべてのリポジトリに効く。** 書き方は `source.filesystem` の `exclude` と同じである。リポジトリごとに分けたいときは、`repos` の各項目にも `exclude` を書け、モジュールの `exclude` に足される。`node_modules` は、書かなくても走査しない。名前が点で始まるもの（`.github/` など）は、`source.filesystem` と違って走査する。手元のフォルダの `.git` や編集の道具の置き場と違い、リポジトリにコミットされたものはそのリポジトリの中身だからである。
- **`source.git` の `exclude` では、`*` と `**` が点で始まる名前にも合う。** 今のパターンの書き方（minimatch と同じ）では、`*` と `**` は点で始まる名前に合わない。そのままでは、`**/vendor/**` が `vendor/foo/.travis.yml` を除かず、`.github/` の下に置かれた `vendor/` も除かない。`source.git` は点で始まる名前を走査するので、`exclude` を minimatch の `dot: true` と同じく照らす。`match` の書き方は変えない。
- **取り出しは、Git のコマンドに任せる。** `git` で浅く（`--depth 1`）取得し、作業ツリーは作らない。置き場所は、プロジェクトの中のキャッシュ（`.knowledge-nest/sources/<id>.git`）である。認証は、利用者の Git の設定（SSH の鍵、資格情報の保管）をそのまま使い、Knowledge-Nest はトークンを持たない。
- **変わったかどうかは、Git の blob の ID で分かる。** 走査は、取得した版のファイルの一覧を、パス、大きさ、blob の ID（`digest`）として返す。更新日時は持たない。中身が変わらないファイルは同じ `FileEntry` になり、ローダー、変換、索引のどれも前の結果を引く。
- **ローダーは、源から本文を読む。** `Source` は、`FileEntry` の中身を読む口を持つ（[取り込みの層](extract.md) 4.1節）。`source.git` は blob の ID でキャッシュから読む。`loader.code` は、源がファイルのフォルダか Git かを知らなくてよい。
- **取得した版を記録する。** リポジトリごとのコミットの ID と取得した時刻を、走査のステップの記録（RunLog の `stats`）に残す。`knowledge.tree` は、これを最初の行に見せる（5.2節）。
- **定期的な更新は、`nest build` を決まった時刻に流すことである。** OS の予定（cron、タスク スケジューラ）から流す。serve は呼び出しのたびに今のビルドを使うので、止めずに新しいビルドに替わる。索引の設定（`tokenizer` など）を変えたビルドには替わらないので、そのときは serve を起動し直す。
- **更新の前の ref も読める。** 更新でファイルが変わると、前に返した ref は古くなる。`knowledge.read` は今までどおり、その ref を持つ前のビルドから読み、古いことを添える。
- **`.gitignore` は要らない。** リポジトリに入っているファイルしか取得しないためである。`gitignore` は、手元のフォルダを読む `source.filesystem` のためのものである。

## 4 例

`src/pump.rs`（8行）を、`nest init mcp --code` の設定で流す。

```rust
pub struct Pump;

impl Pump {
    /// Checks it.
    pub fn check(&self) -> bool {
        true
    }
}
```

| ステップ | Snapshot に入るもの | RunLog にだけ残るもの |
| --- | --- | --- |
| `source.filesystem` | `FileEntry`：src/pump.rs | — |
| `loader.code` | `Document`：本文、`format: code` | `Produced`：ファイル → 文書 |
| `chunk.code.tree_sitter` | チャンク1件（8行すべて）。`context`：`src/pump.rs` | `Produced`：文書 → チャンク |
| `index.keyword`（`code`） | 語の並び：`context` の `src`、`pump`、`rs` と、本文の `pub`、`struct`、`pump`、`impl`、`checks`、`it`、`fn`、`check`、`self`、`bool`、`true` | `Produced`：チャンク → 語の並び |
| `index.outline` | 定義の一覧：`struct Pump` L1、`impl Pump` L3-8、その下に `fn check(&self) -> bool` L4-7 | `Produced`：取り込んだ文書 → 定義の一覧 |
| `index.bundle` | `Bundle`：検索の設定、属性の一覧、`Bm25Index<code>`、`OutlineIndex` | 名前 `release` などの移動 |

エージェントが道具を使うと、こう返る。

| 呼び出し | 返るもの |
| --- | --- |
| `knowledge.tree { path: "src" }` | 源の行（`docs`）、`src/ (1 file, 8 lines)`、`pump.rs (8 lines)`、`struct Pump L1`、`impl Pump L3-8`、`fn check(&self) -> bool L4-7` |
| `knowledge.grep { pattern: "fn check" }` | `docs:src/pump.rs` の `L5 [impl Pump > fn check(&self) -> bool #L4-7] pub fn check(&self) -> bool {` |
| `knowledge.search { query: "check" }` | `retrieval.outline` が `fn check` の定義を含むチャンクを上に置く |
| `knowledge.read { ref: "docs:src/pump.rs#L4-7" }` | 4〜7行目の本文。行番号つき |

- **`fn check` の範囲は、直前の doc コメントを含めて L4 から始まる。** `chunk.code.tree_sitter` の分け方（[変換の層](transform.md) 7.7節）と同じ決め方である。

## 5 serve の道具

### 5.1 共通の決まり

- **場所は ref で示す。** 形は `knowledge.search` と同じ `<源>:<パス>#L<始め>-<終わり>` で、どの道具の ref も `knowledge.read` でそのまま読める。
- **読むのは、索引したときの本文である。** 源を読みに行かず、Bundle の系譜でたどる取り込みの Document を読む（[索引の層](index.md) 7.3節）。リモートのリポジトリでも、取得した版の本文がそのまま返る。前のビルドの ref は、`knowledge.read` と同じく、前のビルドから読んで古いことを添える（3.1節）。
- **出力は、行番号つきのテキストである。** JSON にしない。エージェントが数える量（トークン）を少なくするためである。
- **`knowledge.read` は、`ref` があれば `ref` で読み、`evidence` を見ない。** モデルは、省ける引数も空の値で埋めてくることがある。pinpoint の v3 と v4 では、エージェントが `ref` と一緒に空の `evidence` を渡し、`knowledge.read` の呼び出しがすべて誤りで返っていた。
- **引数の型は、道具の schema のとおりに調べる。** 真偽値（`definitions`、`literal`、`ignore_case`）も調べる。
- **どの道具も `max_chars` を持つ。** 超えるときは途中で切り、切ったことと、絞り方（`path`、`limit`）を最後の行に書く。
- **`path` はパターンである。** 書き方は、取り込みの `match` と同じである（[取り込みの層](extract.md) 5節）。フォルダの名前だけを書いたときは、その下のすべてのファイルを指す。
- **根の書き方は、どれも受け取る。** 空、`.`、`/`、`./`、`docs:` は、すべての源か、その源の根を指す。源の名前だけ（`docs`）も、その名前のフォルダやファイルがなければ、その源の根を指す。エージェントはこれらを根のつもりで書く。v5 では、`.` と `docs` が通じずに空振りした呼び出しが8回あった（8.1節の A1）。

### 5.2 knowledge.tree

リポジトリのファイルと、ファイルごとの定義を、木の形で返す。基準の道具の Glob に当たり、加えて各ファイルの中の形を見せる。

| 引数 | 既定 | 意味 |
| --- | --- | --- |
| `path` | すべて | 見せる範囲。フォルダか、パターン（`src/**/*.rs`） |
| `depth` | 2 | フォルダを開く深さ。`path` から数える |
| `definitions` | `true` | ファイルの下に定義を並べる |
| `max_chars` | 6000 | 出力の上限 |

```
api: main at 3f2c9e1, fetched 2026-12-06 03:00 (240 files, 52,100 lines; 6 files not read)
  src/ (12 files, 3,410 lines)
    net/ (8 files, 2,900 lines)
    pump.rs (120 lines)
      struct Pump  L1
      impl Pump  L3-40
        fn check(&self) -> bool  L4-7
  README.md (40 lines)
    # api  L1-40
      ## Setup  L5-20
      ## Usage  L21-40
web: main at a81d004, fetched 2026-12-06 03:00 (1,310 files, 210,400 lines)
```

- **いちばん上は源である。** リポジトリごとに、ブランチかタグ、コミットの ID、取得した時刻を添える（3.1節）。読めずに飛ばしたファイル（画像、バイナリ、1 MiB を超えるもの）があれば、その数を添える。数は RunLog の `Failed` から数える。`exclude` で除いたファイルは数えない。木に無いファイルが、無いのか、読まなかったのかを、エージェントが分けられるようにするためである。`path` を書かなければ、源の下は `depth` まで開く。源が多いときは、上限を超えた分の源を1行ずつにする。
- **`path` の前に源を書ける。** `api:src` は、`api` の `src` の下だけを見せる。`knowledge.grep` と `knowledge.search` の `path` も同じである。
- **フォルダは、ファイルの数と行の数を添える。** `depth` より深いフォルダは、開かずに1行にする。フォルダを先に、ファイルを後に、それぞれ名前の順に並べる。
- **定義は、2段（クラスとメソッドなど）まで並べる。** それより深い定義は、数だけを添える。
- **上限を超えるときは、深い所から閉じる。** まずファイルの定義を数だけにし（`pump.rs (120 lines, 3 definitions)`）、次に深いフォルダを1行にする。木の形は最後まで保つ。閉じたことと、開き方（`path` を狭める）を最後の行に書く。
- **Markdown は、見出しを定義と同じく並べる。** 2段までで、それより深い見出しは数だけを添える。
- **ほかのコードでないファイル（HTML、設定、テキスト）は、名前と行の数だけを並べる。**

### 5.3 knowledge.grep

本文を正規表現で探し、合った行を返す。基準の道具の Grep に当たり、加えて各行を囲む定義を添える。

| 引数 | 既定 | 意味 |
| --- | --- | --- |
| `pattern` | 必須 | 正規表現（Rust の `regex` の書き方） |
| `literal` | `false` | `pattern` を文字どおりに探す |
| `ignore_case` | `false` | 大文字と小文字を区別しない |
| `path` | すべて | 探す範囲 |
| `around` | 0 | 合った行の前後に添える行の数 |
| `limit` | 50 | 返す行の数の上限 |
| `max_chars` | 8000 | 出力の上限 |

```
api:src/pump.rs
  L5  [impl Pump > fn check(&self) -> bool  #L4-7]  pub fn check(&self) -> bool {
web:lib/pump.rb
  L2  [class Pump > def check  #L2-4]  def check
2 matches in 2 files.
```

- **合った行に、それを囲む定義と、その定義の行の範囲を添える。** `OutlineIndex` から引く。エージェントは、前後を読まなくても、どの関数の中かが分かる。範囲は、いちばん内側の定義のもので、ファイルの ref と合わせて `knowledge.read { ref: "api:src/pump.rs#L4-7" }` と書けば、関数の全体を1回で読める。定義の外の行（ファイルの最上位）には、何も添えない。Markdown の行には、囲む見出しの並びと範囲を添える（例：`[## Setup > ### Docker  #L9-20]`）。
- **ファイルごとにまとめ、パスの順に並べる。** 同じ問い合わせなら、いつも同じ順で返る。
- **`around` で添えた行は、`L4-` のように番号の後に `-` を付ける。** 合った行と見分けるためである。離れた合った所の間には `--` の行を置く。
- **`around` が 0 のときは、行の頭の字下げを詰める。** 前後の行が無ければ字下げは何も伝えず、量だけを増やすためである。`around` を付けたときは、書いたままの字下げで返す。
- **長い行は、合った所の前後だけを返す。** 300字を超える行（圧縮した JavaScript など）は、合った所の前後100字にする。
- **正規表現の大きさと、探す時間に上限を置く。** 時間は検索と同じ締め切り（`Cancellation`）で止める。止めたときは、それまでに見つけた行と、止めたことを返す。

### 5.4 knowledge.search と knowledge.read

コードを持つプロジェクト（`OutlineIndex` を持つビルド）の `knowledge.search` は、本文の抜粋ではなく、当たった場所を返す（8.1節の A2、A3）。

```
knowledge.search { query: "zip escape paths with spaces", path: "fastlane" }
→
4 places for "zip escape paths with spaces" in docs:fastlane, best first.
docs:fastlane/lib/fastlane/actions/zip.rb (184 lines)
  [1] class ZipAction < Action > class Runner > def zip_command  #L34-68
        41| command << "-r" << output_path.shellescape
  [4] class ZipAction < Action > def self.run(params)  #L120-140
docs:fastlane/spec/actions_specs/zip_spec.rb (86 lines)
  [2] describe Fastlane do > describe "zip" do  #L11-26
        15| expect(result).to eq("zip -r #{output_path} #{path}")
docs:fastlane/lib/fastlane/helper/sh_helper.rb (160 lines)
  [3] module Fastlane > module Helper > def self.sh(...)  #L25-60
Read a place whole with knowledge.read and its ref, such as docs:fastlane/lib/fastlane/actions/zip.rb#L34-68.
```

- **`path` で、探すファイルを絞る。** 書き方は `knowledge.tree` と `knowledge.grep` と同じである（5.1節）。`path` に合うファイルの集まりを、検索の段に渡す。キーワードの検索は、索引の中でそのファイルのチャンクだけを探し、ベクトルの検索は、そのファイルの項目だけを比べる。上位を取ってから絞るのではないので、狭いフォルダでも件数が減らない。源で絞るときも、`path` の前に源を書く（`docs:src`）。
- **当たったチャンクを、場所にまとめる。** 場所は、チャンクの中で問い合わせの語をいちばん多く含む行（語を含む行がなければ、チャンクの最初の行）を囲むいちばん内側の定義（Markdown では見出し）とその行の範囲である。小さいファイルは1つのチャンクに幾つもの定義が入るので、最初の行で選ぶと、当たった語のない定義を返してしまう。定義の外のチャンクや、一覧のないファイルでは、チャンクの行の範囲を場所にする。同じ場所に当たったチャンクは、いちばん上のものの順位を取る。
- **場所は、ファイルごとにまとめ、ファイルは最も上の場所の順に並べる。** ファイルの行は `knowledge.grep` と同じく、源とパスである。場所には、検索の順位（`[1]`）、定義の並び、範囲を付ける。範囲は、ファイルの行と合わせて `knowledge.read` の ref になる。
- **場所ごとに、問い合わせの語を含む行を2行まで添える。** 語を多く含む行を選び、行番号を付ける。長い行は160字で切る。本文の抜粋は返さない。エージェントは、添えた行と定義の名前で、読む場所を選ぶ。
- **既定で10の場所を返す。** `limit` で1〜50にできる。場所にまとめる前に、その5倍（100まで）のチャンクを検索から取る。
- **引数は `query`、`path`、`limit` だけである。** コードのプロジェクトでは、`source_ids`、`budget_chars`、`format` を出さない。量は場所の数で決まり、源は `path` で選べる。
- **検索の設定は、プロジェクトの `search` の区切りをそのまま使う。** `context.assemble` の文脈は使わない。
- **名前の合う定義を上に置く。** `retrieval.outline`（6節）による。
- **`knowledge.read` は、今の ref と `around` で、行を指して読む。** コードのプロジェクトでは、`evidence` を定義に出さない（8.1節の A6）。
- **コードのプロジェクトの `knowledge.read` は、`refs` で ref をいくつも受け取り、1回で読む（8.1節の A4）。** 検索や grep で候補を挙げた後、確かめる段階で読む場所は、ふつう2〜5か所ある。1か所ずつ呼ぶと、そのたびにターンが増え、それまでの文脈を読み直す。
  - `ref` と `refs` は合わせて10まで受け取る。`ref` だけでも今までどおり読める。空の ref は読まない。モデルは `refs` を使うときも、`ref` を空の文字で埋めてくるからである（5.1節）。
  - 出力は、ref ごとに今の形（先頭の行と、番号付きの行）を、渡された順に空の行で区切って並べる。`around` は、どの ref にも効く。
  - `max_chars` は、すべての ref を合わせた量である。読み切れなかった ref には、続きの ref を添える（今と同じ）。量が尽きた後の ref は、読まなかったことを1行で書く。
  - 読めない ref（ファイルが無い、行が範囲の外）は、その ref の誤りを1行で書き、ほかの ref は読む。すべて読めないときだけ、呼び出しを誤りにする。
  - 定義の名前で読む ref（`pump.rs#check`）と、定義の見出しだけを読む引数は足さない。検索の場所と grep の行には定義の範囲が付いているので、その ref で定義の全体を読める。v8 で両方を足して試したが、エージェントは一度も使わず、道具の定義が増えただけだった（8.1節の B1）。

### 5.5 道具を出す条件と説明

- **`OutlineIndex` を持つ Bundle を serve するときだけ、`knowledge.tree` と `knowledge.grep` を出す。** 設定に新しい項目は足さない。索引に `index.outline` を並べたかどうかで決まる。
- **何を持っているかの一文は、`knowledge.search` の説明にだけ書く。** どの道具の説明も毎ターン読まれるので、同じ文を道具の数だけ繰り返さない（8.1節の A6）。
- **説明の最初に、どのリポジトリを持っているかを書く。** 源の名前、ブランチかタグ、取得した時刻である（例：`Code of api (main, fetched 2026-12-06 03:00) and web (main, …)`）。エージェントは、手元にないリポジトリのことを、この道具で読めばよいと分かる。手元の道具と並べて渡しても、読む先が違うので取り合わない。両方の道具で同じリポジトリを読めた pinpoint の実行では、検索と読む道具だけの v3、v4 では、エージェントは基準の道具しか呼ばなかった。`knowledge.tree` と `knowledge.grep` を足した v5 では、呼び出しの 42.6% が Knowledge-Nest の道具だった（[評価の層](eval.md) 7.5節）。
- **コードのプロジェクトでは、何を持っているかの一文を、リポジトリの見取り図にする（8.1節の A5）。** 源ごとに、ファイルの数、上のフォルダとそのファイルの数（多い順に6つまで）、多い拡張子（3つまで）を書く。源が5つより多ければ、残りは名前だけを並べる。エージェントは、`knowledge.tree` を呼ばずに、どこを探せばよいかの見当をつけ、`path` に書ける。
  - 例：`It holds the code of docs (2,140 files): src (1,200), test (600), docs (120), scripts (40), 3 more; mostly .rs (1,500), .ts (300), .md (150).`
  - 見取り図は、serve を始めたときのビルドの一覧から作る。後のビルドで変わっても、説明は変えない（道具の一覧を変えると、エージェントの文脈のキャッシュが外れる）。
- **説明には、どの道具をいつ使うかと、勧める手順を書く。** 勧める手順は、`knowledge.search` の説明に1文で書く：探す（`knowledge.search` か `knowledge.grep`）→ 要る場所をまとめて読む（`knowledge.read` の `refs`）→ 答える。
  - `knowledge.search`：初めの一手。言い回しや意味で探すとき。Issue の文から探すとき。
  - `knowledge.grep`：名前や文字列が分かっているとき。どの関数の中かも分かる。
  - `knowledge.read`：場所を読むとき。いくつもの場所を1回で読む。
  - `knowledge.tree`：フォルダの中の形が要るとき。見取り図があるので、初めの一手にはしない。v5 では、エージェントは初めに `knowledge.tree` を2〜3回呼んだが、正解のファイルに最初に届けたことは一度もなかった。
- **定義を引くだけの道具は作らない。** 名前の合う定義は `knowledge.search` が上に置き、文字どおりの名前は `knowledge.grep` で探せる。道具を増やすと、説明の分だけ毎回の量が増え、エージェントが選ぶ手間も増える。

## 6 検索：retrieval.outline

問い合わせの語と名前の合う定義を `OutlineIndex` から引き、その定義の始まる行を含むチャンクを返す。

- **合わせ方。** 問い合わせを識別子の形の語に分け、定義の名前と比べる。大文字と小文字は区別しない。名前全体が合うものを先に、`code` の分け方（[索引の層](index.md) 10節）で部分が合うものを後にする。
- **チャンクの番号に写す。** 定義のファイルのチャンクのうち、`origin` が定義の始まる行を含むものの `Slot` を返す。番号の基準が違う索引を融合する手順（[索引の層](index.md) 11節）の、最初の例である。
- **融合は `fusion.rrf` で行う。** `retrieval.keyword` の結果と、同じ番号で融合する。
- **見出しは引かない。** 引くのはコードの定義だけである。Markdown の見出しの語は、`chunk.structure` がチャンクに付けた見出しとして、キーワードの索引が引く。
- 引数は `top_k`（既定 10）である。

## 7 設定

`nest init mcp --code` は、次の設定を書く。`--code` を付けなければ、今の `nest init mcp` の設定のままである。`--source` に Git の URL（`https://…`、`git@…`、`ssh://…`）を書くと、`source.filesystem` の代わりに、そのリポジトリを持つ `source.git` を書く（3.1節）。リポジトリを足すときは、`repos` に並べる。

```yaml
source:
  modules:
    - use: source.filesystem
      with:
        path: ../repo
        exclude:
          # JavaScript, TypeScript
          - "**/{bower_components,jspm_packages}/**"
          - "**/{.next,.nuxt,.svelte-kit,.yarn,.pnpm-store}/**"
          - "**/*.{min.js,min.css,map}"
          - "**/{package-lock.json,npm-shrinkwrap.json,pnpm-lock.yaml}"
          # Python
          - "**/{.venv,venv,__pycache__,site-packages}/**"
          - "**/{.tox,.nox,.mypy_cache,.pytest_cache,.ruff_cache}/**"
          - "**/*.egg-info/**"
          # Ruby, PHP, Go
          - "**/{vendor,.bundle}/**"
          - "**/go.sum"
          # Rust, Java, Kotlin, .NET
          - "**/{target,.gradle,obj}/**"
          # Swift, Objective-C
          - "**/{Pods,Carthage,.build,DerivedData}/**"
          # Dart, Haskell
          - "**/{.dart_tool,.stack-work,dist-newstyle}/**"
          # C, C++
          - "**/{cmake-build-*,CMakeFiles}/**"
          # Terraform
          - "**/.terraform/**"
          - "**/.terraform.lock.hcl"
          # Caches, coverage, editors
          - "**/{.cache,coverage,.idea}/**"
          # Lock files
          - "**/*.lock"
        gitignore: true
    - use: loader.code
    - use: loader.code
      as: html
      with:
        match:
          - "**/*.html"
          - "**/*.htm"
    - use: loader.auto
      with:
        unsupported: text
        ocr: none
transform:
  modules:
    - use: chunk.code.tree_sitter
      with:
        max_chars: 1600
    - use: chunk.structure
      with:
        max_chars: 1600
index:
  modules:
    - use: index.keyword
      with:
        tokenizer: code
    - use: index.outline
search:
  modules:
    - use: retrieval.outline
    - use: retrieval.keyword
      with:
        top_k: 10
    - use: fusion.rrf
    - use: context.assemble
serve:
  transport: stdio
```

- **`text.normalize` と `query.normalize` を並べない。** NFKC は、コードの中の全角の文字を書き換える。コードは書いたままの文字で探す。
- **README などの文書は、`chunk.structure` が見出しで分ける。** `chunk.code.tree_sitter` は、Tree-sitter で読める言語のコードだけを分け、ほかを次に渡す。HTML も、ここで渡されてテキストとして分かれる。
- **HTML を指した `loader.code` には、`as: html` を付ける。** 同じモジュールを2つ並べるには、別の名前が要るためである。
- **HTML を指した `loader.code` を、`loader.auto` の前に並べる。** 振り分けは書いた順に照らすので、HTML は文章を取り出さず、書いたままの本文で読む（3節）。
- **`unsupported: text` にする。** リポジトリには、読めない形式のファイル（画像、バイナリ）が必ずある。それらは飛ばし、テキストのものは読む（3節）。
- **パターンは、1行が80字に収まる長さで分ける。** 長い行は YAML に書くときに折り返され、読みにくくなるためである。
- **`exclude` に、一般的な外のコードと生成物を書く。** 一覧は `source.filesystem` と `source.git` で同じである（3節）。`gitignore: true` でも、リポジトリにコミットされた `vendor/` などは除かれないので、両方を書く。言語ごとの注釈を付け、利用者が何を除いたかを読めるようにする。
- **名前が点で始まるもの（`.venv/` など）も一覧に書く。** `source.filesystem` は点で始まるものをもともと飛ばすので効かないが、`source.git` は走査するので要る（3.1節）。

## 8 測り方

- **pinpoint-bench の `core:smoke` を、同じエージェントで測る**（[評価の層](eval.md) 7.3節）。`examples/pinpoint.rs` の設定を、7節の設定に変える。
- **段階ごとに測る。** 9節の実装の順の1段目と2段目の後で、それぞれ測る。どの足したものが効いたかを分けるためである。
- **道具の内訳を見る。** 道具ごとの呼び出しの数と、`file-search+knowledge-nest` でどちらの道具が選ばれたかを、結果に残す。
- **揺れの幅を測る。** 1回ずつの実行では、v3 と v4 の差を揺れと分けられなかった。`runs` を3にするか、基準の道具を繰り返して揺れの幅を測る（[評価の層](eval.md) 8節の `repeat`）。

### 8.1 手数と量を減らすための検証

v5（[評価の層](eval.md) 7.5節）では、道具の結果は正解の行に基準と同じだけ届いたが、エージェントは基準より多くのターンを使い、モデルの入力の合計は基準の約1.5倍だった。エージェントは毎ターン、指示、課題、道具の定義、それまでの結果を読み直すので、量はおおよそ「ターン数 × その時点の文脈」で決まる。手は3つある。ターンを減らす（1回の結果で次の一手を決められるようにする）、結果を密にする（使われない行を返さない）、毎ターンの固定の量を減らす。

v5 の記録から見えたこと：

- **最初の手に `knowledge.tree` を2〜3回使う。** 正解に最初に届けたことは一度もない。根を `.` や `docs` と書いて空振りした呼び出しが8回あった。
- **正解のファイルに最初に届けたのは、10件中7件が `knowledge.search` である。** 一方で、1回の結果は約1万1千字といちばん大きい。エージェントは `budget_chars` に 5千〜1万5千を渡し、範囲を絞る代わりにファイル名をクエリに混ぜていた（`… streamTrim call t_stream.c`）。
- **確かめる段階で、`knowledge.read` を1回ずつ順に呼ぶ。** 基準のエージェントは、1ターンに平均 1.5回の道具を呼ぶが、`knowledge-nest` では 1.31回だった。
- **道具の定義は 1,289 トークンで、基準の 570 の2倍以上である。** いちばん大きいのは、`knowledge.read` の `evidence` の定義である。

試すこと。採ったものは、5節の決まりに書き直す。

| | 試すこと | 見込み | 測り方 |
| --- | --- | --- | --- |
| A1 | `knowledge.tree` と `knowledge.grep` の `path` で、`.`、`/`、源の名前だけ（`docs`）を根として読む | 空振りの呼び出しがなくなる | 再生 |
| A2 | `knowledge.search` に `path` を足す（5.4節） | クエリにファイル名を混ぜなくなり、結果が狭く小さくなる | エージェント |
| A3 | コードの `knowledge.search` は、当たった場所を木の形で返す。定義の並び、行の範囲、合った行を1〜2行、検索の順位を付け、共通のパスは1度だけ書く。本文の抜粋は返さない | 正解のファイルに届く割合を保ったまま、1回の量が数分の1になる。見当をつけることと候補を挙げることが1回で済む | 再生 |
| A4 | `knowledge.read` に、ref をいくつも渡せるようにする（`refs`、5.4節） | 確かめる段階が1ターンで済む | エージェント |
| A5 | リポジトリの見取り図（上のフォルダ、言語、大きさ）と、勧める手順（探す → まとめて読む → 出す）を、`knowledge.search` の説明に数行で書く（5.5節）。MCP の `instructions` は、pinpoint のエージェントも含め、読まない取り次ぎがあるので使わない。`knowledge.tree` は要るときだけ使う道具にする | 最初の `knowledge.tree` の1〜3ターンがなくなる。毎ターンの量は数十トークン増える | エージェント |
| A6 | 道具の定義を短くする。コードのプロジェクトでは、`knowledge.read` の `evidence` を定義から外し、説明を詰める | 毎ターンの固定の量が半分ほどになる | 定義の量を数える |
| A7 | クエリの中の識別子とファイル名を、定義の名前とパスに当てる（`retrieval.outline`、6節） | 識別子やファイル名を含むクエリで、正解が上に来る | 再生 |

- **再生で、モデルを呼ばずに道具の答えを比べる。** v5 の記録にある Knowledge-Nest の道具の呼び出しを、同じ引数で、作り直したプロジェクトの今の serve に投げ直す。新しい出力を、記録と同じく採点する（[評価の層](eval.md) 7.3節）。出力の量と、正解のファイルと行に届いたかを、呼び出しごとに比べる。同じ問いへの答えを比べるので、エージェントの次の手の変わり方は測れない。それはエージェントの実行で測る。
- **エージェントの実行では、ターン数、モデルの入力の合計、キャッシュされない入力も見る。** 正解の hunk を当てた割合が基準より下がらずに、入力の合計が減るかを目当てにする。
- **順は、再生の仕組み、A1・A6・A2・A3（再生で測る）、A4・A5、エージェントの実行（v6）である。** A7 は、A3 の再生の結果を見て決める。

**A1・A2・A3・A6 の再生の結果。** v5 の20の実行（`knowledge-nest` と `file-search+knowledge-nest` の各10件）の、Knowledge-Nest の道具の呼び出しを投げ直した（`target/bench/replay-a3`）。量は o200k_base のトークンである。

| 道具 | 呼び出し | v5 | 再生 | 誤り |
| --- | ---: | ---: | ---: | ---: |
| `knowledge.search` | 22 | 62,094 | 16,005 | 0 → 0 |
| `knowledge.tree` | 36 | 35,804 | 61,049 | 0 → 0 |
| `knowledge.grep` | 54 | 59,565 | 59,565 | 0 → 0 |
| `knowledge.read` | 53 | 53,929 | 53,929 | 1 → 1 |

- **A3 で、検索の量は4分の1になり、挙げるファイルは変わらなかった。** 22回のどれも、v5 の結果に並んだファイルをすべて挙げ（140のうち140）、1位のファイルも同じだった。場所にまとめた分、挙げるファイルは6つ増えた。
- **本文の抜粋をやめた分、検索だけで届いていた正解の行は減る。** `knowledge-nest` の mui の実行では、v5 のエージェントは `evidence` で読もうとして誤りになり、正解の行には検索の抜粋で届いていた。再生では抜粋がないので、正解の hunk に届いた割合は 82.5% から 77.5% になった。エージェントは場所の ref を読めばよく、それを1回で済ませるのが A4 である。
- **`knowledge.tree` が増えたのは、A1 で空振りがなくなったからである。** 根を `.` や `docs` と書いた13回は、v5 では空振りの1行（約150字）だったが、再生では木を返す。v5 のエージェントは空振りの後に `path` を書き直して呼び直していたので、実際の実行では呼び直しの1ターンが減る。再生では、その変わり方は測れない。それでも、根の木は1回で数千から2万字あり、初めの一手に木を見るのは重い。A5 で、見取り図を検索の説明に書き、木を初めの一手にしないようにする。
- **A2 は再生では測れない。** v5 の呼び出しには `path` がない。
- **A6 と A5 を合わせて、道具の定義は 1,289 トークンから 932 トークンになった（−28%）。** A5 の見取り図と勧める手順を足した後の値である（`target/bench/replay-a5`）。`file-search+knowledge-nest` では 1,859 から 1,502 になった。見取り図は1つのリポジトリで1文、40〜60 トークンである（例：redis は `docs (1,313 files): src (552), deps (497), tests (211), utils (36), 17 files at the top; mostly .json (382), .c (325), .h (227)`）。基準の 570 には、まだ届かない。
- **A7 は、まだ入れない。** 検索の1位は、どの呼び出しでも v5 と同じで、正解のファイルは上位に挙がっていた。足りないのは、挙がった場所を読んで確かめる手数のほうである。

**エージェントの実行（v6、[評価の層](eval.md) 7.5節）。** A1〜A6 を入れて、v5 と同じ条件で流した。

- **`knowledge-nest` だけのモデルの入力の合計は、1,161,151 から 651,005 になった（v5 の 56%、基準の 0.80 倍）。** 呼び出しは 113 回から 79 回に減り、正解のファイルに届くまでの量は基準の 1.82 倍から 0.67 倍になった。正解の hunk を当てた割合は 53.6% から 69.8% に上がり、基準（75.4%）との差は揺れの中である。差のほとんどは PHP の課題の1回の外れで、その課題を3回ずつ解き直すと、どの組も3回のうち2回当てた（PHP を4回の平均にすると、基準 72.9%、`knowledge-nest` 74.8%）。
- **勧めた手順どおりに動いた。** 初めの一手は、20の実行のすべてで `knowledge.search` だった。`knowledge.tree` は 25 回から 2 回になった。検索の7割が `path` で絞り、`knowledge.read` の9割が `refs` で平均3つの場所を読んだ。
- **A1〜A6 を、5節の決まりとして採る。** 個々の効き目は分けて測っていない。手順を変えたのは主に A4 と A5、1回の量を減らしたのは A3 と A6 である。
- **次に詰めること。** キャッシュされない入力（基準より1割少ないだけ）と、どの課題も複数回解いて揺れを小さくすること。当てた割合は、揺れを除くと基準と並ぶ。A7 は、ここで要るとは分からなかったので、入れない。
- **v7 で3回ずつ解くと、キャッシュされない入力も基準の 0.69 倍だった**（9節）。v6 の1割は、基準を1回だけ測った揺れによるところが大きい。残る外れは、道具が届けた行をエージェントが答えに書かないものである（PHP の課題）。

**確かめる段階を軽くする（B1）。** v7 の `knowledge-nest` は、1回あたり 1.3 回の呼び出しと約1,900トークンで正解のファイルに届き、その後に約6回、約9,600トークンを使って確かめていた。道具の出力の 55% は `knowledge.read` で、1回で平均約8,000字を返す。`refs` の428の行の範囲のうち、道具が示した定義の範囲は128で、ほかの300はエージェントが見当をつけた窓（中央値55行）だった。

| | 試すこと | 見込み | 測り方 |
| --- | --- | --- | --- |
| B1 | `knowledge.read` を定義の名前で読めるようにし（`docs:src/pump.rs#Pump.check`）、`signatures` で定義の見出しだけを読めるようにする | 見当の窓とファイルの頭を読まなくなり、`knowledge.read` の量が減る | エージェント（記録の呼び出しは行の範囲なので、再生では測れない） |

- **B1 は、使われなかった（v8、[評価の層](eval.md) 7.5節）。** 60の実行（`knowledge-nest` と両方の各30）の `knowledge.read` 164回で、名前の ref も `signatures` も一度も使われなかった。読み方は v7 と同じで、行の範囲の7割は見当の窓だった。道具の定義は 902 から 983 トークンに増えた。
  - エージェントは、検索や grep が示した行の ref から読み始める。名前で読める道具を足しても、示された ref が行の範囲である限り、名前で読む理由がない。使わせるには、場所の ref 自体を名前にするなど、示し方を変える必要がある。
  - **B1 は取り下げた。** 使われない説明と引数は、毎ターン読まれる固定の量を増やすだけである。
  - 同じ道具で回した v7 と v8 の差は大きい。`knowledge-nest` の1回あたりのモデルの入力は 58,173 から 73,289 に増え、基準は 106,128 から 99,114 に減った。3回ずつでも、組の平均は2割以上揺れる。

**全体の分析（v7 と v8 の60回ずつ）。** 道具はほぼ同じなので、2つの実行を合わせて、どこに量を使っているかを見た。エージェントのターンごとのモデルの入力は、記録（`conversations.jsonl`）にある。

| | 基準 | `knowledge-nest` |
| --- | ---: | ---: |
| 1回のモデルの入力 | 102,621 | 65,731（0.64 倍） |
| キャッシュされない入力 | 17,672 | 13,179（0.75 倍） |
| ターン（呼び出し） | 8.0（13.4） | 6.7（9.3） |
| 正解の hunk を当てた割合／届いた割合 | 68.7%／94.3% | 72.9%／95.9% |

- **揺れが大きい。** 同じ組の同じ課題で、モデルの入力は回ごとに 20〜56% ばらつく。各課題3回の実行（30回）で見分けられるのは、2〜3割より大きい差だけである。小さな改善は、出力の量を再生で測る。
- **モデルの入力は、毎ターン読み直す文脈の和である。** k ターン目に返った s トークンの結果は、残りのターンの数だけ読み直される。`knowledge-nest` の入力の内訳は、固定の部分（指示、課題、道具の定義の約3,800トークン）× ターン数が 36%（道具の定義だけで約9%）、`knowledge.read` の結果が 31%、`knowledge.search` が 18%、`knowledge.grep` が 10%、モデル自身の出力が 4% である。
- **入力の 94% は、正解のファイルに届いた後に使う。** 基準は 84% である。届いた後のターンは、どちらも約5.7で変わらない。道具が速くしたのは見つける段階で、確かめる段階はエージェントの進め方のままである。届いた後の呼び出しは、正解のファイルを読むものが 30%、名前の使われ方を grep で探すものが 20%、テストを探して読むものが 26% だった。正解の行は216行すべてコードで、テストは正解に入らない。
- **外れは、正しいファイルの中の行の外れである。** 届いたが当てなかった正解の行は、どれも、ファイルは答えに入っていて行が入っていなかった。答えは1回に平均2.4か所なので、hunk の多い課題は当てきれない。道具で直せる外れではない。
- **ターンの中で道具をいくつも呼ぶことは、今もできる。** `knowledge-nest` のターンの 77% は1回だけ呼ぶ（基準は 67%）。前の結果を見て決める呼び出しは、ターンを分けるしかない。

**返す中身のムダ。** 道具の出力の行を、正解か答えの場所から30行以内（近い）、同じファイルのそれより遠く（離れた）、正解でも答えでもないファイル（無関係）、同じ実行で前に返した行（重複）、コードの行でないもの（付帯：ファイルの行、定義の並び、一覧、注記）に分けた。1回あたりの字数である。

| | 近い | 離れた | 無関係 | 重複 | 付帯 | 計 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 基準 | 9.8k | 10.5k | 24.2k | 7.8k | 3.6k | 55.9k |
| `knowledge-nest` | 7.7k | 8.6k | 10.1k | 5.8k | 6.4k | 38.5k |

- **無関係なファイルの行は、基準の約4割になった。** 基準の無関係の多くは、広く当たった Grep の行（17k）である。迷わずに探せるようになった分が、ここに出ている。
- **重複と付帯は、確かなムダとして残る。** 合わせて約12k字で、出力の約3割である。重複の多くは、検索や grep で見た行を `knowledge.read` で読み直すものである（`knowledge.read` で 3.2k、`knowledge.grep` で 1.7k）。付帯の多くは検索の場所の見出しで、`knowledge.search` の出力の半分（4.9k）を占める。
- **離れた行と無関係な行は、すべてがムダではない。** テストや呼び出し元を読んで理解するためにも読む。`knowledge.read` の離れた行（6.8k）は、エージェントが見当をつけた広い窓から来る。B1 で、これはエージェントの選び方では減らないと分かった。
- **次は、道具の側で出力を小さくする。** 同じ呼び出しに対する出力が小さくなるので、再生で揺れなく測れる。

## 9 実装の順と未決事項

**実装の順。** 新しい仕組みの変換と索引は、まだ実装していない。`loader.code` と同じく、前の仕組み（`nest build` と `nest serve`）に入れる。

| 段 | 入れるもの | 測ること |
| --- | --- | --- |
| 1 | `index.outline`、`knowledge.tree`、`knowledge.grep`、道具を出す条件、読めないファイルを飛ばすこと、`loader.auto` の `unsupported: text`、Markdown の見出しの一覧、`nest init mcp --code`（`exclude` の一覧と HTML の `loader.code` を含む） | 形と名前の道具だけで、hunk に届く割合が基準に近づくか。pinpoint の例の `exclude` を外しても動くか |
| 2 | `tokenizer: code`、`retrieval.outline`、`knowledge.search` の `path` | 検索の側の改善が、呼び出しと量を減らすか |
| 3 | `source.git`（`branch`、`tag`、`tags`、`exclude` を含む。`exclude` は点で始まる名前にも合わせる）、すべてのタグを持つ源の探し方、`FileEntry` の `digest`、`Source` の読む口、`--source` の URL | pinpoint のリポジトリを URL で取り込み、1段目と2段目と同じ値になるか。2回目の更新で、変わったファイルだけを読むか |
| 4 | `source.filesystem` の `gitignore` | 測らない（pinpoint のリポジトリは生成物を含まない） |

- **段1を前の仕組みに入れた。** 今の `nest init mcp --code` が書く設定は、7節から、まだ無いものを除いたものである。検索は `retrieval.keyword` と `context.assemble` だけで、`source.filesystem` に `gitignore` を書かない。段1では、`index.keyword` の `tokenizer` も `lindera` だった。段2と段4で、7節の形にする。
  - **定義の一覧は、索引のフォルダの `outline.json` に置く。** 前の仕組みには Bundle が無いので、索引を作った後に、索引の文書を全文で読んで一覧を作る。前の仕組みの文書は `format` を持たないので、コードかどうかは拡張子で決める。一覧は毎回すべて作り直す（Tree-sitter は速いので、ファイルごとの再利用は新しい仕組みで入れる）。
  - **道具を出すかは、serve を始めたときのビルドで決める。** そのビルドに `outline.json` があれば、`knowledge.tree` と `knowledge.grep` を出す。後のビルドに一覧が無ければ、2つの道具は、`index.outline` を足すようにという誤りを返す。
  - **木と grep は、ビルドごとに1回だけ索引の文書を読み、覚えておく。** 新しいビルドに替わったら読み直す。
  - **読めなかったファイルの数は、ビルドの `skipped` から数える。** RunLog の `Failed` に当たる。
- **段1を測った（v5、[評価の層](eval.md) 7.5節）。** pinpoint の例は、`exclude` を外し、`nest init mcp --code` の設定のままで、10件すべてを作れた。エージェントは4つの道具をすべて使う。`knowledge-nest` だけで正解の hunk を当てた割合は 53.6% で、基準の 66.9% にはまだ届かない（差は揺れの中）。両方を渡すと 72.2% だった。道具の出力の形を採点に教えると、`knowledge-nest` だけで正解の hunk の 82.5% に届き、基準の 84.8% に並んだ。届いても当てられない分と、正解のファイルに届くまでの量（基準の 1.82 倍）が、段2で詰めることである。
- **段2の `tokenizer: code` を前の仕組みに入れた。** `nest init mcp --code` は `index.keyword` に `tokenizer: code` を書く。`knowledge.search` の `path` は 8.1節の A2 で入れた。`retrieval.outline` は、要ると分かるまで入れない（8.1節の A7）。
  - **部分は、識別子と同じ位置に置く。** 索引の語の並びでは、部分に印（`+`）を付け、Tantivy の語の分け方が前の語と同じ位置に置く。コードの索引は、この分け方の名前を索引の形に持つので、索引を開くときは、作ったときの `tokenizer` で開く。
  - **v6 の検索の呼び出しを投げ直すと、正解のファイルが上に来た**（`target/bench/replay-code`）。50回のうち、正解のファイルの順位が上がったのが8回、下がったのが3回で、正解のファイルの順位の逆数の平均は 0.471 から 0.532 になった。PHP の課題の `setUnitNoOverflow` を含む検索では、正解のファイルが7位から2位、4位から1位になった。届いた hunk は変わらない（v6 の実行は、もともと正解のファイルのすべてに届いていた）。
  - **段2を測った（v7、[評価の層](eval.md) 7.5節）。** どの組も各課題を3回ずつ解いた。`knowledge-nest` だけで、正解の hunk を当てた割合は 70.5% で基準の 70.2% と並び、1課題の量は基準の 0.69 倍、正解のファイルに届くまでの量は 0.38 倍、キャッシュされない入力は 0.69 倍だった。`tokenizer: code` だけの効き目は、エージェントの実行では揺れと分けられない。
- **前の仕組みの `source.git` は、作業ツリーを作ってもよい。** 前の仕組みの取り込みはフォルダを走査するので、浅く取り出した作業ツリーをキャッシュに置いて走査する形で入れてよい。新しい仕組みに移すときに、作業ツリーを作らない形（3.1節）にする。

**未決事項。**

- **全文の検索を速くするか。** まず、取り込んだ本文を毎回走査して時間を測る。10万ファイルの規模で遅ければ、trigram の写しで候補を絞る（Zoekt の方式）。写しは実体として持ち、型にしない。
- **文書だけのプロジェクトにも木の道具を出すか。** `index.outline` は Markdown の見出しも読むので、文書の設定に並べれば `knowledge.tree` と `knowledge.grep` が出る。`nest init mcp` の文書の設定に並べるかは、文書の評価で測って決める。
- **呼び出し元と参照。** Tree-sitter の tags の問い合わせで、呼び出しの場所も一覧にできる。定義だけで足りないことが測って分かってから足す。
- **リポジトリが多いときの grep の速さ。** 数十のリポジトリで数 GB の本文になると、毎回の走査では遅い。`path` で源を絞れば速いが、絞らない問い合わせのために、trigram の写しが要るかを測って決める。
- **更新を serve に任せるか。** 今は OS の予定から `nest build` を流す。serve が自分で決まった間隔で取得とビルドをする引数（例：`refresh`）を足すかは、使ってみて決める。
- **すべてのタグを持つときの索引の大きさ。** 同じチャンクがタグの数だけ索引に入る。大きさが困るほどなら、同じ本文のチャンクを1つにまとめ、どのタグにあるかを添える形を考える。
- **除外の一覧で足りないとき。** 印の無い場所に置かれた外のコードは、`exclude` の一覧では除けない。困ることが多ければ、リポジトリの `.gitattributes` の `linguist-vendored` と `linguist-generated` や、生成されたファイルの先頭の印（`Code generated ... DO NOT EDIT.`、`@generated`）を読むかを考える。
- **Git でない源。** GitHub や GitLab の API で、取り出さずに読む源。Git のコマンドで足りないと分かってから考える。
- **Tree-sitter で読む言語を足すか。** 足すと、`chunk.code.tree_sitter` と `index.outline` の両方で読めるようになる（[変換の層](transform.md) 9節）。
