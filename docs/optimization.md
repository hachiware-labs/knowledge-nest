# AIと最適化ファイルを作る

手法を選ぶときは、[RAG 最適化調査（対応状況・ベンチマーク・関連論文）](rag-optimization-survey.md)を参照。

まず `nest init` で文書用またはコード用の MCP、あるいは RAG を作り、実際の質問で検索を試す。評価に使う質問には正解の文書を指定する。コードの特定箇所まで評価する場合は、修正前の本文から引用も付ける。[評価データの作り方](guide.md)を参照。

## 既存の索引で追加手法を比較する

[文書用の14条件](../benches/retrieval/optimize-document-fields.yaml)は日本語のキーワード索引と dev 質問、[コード用の33条件](../benches/retrieval/optimize-code-references.yaml)はコードのキーワード索引・定義索引と `files`・`places` の dev タグを使う。リポジトリ直下で次のように実行する。各パスは対象プロジェクトに合わせる。

```sh
nest optimize inspect --project DOC_PROJECT --json
nest optimize plan benches/retrieval/optimize-document-fields.yaml --project DOC_PROJECT
nest optimize benches/retrieval/optimize-document-fields.yaml --project DOC_PROJECT
nest optimize benches/retrieval/optimize-code-references.yaml --project CODE_PROJECT
```

| 試したいこと | AI が設定を書くときの注意点 |
| --- | --- |
| 題名と本文の重み | `retrieval.bm25f` は既存のキーワード索引を使う。タイトルと本文を別々に長さ補正し、`title_weight` 倍したタイトルの頻度と本文の頻度を合算してから `k1` で飽和させる。両フィールドの長さ補正には同じ `b` を使う。0重みは本文のみ。通常の `retrieval.keyword` とトークン選択やフレーズ加点が異なる。 |
| 上位結果を使う再検索 | `query.feedback` はそれだけで検索経路を1つ作る。上位の異なる文書から先頭の一致チャンクを最大900文字ずつ読み、希少語のうち複数文書に出た語を優先する。元の検索と追加検索を文書単位で融合する。 |
| 複数経路のスコア合計 | `fusion.weighted` と `fusion.dynamic` は2経路以上で使う。経路ごとに最大最小で正規化し、同じ文書は1経路につき1回だけ加算する。動的融合は識別子やパスを含む質問で定義・参照を優先する。経路にそれらがなければ、ベクトルに対して語彙検索を優先する。 |
| 呼び出し元と近接行 | `retrieval.references` は上位100チャンクの字句検査で `any`、`call`、`import` を選べる。別名や同名定義の解決には制限がある。`rerank.code_locality` は指定行数内で完全一致した異なる識別子を数える。 |
| コードの根拠範囲 | `context.code_focus` は `context.assemble` と入れ替える。最も多くの識別子が一致する行の前後 `radius` 行を残す。MCP の `knowledge.read` は短い範囲だけ既定の前後行を補う。明示した `around`（0を含む）が優先される。 |
| 動的な文字予算 | `context.adaptive` も最終段に単独で置く。予算の割合は候補の文書数を `full_at` で割った値で、`min_percent` % から100%に制限する。リクエストで文字予算を指定した場合はその値が優先される。 |

コードのファイル順位と修正範囲の回収は別々に確認する。1ファイル1候補にまとめる融合は、同じファイルの別の箇所を落とすことがある。コード MCP の表示と `knowledge.read` への効果は[固定再生の手順](eval.md#1212-p0-の失敗分析と-p1-の効果測定2026-12-13)で確かめる。

## AIへの依頼例

> このプロジェクトで nest optimize inspect --json を実行し、検索精度を改善する optimize.yaml を作ってください。最初は今ある索引を使い、基準を含めて10試行以内で比較します。評価は dev に限定し、設定済みの指標を使ってください。validate と plan を実行し、問題があれば修正してください。計画が予算内なら実行して、基準との差と採用候補を報告してください。現在の設定は維持してください。

## 手順

プロジェクトのルートで実行する。外から実行する場合は各コマンドに `--project <ディレクトリ>` を付ける。指示ファイルは作業ディレクトリから、`base` はプロジェクトのルートから解決する。

1. `nest optimize inspect --json` の `data` を読む。ビルドがなければ `nest build` を実行する。`evaluation.dev_cases` が0なら、先に dev の質問と根拠を取り込む。質問本文やモデルの接続情報は出力に含めない。
2. `current` で設定済みの検索手順を確認する。`available_modules` は登録済みのモジュール一覧。利用条件は `requires`、引数の型・範囲・既定値は `args`、探索の開始値は `suggested` にある。設定したモデルの稼働状況や外部サービスの利用可否は実行前に別途確認する。
3. `optimize.yaml` を書く。各候補は指定した段階の全モジュールを置き換える。検索の上限は、評価する回収率の最大順位以上にする。現在の設定から残す項目は元のファイルで確認する。リストの値は直積で展開する。評価指標は `evaluation.metrics` から選び、既定の評価なら `eval.` を付ける。
4. `nest optimize validate optimize.yaml --json` で設定を検証し、`nest optimize plan optimize.yaml --json` で試行数と再構築回数の上限を確認する。両コマンドはグリッド探索に対応する。random と tpe の事前検証は未対応。モデル呼び出しや索引構築は行わない。`max_evaluations` と `max_rebuilds` は複数の評価先を含む上限で、処理時間や料金の予測値ではない。
5. `nest optimize optimize.yaml --json` で測定する。`best_trial` と試行000の指標を比べる。結果は `.knowledge-nest/trials/optimize/results.json` に残る。別の実験として保存する場合は `--name` を付ける。採用候補を決めてから未使用の test で検証する。

## 最初の比較例

キーワード索引があり、文脈への根拠の回収率を測れるプロジェクトで、検索上限と文脈の文字数を変える。基準を含めて5試行になる。

```yaml
optimize:
  base: KnowledgeNestfile.yaml
  vary:
    - name: context
      options:
        keyword:
          search:
            - retrieval.keyword: { top_k: [10, 20], long_query: trim }
            - context.assemble: { budget_chars: [2000, 4000], max_candidates: 100 }
  goal:
    main: eval.evidence_recall@context
```

文書の順位を優先する場合は `metric.evidence_rank` を設定し、`eval.ndcg@10` を主指標にする。コードはファイルの発見と修正箇所の回収を分けて評価する。[実測と比較設定](eval.md#125-文書とコードの最適化の追加検証2026-12-12)も参照。

## コード検索の例

[コード用の5試行の例](../benches/retrieval/optimize-code-quickstart.yaml)は、キーワード索引と定義の索引があり、引用付きの dev データで回収率と nDCG@10 を測れる場合に使える。定義名の重みと、近くに出現する識別子を優先する強さを変える。試行ごとの設定は保存され、プロジェクトの設定は変わらない。

```sh
nest optimize inspect --json
nest optimize validate optimize-code-quickstart.yaml --json
nest optimize plan optimize-code-quickstart.yaml --json
nest optimize optimize-code-quickstart.yaml --json
```

ファイルをプロジェクトに置いた場合の例。定義の索引がない場合は、先にキーワード検索だけで比較できる候補から始める。

## 表記統一と検索拡張を組み合わせる

[表記統一と検索拡張の比較例](../benches/retrieval/optimize-spelling.yaml)は、Lindera のキーワード索引と、文書順位を10位まで測る dev の評価データを使う。既存のプロジェクトに合わせて、規則と索引の構成を調整する。表記統一の候補では `index` 全体を置き換えるので、必要なユーザー辞書や定義索引、ベクトル索引も残す。

| 用途 | 設定 | 適用する時点 |
| --- | --- | --- |
| 専門語の分割 | `index.keyword.user_dictionary` | Lindera が語に分けるとき |
| 表記の統一 | `index.keyword.canonicalize` | キーワード索引の構築時と、その索引での検索時 |
| 別名・関連語を使う追加検索 | `query.expand.synonyms` | 検索時のみ。`retrieval.multi_query` と組み合わせる |

表記統一は `colour => color` のように1行に1組書く。大文字と小文字を区別する部分一致なので、短い略語で別の単語や識別子まで変えてしまわないか確認する。同じ位置で重なる場合は一番長い表記を優先し、統一先の表記も保護する。置換結果は同じ走査で再置換しない。同じ左辺の重複、連鎖、循環はエラーになる。複数の異表記はそれぞれ最終的な表記に直接対応付ける。

この例では `index.keyword` だけに規則を指定し、キーワード索引に保存する。既存の `text.normalize` やチャンク分割を終えた後、検索語を作るためだけに適用する。保存された本文、引用位置、ベクトルの埋め込み、コードの定義索引には影響しない。表記統一を変更するとキーワード索引の再構築が必要になる。検索拡張だけの変更は既存の索引で試せる。

`nest optimize inspect --json` の `current.index` と `current.search` の各ステップには、設定された規則数が `rule_counts` として出る。規則の本文は出力しない。AIには対象文書や dev の検索失敗から規則を提案させ、統一によって区別できなくなる語も評価データに含める。test は選定に使わない。

比較例では、表記統一の有無と、追加検索なし・原文の重み1・原文の重み4を組み合わせる。基準を含めて7試行で、両方を元の設定のままにした試行は基準と同じになる。現在の設定に規則がある場合は、元の設定にもその規則が残る。

## 共通辞書を作り、埋め込みへの適用を比較する

プロジェクト直下に `dictionary.yaml` を置く。手書きでも、以下のコマンドで生成した候補を編集してもよい。

```yaml
canonicalize: |
  サーバ => サーバー
  ユーザ => ユーザー
synonyms: |
  RAG => 検索拡張生成
  サインイン => ログイン
```

AI で抽出するときは、ビルド済みのプロジェクトで、設定済みのチャットモデル名を指定する。ここでは `answerer` を使う。

```sh
nest dictionary extract --model answerer --output dictionary.yaml --json
```

**指定モデルの接続先に本文の抜粋を送信する。** 使用中のビルドから最大12文書の冒頭各1,000文字を取り出す。評価用の質問や正解は使わない。抜粋に両方の語が現れる組だけを残し、表記統一と検索拡張の候補を各16組まで新規ファイルに書く。既存ファイルは上書きせず、プロジェクト設定も変更しない。`--output` の相対パスは実行ディレクトリを基準にする。

表記が近くても意味が異なる語やコード識別子を人が確認する。候補のない区分は出力されない。下の比較例では両方の区分を使うため、片方しかない場合は不足する規則を補うか、該当する試行を外す。Lindera の分割を調整する CSV は別に管理する。

各モジュールの `with` に `dictionary_file: dictionary.yaml` を設定する。相対パスは試行用設定の置き場所にかかわらずプロジェクト直下が基準になる。使用する区分がない場合や、同じ規則を直書きとファイルの両方で指定した場合は検証エラーになる。

| モジュール | 読み込む区分 | 規則を変更したとき |
| --- | --- | --- |
| `index.keyword` | `canonicalize` | キーワード索引を再構築 |
| `index.vector`、`hannoy.index` | `canonicalize` | ベクトル索引を再構築 |
| `query.expand` | `synonyms` | 検索設定に反映。索引は再利用 |

ベクトル索引では文書と質問の両方に同じ規則を適用してから、それぞれの接頭辞を付けて埋め込む。保存した本文と引用位置は変わらない。既存ビルドの検索には、そのビルドに保存した表記統一規則を使う。

[共通辞書の比較例](../benches/retrieval/optimize-shared-dictionary.yaml)をプロジェクト直下にコピーし、[Lindera と Ruri の構成](../benches/retrieval/hybrid.yaml)に合わせた設定と dev の評価データを用意する。

```sh
nest optimize inspect --json
nest optimize plan optimize-shared-dictionary.yaml --json
nest optimize optimize-shared-dictionary.yaml --json
```

元の設定、キーワードのみ、ベクトルのみ、両方の4通りに、検索拡張の有無を掛け合わせる。基準を含む9試行で、元の設定を変更しない組は基準と重複する。AI に試行を作らせる場合も、モデル名や接頭辞を現在の設定にそろえ、辞書の適用先ごとに dev の順位と根拠の取りこぼしを比較する。

## dev で見つからなかった根拠から辞書を作る

```sh
nest eval --split dev --json
nest dictionary extract --report <devのレポートID> --model answerer --output missed.yaml --json
```

`--report` には評価結果の `data.id` を指定する。指定したレポートのビルドと評価データを参照する。test のレポートは拒否する。検索結果に根拠が含まれたのに文脈から落ちた場合や、引用の位置を確定できなかった場合は除く。過去のレポートに `in_results: false` の記録がない場合は、dev で再評価する。

**質問と正解の抜粋を指定モデルの接続先に送信する。** 質問の先頭300文字に含まれる文字や数字の種類が多い順に最大12件、1回4件までを送る。各質問の根拠は1件で、引用部分、または文書全体が正解なら文書の冒頭から最大700文字を使う。複数の根拠がある場合は選ぶ開始位置を順にずらす。

同じ例の質問に左辺、根拠に右辺が実在し、右辺が質問にない組だけを候補に残す。出力の `report_id`、`sampled_misses`、`discarded` で出典、抽出対象数、除外した候補数を確認できる。対象がない場合は `NO_RETRIEVAL_MISSES`、検証を通った候補がない場合は `NO_DICTIONARY_RULES` となり、ファイルは作らない。

語が両方存在しても意味が一致するとは限らない。質問への答えや正解ファイル名への直接の置換、特定の課題でしか成り立たない組を除き、候補を dev で比較する。評価に使う辞書を固定してから、別の質問や別のリポジトリで効果を測る。

## コーパス全体から規則を抽出し、dev で選ぶ

```sh
nest dictionary extract --corpus --output candidates.yaml --json
nest optimize dictionary candidates.yaml --output selected.yaml --name vocabulary --limit 10 --json
```

最初のコマンドは使用中のビルドの各文書を全文読み、同じ文書の中で何回出ても1件と数える。モデルへの送信や評価データの参照は行わない。`--model` や `--report` と併用せず、出力先は新規ファイルを選ぶ。

- カタカナ語の末尾の長音、英数字の区切り記号が異なる表記は、双方がそれぞれ2文書以上に現れると候補にする。大文字と小文字だけの違いは除外する。
- 漢字を含む語の直後に括弧書きされた略称は、同じ組が2文書以上に現れる場合に拾う。複数の展開先がこの条件を満たす略称は除く。
- `get_user` のような繰り返し出現する識別子から、`get user => get_user` のような検索規則も作る。

文書数の多い順に `synonyms` として書く。長音の差で意味が異なる場合もあるため、抽出しただけで索引の語を統一することはない。

### 規則を残す条件

2番目のコマンドはビルドと評価データを固定する。既定の基準はプロジェクトの `KnowledgeNestfile.yaml`。`--config` で別の基準とその評価データを選べる。辞書と `--config`、`--output` の相対パスは実行ディレクトリを基準にする。

1. 提供済みまたはレビュー済みの dev 質問から規則の適用機会を数える。カタカナ語・漢字の連続や英数字識別子の途中だけに一致する場合は候補の優先順位に使わない。試行では通常の検索を使うので、部分一致による副作用も評価される。
2. 重複を除き、一致する質問が多い順、同数ならファイル順で最大 `--limit` 件（既定10件）を試す。既定の主指標は `ndcg@10`、未設定なら `evidence_recall@context`。`--metric mrr@10` などで変更できる。
3. 規則を1件加えるたびに dev 全体を再評価する。主指標が直前より上がり、設定済みの `evidence_recall@context` が最初の基準を下回らない場合だけ採用する。
4. 採用した規則を1件ずつ外して再評価する。回収率の条件を守ったまま主指標が同じか改善するなら取り除き、先頭から確認し直す。同じ組み合わせの測定値は再利用する。

この方法は順番に依存する。単体では効かず複数を同時に加えたときだけ効く規則は見逃すことがある。test は規則の選定に使わない。

`synonyms` は既存の `query.expand` に追記する。キーワード検索だけの場合は `query.expand` と `retrieval.multi_query` を使い、チャンク単位の RRF で統合する。手書きやモデル抽出の辞書に `canonicalize` がある場合は、キーワード索引を試行用に再構築して評価する。ベクトル側の表記統一は別途、共通辞書の比較設定で検証する。

`total`、`matched`、`tested`、`kept` は重複を除いた候補数、dev に一致した規則数、試した数、残った数。`output` が null なら改善がなく、ファイルは作らない。結果の詳細は `.knowledge-nest/trials/<name>/dictionary.json`、最終設定は同じ場所の `eval-<best_trial の3桁番号>.yaml` に残る。出力辞書は新たに採用した規則だけを含む。既存の辞書、使用中の設定とビルドは変更しない。

## コード検索と最終回答を一緒に評価する

コード MCP の [候補設定](../benches/retrieval/pinpoint-ranges.yaml) は `context.assemble` の `with.code_ranges: 3` を有効にする。省略時は従来の表示を使う。1〜6を指定すると、検索で返す各定義またはチャンク内で、クエリ語の一致数と識別子の完全一致を優先し、前後1行を含む重ならない範囲を指定数まで返す。各範囲にはファイル内の行番号を付ける。定義、呼び出し、参照の区別は行の字句からの推定で、同名のシンボルを解決する機能はない。

`knowledge.read` の `refs` に、例えば `["docs:src/a.rs#L10-12", "docs:src/a.rs#L80-82"]` を渡す。各範囲について末尾がファイル内にあるか、文字数制限で指定行が抜けていないかを表示する。`Checked` は指定範囲を表示できたことを示す。回答の正しさを保証したり、モデルの提出内容を変更したりはしない。

表示量と読み取り時の照合を別々に試すには、`context.assemble` の既存の `with` に次の設定を加える。

| 試したいこと | 追加する設定 |
| --- | --- |
| 従来の検索表示のまま、読み取り範囲を照合する | `verify_code_ranges: true` のみ |
| 行範囲の表示だけを試す | `code_ranges: 3` と `verify_code_ranges: false` |
| 一致行だけを最大3か所示し、読み取り範囲を照合する | `code_ranges: 3` と `code_range_radius: 0` |

`code_range_radius` は一致行の前後に表示する行数（0〜3、既定1）。`code_ranges` がある場合にだけ使う。`verify_code_ranges` は読み取り結果の照合と、検索ツールの説明に加える照合手順をまとめて切り替える。省略すると `code_ranges` を設定した場合にだけ有効になる。[固定再生の比較](eval.md#1216-行範囲の表示量と照合の比較2026-12-13)では照合だけを有効にすると出力の増加を抑えられた。

[最適化の例](../benches/retrieval/optimize-code-ranges.yaml)では、既存のコードプロジェクトに、比較元の検索設定を持つ `calls.yaml` と dev の評価データ `places` を用意する。通常の検索評価に、事前に採点した Knowledge-Nest 単独の実行結果を `measure.code.pinpoint: dev-runs.json` で追加する。最適化中にモデルの呼び出しは発生しない。

プロジェクトから見た `dev-runs.json` の例を示す。各パスはこの JSON の場所を基準にする。各結果フォルダーには `run.json`、`tasks.jsonl`、`diagnostics.jsonl` が必要。設定とログの対応は実行者が記録する。実行ログだけから設定を復元することはできない。

```json
[
  {"config":"calls.yaml","folders":["before/knowledge-nest"]},
  {"config":"ranges.yaml","folders":["after/knowledge-nest"]}
]
```

```sh
cargo run --release --example pinpoint -- core:smoke --diagnose before/knowledge-nest/transcripts.jsonl > before/knowledge-nest/diagnostics.jsonl
cargo run --release --example pinpoint -- core:smoke --diagnose after/knowledge-nest/transcripts.jsonl > after/knowledge-nest/diagnostics.jsonl
nest optimize validate benches/retrieval/optimize-code-ranges.yaml --project PROJECT
nest optimize benches/retrieval/optimize-code-ranges.yaml --project PROJECT
```

診断は dev 専用フォルダーで行う。採点と診断で特定数・到達数が異なる場合や、比較する課題・リポジトリ・回数・モデル・予算が異なる場合は受け付けない。各試行の `transform`、`index`、`search` は登録した設定に一致する必要がある。通常の `nest search` の引用回収率だけでは MCP の表示方法を比較できない。

| 指標 | 課題ごとに全試行を集計してから課題間で平均する値 |
| --- | --- |
| `hunk_recall` | 表示できた修正箇所数 ÷ 正解箇所数 |
| `hunk_hit_recall` | 最終回答で特定した箇所数 ÷ 正解箇所数 |
| `shown_hit_rate` | 表示して特定した箇所数 ÷ 表示できた正解箇所数。未到達なら0 |
| `grounded_recall` | 表示して特定した箇所数 ÷ 正解箇所数 |

例では `grounded_recall` を最大化し、同点なら `hunk_hit_recall` を比較する。到達率と通常の引用回収率が比較元を下回る候補は除外する。
