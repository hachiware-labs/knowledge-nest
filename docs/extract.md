# Knowledge-Nest の取り込みの層

2026年12月5日

## 1 この文書について

この文書は、流れの最初のステージである取り込み（Extract）の層を定める。保管、型、Snapshot、RunLog、モジュールとエンジンは [フレームワーク](framework.md) に従う。次のステージは [変換の層](transform.md) である。

| 範囲 | 内容 |
| --- | --- |
| 定める | 層のインターフェース（`Source`、`select`、`Loader`、`collect`、`attributes`）、受け渡すデータ（`FileEntry`、`Document`）、ローダーの振り分けの規則、文書の属性、モジュールの名前の付け方、モジュールとライブラリの一覧、ステージの名前と取り込みの状況 |
| 定めない | 個々のモジュールが、どう読むか |

- **層のインターフェースは、入るデータと出るデータだけで決める。** ファイルの開き方、形式の判定、OCR の手順などは、各モジュールの設計で決める。
- **設定ファイルの方式は変えない。** 取り込みは今までどおり `source` の区切りに `use` と `with` でモジュールを並べる。変わるのはモジュールの名前（7節）と、その後ろの仕組みである。

## 2 流れ

```
 Source（モジュール）       → Snapshot（FileEntry[]）
 select（層）              → Snapshot（FileEntry[]）  ローダーごとに1つ
 Loader（モジュール）       → Snapshot（ローダーの型[]）  例：Document[]、Figure[]
 collect（層）             → Snapshot（型[]）  型ごとに1つ
 attributes（層）          → Snapshot（Document[]）  利用者の属性を付け、属性をそろえる
```

| 部品 | 作る人 | 入力 | 出力 | ステップ |
| --- | --- | --- | --- | --- |
| `Source` | モジュール | なし（引数で場所を指す） | `FileEntry[]` | 源ごとに1つ。外から読むので `StepKey` を持たない |
| `select` | 層 | `FileEntry[]` | `FileEntry[]` | ローダーごとに1つ |
| `Loader` | モジュール | `FileEntry[]` | ローダーの型の項目の一覧 | ローダーごとに1つ |
| `collect` | 層 | 同じ型のローダーの Snapshot | その型の一覧 | 型ごとに1つ |
| `attributes` | 層 | `Document[]` | `Document[]` | 1つ |

`select`、`collect`、`attributes` は層の共通の部分で、モジュールではない。差し替えるのは `Source` と `Loader` である。

## 3 受け渡すデータ

### 3.1 FileEntry

```rust
pub struct FileEntry {
    pub source: String,             // どの源か
    pub path: String,               // 源の中の場所
    pub size: u64,
    pub modified: Option<Millis>,   // 更新日時。源が持たなければ無し
    pub digest: Option<String>,     // 中身の ID。源が持てば入れる（Git の blob の ID など）
}
```

- **`Source` は、大きさと更新日時か中身の ID を読むだけである。** 中身は読まない。
- **原本は保管しない。** ObjectStore に入るのは `FileEntry` だけである。中身は、ローダーが元の場所から読む（4.1節）。
- **変わったかどうかは、`FileEntry` のオブジェクトで分かる。** 値のどれかが変われば、別のオブジェクトになる。ファイルを動かしても、更新日時が変わっても、読み直す。
- **中身の ID を持てる源は、更新日時を入れない。** `source.git` は blob の ID を `digest` に入れ、`modified` は無しにする。取得し直すたびに変わる時刻を入れると、中身が同じファイルまで読み直すためである（[コードを扱う](code.md) 3.1節）。`source.filesystem` は今までどおり更新日時を入れ、`digest` は無しにする。
- **属性は `FileEntry` に入れない。** 入れると、属性を書き換えただけで全ファイルを読み直すことになる（6.2節）。

### 3.2 Document

取り込みと変換は、同じ `Document` を受け渡す。変換で分けたチャンクも `Document` である（[変換の層](transform.md) 3節）。

```rust
pub struct Document {
    pub source: String,
    pub path: String,
    pub content: Content,
    /// text の位置と、取り込んだ Document の位置の対応。取り込んだ Document は持たない
    pub origin: Option<Vec<Span>>,
    /// 索引で本文の先頭に付ける行。取り込んだ Document では空
    pub context: String,
    /// 利用者の属性。宣言のない JSON のオブジェクト（6節）
    pub attributes: Map<String, Value>,
}

pub struct Content {
    pub format: String,             // markdown、text、code
    pub text: String,
    pub locations: Option<Value>,   // ページ、行、枠など、読み取った構造。変換の出力は持たない
}
```

- **ローダーが読んだものは、項目として ObjectStore に入れる。** 文書として読むローダーは `Document` を作る。図を読むローダーは、別の型（例：`Figure`）を作ってよい。
- **項目を包む型は作らない。** 後のステージが受け取るのは `Snapshot（Document[]）` そのものである。
- **何でも入る袋（metadata）は持たない。** 読み取った構造は `locations`、元との対応は `origin`、利用者の属性は `attributes` と、意味ごとに欄を分ける。袋にすると、モジュールが好きなものを詰め、どれで絞り込めるのかが分からなくなるためである。
- **取り込んだ Document が、根拠の元である。** 検索の結果で見せる本文は、`source` と `path` で引いた取り込みの Document の本文である。

## 4 インターフェース

### 4.1 Source

```
Source: （引数） → Snapshot（FileEntry[]）
```

```
Source::read: FileEntry → バイト列
```

- 走査した結果を `FileEntry` の一覧として返す。
- **`FileEntry` の中身を読む口も持つ。** ローダーは、この口から中身を読む。ファイルのフォルダか、Git のキャッシュかを、ローダーは知らなくてよい。
- 源が複数あるときは、源ごとに1つのステップにする（12節の未決事項）。ただし `source.git` は、1つのステップで複数のリポジトリの `FileEntry` を返し、`FileEntry.source` で分ける（[コードを扱う](code.md) 3.1節）。

### 4.2 select

```
select: Snapshot（FileEntry[]）, 規則 → Snapshot（FileEntry[]）  ローダーごと
```

- 規則（5節）に従って、ファイルをローダーに振り分ける。
- **規則は `select` が持つ。** ローダーの `ProcessId` に規則を入れないので、規則を書き換えても、受け持つファイルが変わらないローダーは再利用される。

### 4.3 Loader

```
Loader: FileEntry → 0個以上の項目（型はローダーが決める）
```

- 1つのファイルから、0個以上の項目を作る。シートごと、ページごとなどに分けるかは、ローダーが決める。
- **1つのローダーが1つのステップである。** 項目ごとの処理の ID は持たない。
- 項目を作るたびに、`Produced { input: FileEntry のオブジェクト, output: 項目のオブジェクト }` を記録する。
- 読めなかったファイルは、`Failed` を記録して、項目を作らない。
- **ファイルの中にある属性は、ローダーが読んで `attributes` に入れる。** 例えば Markdown の frontmatter である（6.1節）。そろえるのは層である（6.3節）。
- **より細かく読み分けたいときは、同じインターフェースで独自のローダーを作る。** 層は変えない。

### 4.4 collect

```
collect: Snapshot（T[]）… → Snapshot（T[]）  型 T ごと
```

- 同じ型を作ったローダーの Snapshot を、1つにまとめる。
- **何も作れなかったファイルは、Snapshot に入らず、RunLog の `Failed` にだけ残る。** 後のステージは、受け取った一覧が全部読めたものだと思ってよい。未読かどうかを確かめなくてよい。

### 4.5 attributes

```
attributes: Snapshot（Document[]）, 利用者の属性の規則 → Snapshot（Document[]）
```

- 利用者が付けた属性（6.2節）を足し、属性をそろえる（6.3節）。
- **規則は、`source.filesystem` の `with.attributes` から層が取り出す。** `source.filesystem` の `ProcessId` には入れない。規則を書き換えても、走査とローダーのステップは再利用され、ファイルは読み直さない。
- 文書ごとに `Produced { input: 入力の文書, output: 出力の文書 }` を記録する。属性が変わらない文書は、前の結果を引く。

### 4.6 例

`docs/` に3つのファイルがあり、規則で `a.md` を `loader.text` に、`b.xlsx` を `loader.document.docling` に、`c.pdf` を `loader.pdf.pdf_oxide` に振る。`c.pdf` は壊れている。

| ステップ | Snapshot に入るもの | RunLog にだけ残るもの |
| --- | --- | --- |
| `source.filesystem` | `FileEntry[]`：a.md、b.xlsx、c.pdf | — |
| `select`（3つ） | `FileEntry[]`：[a.md]、[b.xlsx]、[c.pdf] | — |
| `loader.text` | `Document[]`：a.md の文書 | `Produced`：a.md → 文書 |
| `loader.document.docling` | `Document[]`：b.xlsx のシート1、シート2 | `Produced`：b.xlsx → シート1、b.xlsx → シート2 |
| `loader.pdf.pdf_oxide` | `Document[]`：空 | `Failed`：c.pdf |
| `collect`（Document） | `Document[]`：a.md、シート1、シート2 | — |
| `attributes` | `Document[]`：属性を付けた a.md、シート1、シート2 | `Produced`：文書 → 文書 |

次に `a.md` だけを書き換えて流すと、次のようになる。

- `FileEntry[]` が変わるので、`source.filesystem` は新しい Snapshot を作る。
- `loader.text` の入力が変わるので、`loader.text` を動かす。a.md の `FileEntry` は新しいオブジェクトなので、`Produced` で前の結果を引けず、読み直す。
- `loader.document.docling` の入力の `[b.xlsx]` は前と同じ Snapshot なので、`StepKey` でステップごと再利用する（`Reused`）。
- `collect` は新しい a.md の文書と、前のシート1・シート2をまとめる。
- `attributes` は、新しい a.md の文書だけに属性を付け、シート1・シート2は前の結果を引く。

## 5 振り分けの規則

同じ拡張子でも、読み方を変えたいことがある。Excel は仕様書のこともあれば、検査の結果の表のこともある。PDF も、文書として読みたいものと、図を解釈させたいものがある。そこで、拡張子ではなく、ファイルのパターンでローダーを選ぶ。

- **書いた順に上から照らし、出力の型ごとに、最初に合ったローダーが受け持つ。** 上から書いた順が、利用者の意思である。
- **ローダーの既定の規則は、書いた規則の後に、いちばん低い順位で照らす。** 書いていないファイルは、既定の規則で読む。
- **出力の型が違えば、同じファイルを別のローダーが読んでよい。** 例えば、1つの PDF から、あるローダーが `Document` を、別のローダーが `Figure` を作る。
- **規則は、今までどおりローダーの `with` の `match` に書く。** 層が `match` を取り出して `select` に渡す。`match` は、ローダーの `ProcessId` に入れない。

```yaml
source:
  modules:
    - use: source.filesystem
      with:
        path: ./docs
    - use: loader.command          # 検査の結果の表は、自前のコマンドで読む
      with:
        match: ["results/**/*.xlsx"]
        command: ["inspect-to-md", "{input}"]
    - use: loader.document.docling # それ以外の Office 文書は docling で読む
    - use: loader.auto             # 残りは各ローダーの既定の規則で読む
```

この例では、`results/` の下の `.xlsx` は `loader.command` が読み、ほかの `.xlsx` は `loader.document.docling` が既定の規則で読む。

## 6 文書の属性

文書は、宣言のない JSON のオブジェクトを属性として持つ。検索は属性で絞り込む（索引と検索のステージで決める）。属性の入口は2つある。

| 入口 | 例 | 付ける部品 |
| --- | --- | --- |
| ファイルの中 | Markdown の frontmatter | ローダー |
| 利用者が付ける | 設定に書く規則「このパターンのファイルに、この属性」 | 層の `attributes` |

- **更新日時とパスは属性にしない。** 更新日時は `FileEntry` が持ち、パスでの絞り込みは `path` で行う。

### 6.1 ファイルの中の属性

- **Markdown の frontmatter は、`loader.text` が `attributes` に読み、本文から外す。** frontmatter は属性であって本文ではない。後のステージは、本文に YAML が混ざっているかを気にしなくてよい。
- **本文の行番号は、frontmatter の分だけファイルの行番号より小さくなる。** ファイルの行番号で根拠を示す必要が出たら、`locations` に本文の始まる行を足す。
- **読めない frontmatter は、属性なしとして扱う。** YAML の誤りや、オブジェクトでない値のときは、警告を残し、frontmatter の範囲は本文から外したまま取り込む。文書の取り込みは止めない。

### 6.2 利用者が付ける属性

利用者の属性は、`source.filesystem` の `with.attributes` に、規則の並びとして書く。

```yaml
source:
  modules:
    - use: source.filesystem
      with:
        path: ./docs
        attributes:
          - match: ["manuals/**"]
            values: { department: 保全, kind: 手順書 }
          - values: { corpus: 社内規程 }      # match を省くと、すべてのファイル
    - use: loader.auto
```

- **`match` は、その源の中の場所（`FileEntry.path`）に当てる。** 書き方は、ローダーの `match` と同じである。
- **合うすべての規則の `values` を足す。** 1つのファイルに、複数の規則が当たってよい。
- **規則は属性を付けるだけで、ファイルを選ばない。** どのファイルを取り込むかは、走査（`exclude`）と振り分けの規則が決める。

### 6.3 そろえ方と優先の順

- **同じキーがぶつかったときは、利用者が付けた属性が勝つ。** 設定は、ファイルより後に書く利用者の意思である。
- **規則どうしがぶつかったときは、上に書いた規則が勝つ。** 振り分けの規則の「上から順」と合わせる。
- **そろえるのは、足し終えた後に1回だけである。** ファイルの中の属性も、利用者の属性も、同じ規則で同じ形になる。後のステージは、そろえた後の値だけを見る。

| 項目 | そろえ方 |
| --- | --- |
| 点を含むキー | 入れ子に展開する。`author.name: x` と `author: { name: x }` は同じ属性になる。展開した結果がぶつかるときは、その文書の属性をすべて捨てて警告する |
| 日付 | YAML の日付と、日付に見える文字列は、UTC の日付にそろえる |
| 長い文字列 | 1 KB を超える文字列は、保存するが、絞り込みの対象にしない |
| 上限 | 1文書の属性の JSON は 64 KB、入れ子の深さは8、パスの数は256まで（値は案）。超えたときは、その文書の属性をすべて捨てて警告する |

- **警告は、そのステップの記録（`stats`）に残す。** 文書は Snapshot に入る。

### 6.4 例

`manuals/pump.md` の frontmatter に `kind: 手引き` があり、6.2節の設定で取り込む。

| ステップ | Snapshot に入るもの | RunLog にだけ残るもの |
| --- | --- | --- |
| `source.filesystem` | `FileEntry[]`：pump.md（属性は無し） | — |
| `loader.text` → `collect` | `Document[]`：本文（frontmatter を除く）、`attributes`：`{ kind: 手引き }` | `Produced`：pump.md → 文書 |
| `attributes` | `Document[]`：`attributes`：`{ kind: 手順書, department: 保全, corpus: 社内規程 }` | `Produced`：文書 → 文書 |

`values` に `year: 2026` を足して流し直すと、`FileEntry[]` は変わらないので、走査の後のローダーは `Reused` になり、ファイルは読まない。動くのは `attributes` と、その後ろのステージだけである。チャンクの本文は変わらないので、埋め込みは前の結果を引ける。

## 7 モジュールの名前

- **名前は `<役割>.<対象>.<ライブラリ>` にする。** 例：`loader.pdf.pdf_oxide`、`loader.ocr.oar_ocr`。
- **ライブラリの名前は、そのライブラリが読むときだけ付ける。** 自前で読むもの（`loader.text`）や、外のコマンドに任せるもの（`loader.command`）には付けない。
- **1つのライブラリは1つのモジュールにする。** 同じライブラリで読める形式は、1つのモジュールがまとめて受け持つ。
- **動かすための土台は数えない。** モデルを動かす `ort` や、OCR のためにページを画像にするだけの `pdf_oxide` は、名前に入れない。
- **新しい名前だけを使う。** 古い名前 `loader.pdf`、`loader.office`、`loader.ocr` は、`nest validate` が新しい名前を添えて誤りにする。
- **ライブラリの版は、モジュールの版に含める。** ライブラリを上げたら、モジュールの版を上げる。`ProcessId` が変わり、読み直す。

## 8 モジュールの一覧

| モジュール | 型 | 既定の規則 | 規則を書いたときの使い道 |
| --- | --- | --- | --- |
| `source.filesystem` | `Source` | — | — |
| `source.git` | `Source` | — | — |
| `loader.text` | `Loader`（Document） | `.txt`、`.md`、`.markdown` | — |
| `loader.html.scraper` | `Loader`（Document） | `.html`、`.htm` | — |
| `loader.pdf.pdf_oxide` | `Loader`（Document） | `.pdf` | — |
| `loader.document.docling` | `Loader`（Document） | Office、古い Office、ODF、EPUB、RTF など | `pdf` の機能とモデルがあれば、PDF と画像も読む |
| `loader.ocr.oar_ocr` | `Loader`（Document） | 画像 | PDF：全ページを画像にして OCR する |
| `loader.ocr.lightonocr` | `Loader`（Document） | 画像 | PDF：全ページを画像にして OCR する |
| PDF 専用の高度なローダー（名前は未定） | `Loader`（Document） | — | ページごとに、文字層があれば文字層を、なければ OCR を使う |
| `loader.code` | `Loader`（Document） | `chunk.code.tree_sitter` が読める言語の拡張子（[変換の層](transform.md) 7.7節） | ほかの言語のソースコードや設定ファイル |
| `loader.command` | `Loader`（Document） | なし（`match` が必須） | — |
| `loader.auto` | — | 各ローダーの既定の規則 | — |

- `loader.text` は HTML を読まない。HTML は `loader.html.scraper` が読む。
- **`loader.code` は、ソースコードを UTF-8 のテキストとして読み、`format` を `code` にする。** 変換では、`chunk.code.tree_sitter` が構文で分ける。
- **`loader.code` は `loader.auto` に入れない。** リポジトリの生成物（`dist/` の JavaScript など）まで取り込まないためである。ソースコードを取り込むときは、`loader.code` を並べる。`match` を書かなければ、既定の規則で読む（5節）。
- **`source.git` は、リモートの Git のリポジトリを取得して走査する。** 引数は `repos`（`url`、`branch` か `tag` か `tags`、`id`、`exclude` の並び）と `exclude` である。`tags` は、合うタグごとに源（`<id>@<タグ>`）を分けて返す。点で始まる名前も走査するので、`exclude` のパターンの `*` と `**` は、点で始まる名前にも合う（minimatch の `dot: true`）。`node_modules` は、書かなくても走査しない。取得は `git` のコマンドに任せ、認証は利用者の Git の設定を使う。詳しくは [コードを扱う](code.md) 3.1節にある。
- **`source.filesystem` は、名前が点で始まるもの、`node_modules`、シンボリックリンクを走査しない。** 引数の `exclude` は、これに足して除く。
- **`source.filesystem` は、引数 `gitignore`（既定 `false`）を持つ。** `true` なら、走査する場所とその下の `.gitignore` と、`.git/info/exclude` に書かれたファイルを走査しない。書き方は Git と同じである。リポジトリのビルドの生成物や、取り込んだ外のライブラリを除くためである。`nest init mcp --code` は `true` にする（[コードを扱う](code.md) 7節）。
- PDF 専用の高度なローダーは、「細かく読み分けたいなら独自のローダーを作る」の最初の例である。図がグラフなら文章にする、といった読み方も、この位置で考える。

## 9 ライブラリの一覧

| ライブラリ | 版 | 使うモジュール |
| --- | --- | --- |
| walkdir | 2 | `source.filesystem` |
| git（コマンド） | — | `source.git`。crate ではなく、利用者の `git` を呼ぶ |
| scraper | 0.27 | `loader.html.scraper` |
| pdf_oxide | =0.3.78 | `loader.pdf.pdf_oxide`。OCR のページの画像化の土台にも使う |
| docling（docling-core） | =2.67.1 | `loader.document.docling` |
| oar-ocr | =0.10.2 | `loader.ocr.oar_ocr` |
| LightOnOCR-3-1B | — | `loader.ocr.lightonocr` |
| ort | =2.0.0-rc.13 | モデルを動かす土台 |

## 10 ステージの名前と取り込みの状況

プロジェクトの中で、どこまで取り込んだかを、ステージの名前で示す（[フレームワーク](framework.md) 8.5節）。名前は (プロジェクト, 型, 名前) で決まる。

| ステージの名前 | 型 | 指す Snapshot |
| --- | --- | --- |
| `files` | `Files` | 最後に取り込んだときの走査の結果（`Source` の出力） |
| `source` | `Documents` | 最後に取り込んだときの、取り込みの最後の出力 |

- **成功した実行だけが、名前を動かす。** 途中で止まった実行は動かさない。読めなかったファイル（`LOAD_FAILED`）や振り分けられなかったファイル（`skip` のときの `UNSUPPORTED`）は、項目ごとの失敗で、実行は成功する。そのファイルは `files` には入り、`source` には入らない。
- **プロジェクトの設定ファイルで流した実行だけが、名前を動かす。** `--config` で別の設定を試す実行は動かさない。試した結果を残したいときは `--tag` で名前をつける。`files` と `source` は予約の名前なので、`--tag` には使えない。
- **変わったファイルは、新しい走査の結果と `files` を比べて出す。** (`source`, `path`) ごとに比べる。

| 比べた結果 | 意味 |
| --- | --- |
| 追加 | 新しい走査にあり、`files` にない |
| 更新 | 両方にあり、`FileEntry` のオブジェクトが違う（大きさ、更新日時、中身の ID のどれかが違う） |
| 削除 | `files` にあり、新しい走査にない |

- **比べた結果は保管しない。** 2つの `Files` から、いつでも出せるからである。
- **`nest status` は、走査だけをして、まだ取り込んでいない変化を示す。** 走査の結果は保管せず、Snapshot も RunLog も書かない。最後の取り込みで読めなかったファイルは、変化とは別に示す。
- **`nest source` は、走査して取り込み、`files` と比べた変化を結果に添える。** 成功したら、`files` と `source` を動かす。
- **`nest build` は、走査から後のステージまで1つの計画で流し、各ステージの名前をまとめて動かす。** 変換の名前は [変換の層](transform.md) 8節にある。

例：前の `nest source` で、`files` が `Files` #3（pump.md、filter.html）を、`source` が `Documents` #5 を指している。pump.md を書き換え、valve.md を足し、filter.html を消した。

| 操作 | Snapshot に入るもの | RunLog にだけ残るもの | 示す変化 |
| --- | --- | --- | --- |
| `nest status` | なし | なし | 追加 valve.md、更新 pump.md、削除 filter.html |
| `nest source` | `Files` #7（pump.md、valve.md）、`Documents` #9 | ステップ、`Produced`（pump.md と valve.md の分だけ新しく）、名前 `files` → #7、`source` → #9 | 同じ3つ |
| もう一度 `nest status` | なし | なし | なし |

## 11 今の実装

実証のために、`init` の形の設定の `source` を、新しい仕組みで流せるようにした。コードは `src/stages/extract/` にある。

- **`nest source` だけが新しい仕組みで動く。** `nest build` の取り込みは、変換を移すまで前の仕組みのままである。保管はフレームワークの既定（`.knowledge-nest/nest.sqlite`）に置く。
- **型は `Files` と `Documents` である。** `Files` の項目は `FileEntry`、`Documents` の項目は `Document` である。
- **まだ実装していないもの。** `Document` の `origin`、`context`、`attributes`、frontmatter の読み取り、層の `attributes` のステップ、`loader.code`、`source.filesystem` の `gitignore`。今の `Document` は `source`、`path`、`content` だけを持つ。
- **`loader.code` は、前の仕組み（`nest build`）に入れた。** 既定の規則は [変換の層](transform.md) 7.7節の拡張子で、UTF-8 のテキストとして読み、`format` を `code` にする。1 MiB の上限は `loader.text` と同じである。`loader.auto` より先に照らすので、`loader.auto` が `text` として読んでいた `.rs` や `.py` なども、`loader.code` を並べれば `code` として読む。
- **ステップの並び。** `source.filesystem`、ローダーごとの `extract.select` とローダー、最後に `extract.collect` の順に並べる。ローダーは `loader.text#1` のように、書いた順の番号で区別する。
- **既定の規則に入るローダー。** `match` を書かずに並べたローダーと、`loader.auto` があるときの組み込みのローダーである。`loader.auto` は、準備の要る OCR と、既定の規則を持たない `loader.command` を入れない。
- **どのローダーにも振られなかったファイル。** `loader.auto` の `unsupported` に従う。`error` なら実行を止め、`skip` なら RunLog に `Failed`（`UNSUPPORTED`）を書く。`text` なら、UTF-8 で NUL を含まないものを `loader.text` と同じく読み、ほかは `skip` と同じにする（[コードを扱う](code.md) 3節）。`text` は前の仕組み（`nest build`）に入れた。`nest source` は、まだ `skip` と同じに扱う。`--skip-unsupported` は `skip` にする。`loader.auto` がなければ、書いた規則に合わないファイルは取り込まない。
- **読めなかったファイル。** ローダーのステップが RunLog に `Failed`（`LOAD_FAILED`）を書き、実行は続ける。ローダーの `unsupported` は使わない。
- **前の仕組み（`nest build`）も、本文の無いファイルを飛ばして続ける。** 1 MiB を超えるファイル、UTF-8 でないファイル、NUL を含むファイルは、ビルドの `skipped` に理由と一緒に入り、ほかのファイルは読む。前は、1つでもあるとビルドが止まった。ファイルが消えた、読めない、`loader.command` が失敗した、といった読み取りの失敗では、今までどおり止まる。
- **古い名前。** `nest source` は `loader.pdf`、`loader.office`、`loader.ocr` と、`loader.auto` の `ocr: loader.ocr` を、新しい名前を添えて誤りにする。`nest validate` と `nest build` は、前の仕組みを消すまで古い名前を受け付ける。
- **源の名前は `docs` である。** 源が複数のときの名前の付け方は、12節の未決事項とあわせて決める。
- **ステージの名前と `nest status` の比べ方（10節）は、まだ実装していない。** 設定の `project` も、まだ読まない。今の `nest source` は名前を動かさず、実行の結果に Snapshot の番号を返すだけである。
- **`loader.command` の版。** 計画を組むときに `version_command` を1回動かし、その版を引数に入れる。コマンドの版が変われば、`ProcessId` が変わり読み直す。
- **フレームワークの変更。** 1つのファイルから複数の項目を作れるように、`Produced` を1つの入力に複数書けるようにした（[フレームワーク](framework.md) 8.4節）。

## 12 未決事項と次に決めること

- **画像の取り出しと解釈を分けるか。** OCR、グラフの説明、図の見出しなどを、取り込みでするか変換でするか。
- **PDF 専用の高度なローダーの名前。**
- **docling で PDF と画像を読むときの確かめ。** 日本語の OCR、固定している `ort` の版との食い違い、Windows でのビルド、速さ。モデル（1GB 弱）を手元に置く必要がある。
- **PDF の文書情報や HTML の `meta` を属性にするか。** ローダーが `attributes` に入れて返せば、層は変えずに足せる。
- **日付のそろえた後の形。** UTC の日付を JSON でどう書くか（ISO 8601 の文字列など）を、索引のステージの絞り込みと合わせて決める。
- **API から渡す属性。** ファイルではない源（別の `Source`）を作るときに合わせる。
- **源が複数のとき。** 源ごとに1つの走査のステップにし、ローダーと `collect` はすべての `FileEntry` を受け取る案である。まだ確定していない。
- **源が複数のときの `files`。** 源ごとに名前を分けるか、すべての源の `FileEntry` を1つの `Files` にまとめて `files` で指すか。
- **設定に足すもの。** タグ、入力の指定、規則の適用範囲（`tag`、`from`、`apply` などの案）を、設定の方式を保ったまま足すか。
- **設定の検査。** `nest validate` で、古い名前に新しい名前を添えて誤りにする。前の仕組みを消すときに合わせる。
- **ファイルを並列に読むか。** 今は1つのローダーのファイルを順に読む。
