# Knowledge-Nest の取り込みの層

2026年12月5日

## 1 この文書について

この文書は、流れの最初の段である取り込み（Extract）の層を定める。保管、型、Snapshot、RunLog、モジュールとエンジンは [フレームワーク](framework.md) に従う。

| 範囲 | 内容 |
| --- | --- |
| 定める | 層のインターフェース（`Source`、`select`、`Loader`、`collect`）、受け渡すデータ（`FileEntry`、`Document`）、ローダーの振り分けの規則、モジュールの名前の付け方、モジュールとライブラリの一覧 |
| 定めない | 個々のモジュールが、どう読むか。`Document` の中身の形は、変換の段と合わせて決める |

- **層のインターフェースは、入るデータと出るデータだけで決める。** ファイルの開き方、形式の判定、OCR の手順などは、各モジュールの設計で決める。
- **設定ファイルの方式は変えない。** 取り込みは今までどおり `source` の区切りに `use` と `with` でモジュールを並べる。変わるのはモジュールの名前（6節）と、その後ろの仕組みである。

## 2 流れ

```
 Source（モジュール）       → Snapshot（FileEntry[]）
 select（層）              → Snapshot（FileEntry[]）  ローダーごとに1つ
 Loader（モジュール）       → Snapshot（ローダーの型[]）  例：Document[]、Figure[]
 collect（層）             → Snapshot（型[]）  型ごとに1つ
```

| 部品 | 作る人 | 入力 | 出力 | ステップ |
| --- | --- | --- | --- | --- |
| `Source` | モジュール | なし（引数で場所を指す） | `FileEntry[]` | 源ごとに1つ。外から読むので `StepKey` を持たない |
| `select` | 層 | `FileEntry[]` | `FileEntry[]` | ローダーごとに1つ |
| `Loader` | モジュール | `FileEntry[]` | ローダーの型の項目の一覧 | ローダーごとに1つ |
| `collect` | 層 | 同じ型のローダーの Snapshot | その型の一覧 | 型ごとに1つ |

`select` と `collect` は層の共通の部分で、モジュールではない。差し替えるのは `Source` と `Loader` である。

## 3 受け渡すデータ

### 3.1 FileEntry

```rust
pub struct FileEntry {
    pub source: String,   // どの源か
    pub path: String,     // 源の中の場所
    pub size: u64,
    pub modified: Millis,
}
```

- **`Source` は、大きさと更新日時を読むだけである。** 中身は読まない。
- **原本は保管しない。** ObjectStore に入るのは `FileEntry` だけである。中身は、ローダーが元の場所から読む。
- **変わったかどうかは、`FileEntry` のオブジェクトで分かる。** 4つの値のどれかが変われば、別のオブジェクトになる。ファイルを動かしても、更新日時が変わっても、読み直す。

### 3.2 Document

```rust
pub struct Document {
    pub source: String,
    pub path: String,
    pub content: ...,     // 形は変換の段と合わせて決める
}
```

- **ローダーが読んだものは、項目として ObjectStore に入れる。** 文書として読むローダーは `Document` を作る。図を読むローダーは、別の型（例：`Figure`）を作ってよい。
- **項目を包む型は作らない。** 後の段が受け取るのは `Snapshot（Document[]）` そのものである。

## 4 インターフェース

### 4.1 Source

```
Source: （引数） → Snapshot（FileEntry[]）
```

- 走査した結果を `FileEntry` の一覧として返す。
- 源が複数あるときは、源ごとに1つのステップにする（7節）。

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
- **より細かく読み分けたいときは、同じインターフェースで独自のローダーを作る。** 層は変えない。

### 4.4 collect

```
collect: Snapshot（T[]）… → Snapshot（T[]）  型 T ごと
```

- 同じ型を作ったローダーの Snapshot を、1つにまとめる。
- **何も作れなかったファイルは、Snapshot に入らず、RunLog の `Failed` にだけ残る。** 後の段は、受け取った一覧が全部読めたものだと思ってよい。未読かどうかを確かめなくてよい。

### 4.5 例

`docs/` に3つのファイルがあり、規則で `a.md` を `loader.text` に、`b.xlsx` を `loader.document.docling` に、`c.pdf` を `loader.pdf.pdf_oxide` に振る。`c.pdf` は壊れている。

| ステップ | Snapshot に入るもの | RunLog にだけ残るもの |
| --- | --- | --- |
| `source.filesystem` | `FileEntry[]`：a.md、b.xlsx、c.pdf | — |
| `select`（3つ） | `FileEntry[]`：[a.md]、[b.xlsx]、[c.pdf] | — |
| `loader.text` | `Document[]`：a.md の文書 | `Produced`：a.md → 文書 |
| `loader.document.docling` | `Document[]`：b.xlsx のシート1、シート2 | `Produced`：b.xlsx → シート1、b.xlsx → シート2 |
| `loader.pdf.pdf_oxide` | `Document[]`：空 | `Failed`：c.pdf |
| `collect`（Document） | `Document[]`：a.md、シート1、シート2 | — |

次に `a.md` だけを書き換えて流すと、次のようになる。

- `FileEntry[]` が変わるので、`source.filesystem` は新しい Snapshot を作る。
- `loader.text` の入力が変わるので、`loader.text` を動かす。a.md の `FileEntry` は新しいオブジェクトなので、`Produced` で前の結果を引けず、読み直す。
- `loader.document.docling` の入力の `[b.xlsx]` は前と同じ Snapshot なので、`StepKey` でステップごと再利用する（`Reused`）。
- `collect` は新しい a.md の文書と、前のシート1・シート2をまとめる。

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

## 6 モジュールの名前

- **名前は `<役割>.<対象>.<ライブラリ>` にする。** 例：`loader.pdf.pdf_oxide`、`loader.ocr.oar_ocr`。
- **ライブラリの名前は、そのライブラリが読むときだけ付ける。** 自前で読むもの（`loader.text`）や、外のコマンドに任せるもの（`loader.command`）には付けない。
- **1つのライブラリは1つのモジュールにする。** 同じライブラリで読める形式は、1つのモジュールがまとめて受け持つ。
- **動かすための土台は数えない。** モデルを動かす `ort` や、OCR のためにページを画像にするだけの `pdf_oxide` は、名前に入れない。
- **新しい名前だけを使う。** 古い名前 `loader.pdf`、`loader.office`、`loader.ocr` は、`nest validate` が新しい名前を添えて誤りにする。
- **ライブラリの版は、モジュールの版に含める。** ライブラリを上げたら、モジュールの版を上げる。`ProcessId` が変わり、読み直す。

## 7 モジュールの一覧

| モジュール | 型 | 既定の規則 | 規則を書いたときの使い道 |
| --- | --- | --- | --- |
| `source.filesystem` | `Source` | — | — |
| `loader.text` | `Loader`（Document） | `.txt`、`.md`、`.markdown` | — |
| `loader.html.scraper` | `Loader`（Document） | `.html`、`.htm` | — |
| `loader.pdf.pdf_oxide` | `Loader`（Document） | `.pdf` | — |
| `loader.document.docling` | `Loader`（Document） | Office、古い Office、ODF、EPUB、RTF など | `pdf` の機能とモデルがあれば、PDF と画像も読む |
| `loader.ocr.oar_ocr` | `Loader`（Document） | 画像 | PDF：全ページを画像にして OCR する |
| `loader.ocr.lightonocr` | `Loader`（Document） | 画像 | PDF：全ページを画像にして OCR する |
| PDF 専用の高度なローダー（名前は未定） | `Loader`（Document） | — | ページごとに、文字層があれば文字層を、なければ OCR を使う |
| `loader.command` | `Loader`（Document） | なし（`match` が必須） | — |
| `loader.auto` | — | 各ローダーの既定の規則 | — |

- `loader.text` は HTML を読まない。HTML は `loader.html.scraper` が読む。
- PDF 専用の高度なローダーは、「細かく読み分けたいなら独自のローダーを作る」の最初の例である。図がグラフなら文章にする、といった読み方も、この位置で考える。

## 8 ライブラリの一覧

| ライブラリ | 版 | 使うモジュール |
| --- | --- | --- |
| walkdir | 2 | `source.filesystem` |
| scraper | 0.27 | `loader.html.scraper` |
| pdf_oxide | =0.3.78 | `loader.pdf.pdf_oxide`。OCR のページの画像化の土台にも使う |
| docling（docling-core） | =2.67.1 | `loader.document.docling` |
| oar-ocr | =0.10.2 | `loader.ocr.oar_ocr` |
| LightOnOCR-3-1B | — | `loader.ocr.lightonocr` |
| ort | =2.0.0-rc.13 | モデルを動かす土台 |

## 9 未決事項と次に決めること

- **`Document` の中身の形。** 変換の段と合わせて決める。
- **画像の取り出しと解釈を分けるか。** OCR、グラフの説明、図の見出しなどを、取り込みでするか変換でするか。`Document` の形と合わせて決める。
- **PDF 専用の高度なローダーの名前。**
- **docling で PDF と画像を読むときの確かめ。** 日本語の OCR、固定している `ort` の版との食い違い、Windows でのビルド、速さ。モデル（1GB 弱）を手元に置く必要がある。
- **源が複数のとき。** 源ごとに1つの走査のステップにし、ローダーと `collect` はすべての `FileEntry` を受け取る案である。まだ確定していない。
- **`FileEntry[]` にタグを付けるか。** 案として出したが、確定していない。
- **設定に足すもの。** タグ、入力の指定、規則の適用範囲（`tag`、`from`、`apply` などの案）を、設定の方式を保ったまま足すか。
- **どのローダーにも振られなかったファイル。** 今の `unsupported`（`error` か `skip`）を、RunLog の `Failed` とどう対応させるか。
- **設定の検査。** `nest validate` で新しい名前を確かめ、古い名前に新しい名前を添える。
