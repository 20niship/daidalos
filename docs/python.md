# Python(`import daidalos as dd`)

3 つの使い方で API は 1 つ。

| 形態 | 入口 | 状態 |
|---|---|---|
| A. アプリ内コンソール | デスクトップ版の下部ペイン「Python コンソール」(`doc` と `dd` が入っている) | 動く |
| B. プラグインホスト(別プロセス) | `daidalos-pyhost` | 未実装(今は同じプロセスの `PyLoader`) |
| C. ヘッドレス | `dd.open("x.dai")` | 動く(wheel は未対応。`just py-build` で作った拡張を使う) |

## 準備

```
just py-venv     # python/.venv(Python 3.12 以上、pyarrow・numpy・pytest・pandas)
just py-test     # 拡張モジュールをビルドして pytest(ヘッドレスとアプリ内の 2 経路に同じテスト)
just py-demo     # factory2 を開いて編集・Undo・保存・Python プラグインまで通す
```

拡張モジュールは `cargo build -p daidalos-py` で作り、`python/daidalos/_native.abi3.so` に置く。ビルドに使う Python は `.cargo/config.toml` の `PYO3_PYTHON`(`python3.12`)。

## API

- `dd.open(path, plugin_dirs=())` / `dd.new()` / `dd.active()`(アプリ内)→ `Document`。`doc.save()`
- `doc.query(kind)`: component 名(`Section`)か種類名(`Beam`)。内部は `Document::to_arrow` の `RecordBatch`
  - `.where(span__gte=8, edge=True)`: 接尾辞 `eq ne gt gte lt lte in`(なしは `eq`)。Arrow の compute で絞る
  - `.span` / `["span"]`: numpy 配列(null を含む列は masked array)。`.ids`、`len()`、`.to_arrow()`、`.to_pandas()`、`.to_polars()`
  - 種類名のクエリは全 component の列を `id` でつなぐ。`TypeRef` のタイプ要素の component は継承する(`get_inherited` と同じ)
  - `for b in query`: 1 件ずつ `Element`(`id` `kind` `name` と列の属性)
- `doc.transaction(name)`: `with` を抜けると `py.tx`(`Source::Python`)で 1 つの Undo。例外なら何も変えない。`tx.set(e, section="H-300×150")`、`tx.count`
- `doc.run(id, **args)` / `dd.run(...)`: 登録済みコマンドを `Host::execute` で実行。ジョブになるものは `Job`
- `doc.undo()` / `redo()` / `undo_len` / `redo_len`、`doc.selection` / `doc.select(...)`、`doc.oplog()`、`doc.commands`
- `dd.ChangeSet(label)`: `cs.set(e, section=...)`、`cs.diff(doc)`(適用前の差分)、`doc.apply(cs)`
- `Job`: `wait()`、`changes()`(確認)、`apply()`(1 つの Undo)、`discard()`、`cancel()`
- `@dd.command(id, title, workspace=, group=, when=, undo=)`: 関数 `f(ctx, 引数...)` を登録。引数は型ヒント(`str float int bool`)から作る。パレットとリボン(`ribbon/<workspace>/<group>`)に並ぶ
- `@dd.optimizer(id, title)`: `dd.ChangeSet` を返す。ジョブで実行され、確認してから適用
- `@dd.panel(id)`: 宣言的 UI を返す関数の登録だけ(描画の接続は未実装)
- `dd.record(doc)`: 操作ログからコードを作る(`py.record`)。`dd.stubs.generate(doc, dir)`: 型スタブ(`py.stubs`)
- 例外: 基底 `dd.DaidalosError`、`dd.PermissionError`(宣言外の component への書き込み)、`dd.NotImplementedCommand`、`dd.ArgsError`、`dd.CommandDisabled`、`dd.UnknownCommand`

## プラグイン(`Tier::Python`)の最小例

`plugin.toml`(`plugins/acme-beam-opt/` が実例):

```toml
id = "demo.downsize"
name = "断面を下げる"
version = "0.1.0"
api = "^0.1"
tier = "python"
entry = "downsize:plugin"          # module:attr。module をプラグインのディレクトリから import する
activation = ["onCommand:demo.*"]

[permissions]
read = ["Section", "Span", "Ratio"]  # ctx に渡す表。宣言のない component は読めない
write = ["Section"]                  # 宣言のない component への書き込みは PermissionError

[[contributes.commands]]
id = "demo.downsize"
title = "断面を下げる"
```

`downsize.py`:

```python
import daidalos as dd

@dd.command("demo.downsize", "断面を下げる")
def downsize(ctx, limit: float = 0.3):
    beams = ctx.query("Beam").where(ratio__lt=limit)
    for b in beams:
        ctx.set(b, section="H-400×200")      # 適用はホストが 1 つの Undo で行う
    return f"{len(beams)} 本"
```

`read` に `rep:Load` と書くと component `Load` として読む。種類名(`Beam`)は読む component の宣言ではない(`Kind` `Name` `TypeRef` は常に渡る)。

## サンプル 4 本

`crates/daidalos-shell/samples/` に置き、アプリ内コンソールのサンプル選択から実行できる(`doc` と `dd` が入っている)。

1. `01_query.py` クエリと集計
2. `02_transaction.py` トランザクションで変更(1 つの Undo)
3. `03_command.py` コマンドを登録(パレットと工場ワークスペースのリボンに出る)
4. `04_selection.py` 選択への処理

## 性能(手元、debug ビルドの `[profile.dev] opt-level = 2`)

| 項目 | 目標 | 実測 |
|---|---|---|
| 10 万梁の `doc.query("Beam")` → numpy(全 component 結合、継承あり、キャッシュなし) | 50 ms | 58 ms(2 回目以降は 22 ms) |
| 1 万回の `tx.set` を 1 つの Tx | 200 ms | 45 ms |
| 往復(`len`、アプリ内の経路) | 2 ms | 0.006 ms |

## 未実装

別プロセスのプラグインホスト(RPC・共有メモリ・venv ごとの隔離)、Jupyter カーネル、wheel(maturin)、`@dd.panel` の描画、ジョブの進捗とキャンセルの途中通知、`doc.query(...).rep(...)`。
