# Knowledge-Nest の変換の層

2026年12月5日

## 1 この文書について

この文書は、流れの2つ目の段である変換（Transform）の層を定める。保管、型、Snapshot、RunLog、モジュールとエンジンは [フレームワーク](framework.md) に、受け取る `Document` は [取り込みの層](extract.md) に従う。

| 範囲 | 内容 |
| --- | --- |
| 定める | 層のインターフェース（`Transformer`）、`Document` の `origin`、`context`、`attributes` の変換での扱い、項目ごとの再利用の鍵、今のモジュールとの対応、段の名前と入力 |
| 定めない | 個々のモジュールが、どう正規化し、どう分けるか |

- **層のインターフェースは、入るデータと出るデータだけで決める。**
- **設定ファイルの方式は変えない。** 変換は今までどおり `transform` の区切りに `use` と `with` でモジュールを並べる。

## 2 流れ

```
 Snapshot（Documents）  ← 取り込みの最後（attributes）の出力。段の名前 source が指す（7節）
 Transformer（モジュール）  書いた順に1つずつ
 → Snapshot（Documents）
```

- **1つのモジュールが1つのステップである。** 最初のモジュールは取り込みの `Documents` を、次からは1つ前のモジュールの `Documents` を受け取る。
- **入力も出力も `Documents` である。** 正規化しても、チャンクに分けても、型は変わらない（3節）。
- **層の共通の部分は持たない。** 取り込みの `select` や `collect` にあたるものは要らない。モジュールを並べた順に流すだけである。

## 3 チャンクも Document である

変換で分けたチャンクは、別の型にせず `Document` として持つ。チャンクは「取り込んだ Document の一部に当たる Document」であり、どこに当たるかは `origin` で表せる。

- **層のインターフェースが1つで済む。** 正規化は1対1、分割は1対多、見出しの付加は1対1の、同じ `Transformer` である。
- **分割を重ねられる。** 節に分けてから長さで分ける、のように並べてよい。
- **索引の段は、`Documents` の各項目を1つの検索の単位にするだけである。** 分けずに小さな文書をそのまま索引してもよい。
- **引き換えに、Snapshot の型からは、ファイルまるごとか一部かが分からない。** 索引の前に必ず分けることを型で縛りたくなったら、そのときに型引数を足す。

`Document` の形は [取り込みの層](extract.md) の3.2節にある。変換が扱うのは、次の3つの欄である。

### 3.1 origin

```rust
pub struct Span {
    pub text: Range,      // この Document の text の中の範囲
    pub original: Range,  // 取り込んだ Document の text の中の範囲
}
// origin: Option<Vec<Span>>   取り込んだ Document は None
```

- **`origin` は、いつも取り込んだ Document を指す。** 2つ前、3つ前のモジュールの出力ではない。根拠として見せるのは、取り込んだときの文字だからである。
- **位置は、text の UTF-8 のバイトで数える。** 行の番号は、取り込んだ Document の本文の中で、範囲から数えて出す。
- **区間は text の初めから終わりまでを、隙間なく、順に覆う。** 正規化で文字数が変わった所（`㍻` → `平成` など）は、変わった所ごとに1つの区間になる。変わらない所は、長い1つの区間にまとめてよい。
- **`Transformer` は、入力の `origin` に自分の対応を重ねて、出力の `origin` を作る。** 層は、2つの対応を重ねる道具を用意する。
- **親の ID は持たない。** 取り込んだ Document は、`source` と `path` で、取り込みの `Documents` から引く。どの `Documents` から作ったかは、RunLog のステップをたどれば分かる。フレームワークの「Snapshot にも ObjectStore にも、親の参照を持たせない」（[フレームワーク](framework.md) 8.3節）に従う。

### 3.2 context

- **索引で本文の先頭に付ける行である。** 例：`maintenance.md > ポンプの保全手順`。
- **`text` と `origin` は変えない。** 根拠の範囲と本文は、`context` を付けても同じである。
- **`context` を付けないモジュールは、入力の `context` をそのまま出力に写す。** 1つの文書を分けたときは、どのチャンクにも写す。

### 3.3 attributes

- **変換は `attributes` を変えない。** 入力の `attributes` を、そのまま出力に写す。1つの文書を分けたときは、どのチャンクも同じ属性を持つ。
- **チャンクごとの属性は持たない。**

## 4 インターフェース

```
Transformer: Document（と、要るなら取り込んだ Document）→ 0個以上の Document
```

- **1つの入力から、0個以上の Document を作る。**
- **出力の `source`、`path`、`attributes` は、入力と同じにする。** `origin` は取り込んだ Document を指したままにする（3.1節）。
- **項目を作るたびに、`Produced` を記録する。** 入力が同じなら、前の結果を引く。
- **変換できなかった文書は、`Failed` を記録して、項目を作らない。** 取り込みと同じく、後の段は受け取った一覧を全部変換できたものだと思ってよい。
- **取り込んだ Document も要るモジュールは、2つの入力を取る。** 1つ目は1つ前の `Documents`、2つ目は取り込みの `Documents` である。例えば、見出しを読む `chunk.context` である。

### 4.1 再利用の鍵

`Produced` の入力（鍵）は、ObjectStore のオブジェクトである。

| モジュール | 鍵 |
| --- | --- |
| 入力を1つ取る | 入力の Document のオブジェクト |
| 2つの入力を取る | 「入力の Document の ID と、取り込んだ Document の ID の組」を ObjectStore に置いたオブジェクト |

2つの入力を取るモジュールの出力は、チャンクと元の文書の両方で決まる。チャンクだけを鍵にすると、見出しだけが変わったときに古い結果を引いてしまう。組を鍵にすれば、フレームワークを変えずに済む。

| 変わったもの | 鍵 | 結果 |
| --- | --- | --- |
| 何も変わらない | 同じ | 前の結果を引く |
| 見出しだけ変わった（チャンクは同じ） | 変わる | 付け直す |

## 5 例

`maintenance.md`（取り込んだ本文は120バイト）と `filter.html` を、`text.normalize`、`chunk.length`、`chunk.context` の順に流す。

| ステップ | Snapshot（`Documents`）に入るもの | RunLog にだけ残るもの |
| --- | --- | --- |
| 入力（取り込み） | maintenance.md、filter.html。`origin` は無し | — |
| `text.normalize` | 正規化した2件。`origin`：正規化で変わった所ごとの対応 | `Produced`：文書 → 文書（2件） |
| `chunk.length` | maintenance.md の2件（`origin` はそれぞれ元の `[0, 70)` と `[60, 120)`）、filter.html の1件 | `Produced`：maintenance.md → 2件、filter.html → 1件 |
| `chunk.context` | 同じ3件。`context` に「maintenance.md > ポンプの保全手順」など | `Produced`：組 → 文書（3件） |

どのチャンクも、取り込んだ Document の `attributes` を持つ。

次に `maintenance.md` だけを書き換えて流すと、3つのステップとも、変換し直すのは maintenance.md から来たものだけである。filter.html から来たものは `Produced` から引く。

## 6 今のモジュールとの対応

設定の `transform` に並べるモジュールの名前は、今のまま使う。どれもライブラリで変換しないので、名前にライブラリは付けない。

| モジュール | 入力 | 出力 | 今の役目 |
| --- | --- | --- | --- |
| `text.normalize` | 1つ | 1対1 | 原文上の位置を保ったまま文字を正規化する |
| `chunk.length` | 1つ | 1対多 | 重なりのある文字数の窓で分ける |
| `chunk.structure` | 1つ | 1対多 | 見出しとページの境界で分け、長さの上限を設ける |
| `chunk.semantic` | 1つ | 1対多 | 隣り合う文の類似度が低い所で分ける。埋め込みのモデルが要る |
| `chunk.context` | 2つ | 1対1 | 文書の名前と見出しを `context` に付ける。`model` を書くと、モデルの書いた短い説明も付ける |

- **`chunk.context` は分けないが、名前は今のままにする。** 設定の方式を変えないためである。
- **`chunk.context` のモデルの説明も、`Produced` で前の結果を引く。** 今の「説明は入力ごとに保存し、同じ入力では再び問い合わせない」と同じことを、4.1節の鍵で行う。
- **`chunk.context` を分割より前に置いてもよい。** 付けた `context` は、分割したどのチャンクにも写る（3.2節）。

## 7 段の名前と入力

変換の入力と出力は、段の名前で指す（[フレームワーク](framework.md) 8.5節、[取り込みの層](extract.md) 10節）。

| 段の名前 | 型 | 指す Snapshot |
| --- | --- | --- |
| `transform` | `Documents` | 最後に変換したときの、最後のモジュールの出力 |

- **`nest transform` は、段の名前 `source` が指す `Documents` を入力にする。** 走査はしない。ファイルが変わっていても、取り込み直すまでは前に取り込んだものを変換する。`source` がなければ、先に `nest source` を流すよう示して止める。
- **`nest build` は、走査から1つの計画で流す。** 変換の最初のモジュールは、同じ計画の取り込みの最後のステップを入力にする。成功したら `files`、`source`、`transform` をまとめて動かす。
- **成功した実行だけが、`transform` を動かす。** 名前を動かす決まり（プロジェクトの設定ファイルで流した実行だけ、`--tag` には使えない）は、取り込みと同じである。
- **別の入力で試すときは、今までどおり `nest build --from transform --input <build>` を使う。** `nest transform` に入力を選ぶ引数は足さない。CLI の方式を変えないためである。`--input` のビルドを、新しい仕組みでどの Snapshot として読むかは、8節の未決事項である。

例：`source` が `Documents` #9 を指している。

| 操作 | 入力 | Snapshot に入るもの | RunLog にだけ残るもの |
| --- | --- | --- | --- |
| `nest transform` | #9（`source`） | 各モジュールの `Documents`。最後は #12 | ステップ、`Produced`、名前 `transform` → #12 |
| ファイルを書き換えて `nest transform` | #9（取り込み直していないので同じ） | なし（どのステップも `Reused`） | ステップ（`Reused`） |
| `nest build` | 走査から | `Files` #13、`Documents` #15、変換の `Documents` #18 | 名前 `files` → #13、`source` → #15、`transform` → #18 |

## 8 未決事項と次に決めること

- **`--input <build>` の読み方。** 今のビルドの ID とタグを、新しい仕組みでは Snapshot の番号とタグ（`Named`）として読む案である。`--from transform` のときに、どの型の Snapshot を指すかとあわせて決める。
- **段の名前の実装。** `transform` の名前と、`nest transform` が `source` を入力にすることは、まだ実装していない。`nest transform` は今、前の仕組みで動く。
- **索引の前に分けることを型で縛るか。** 今は縛らない（3節）。
- **`chunk.semantic` の埋め込みと、索引の埋め込みの再利用。** 同じモデルで同じ本文を埋め込むなら、結果を分け合えるかを、索引の段で決める。
- **画像や図の解釈を、取り込みでするか変換でするか。** 取り込みの層の未決事項と合わせて決める。
- **モデルを使うモジュールの、モデルの版。** モデルの名前と版を引数に入れ、`ProcessId` が変わるようにする。名前だけで版が分からないモデルの扱いを決める。
