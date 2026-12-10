# 作図・修正ツールの基盤(Revit 風)

平面図のクリックで作図・修正する仕組みは `apps/daidalos-viewer`(`src/lib.rs` の `Tool` / `ToolKind`、`src/modify.rs`、`src/tempdim.rs`)にある。
シェル(`apps/daidalos-shell`)は状態を読んで、コンテキストタブ・オプションバー・ステータスの文言を出すだけ。

## 1 つのツールの流れ

1. コマンドを **引数なし(または位置の引数なし)** で呼ぶと、`App::command_args` がツールを始める
   (例: `arch.wall` は `x1` がなければ壁ツール、`core.move` は `dx`/`dy`/`dz` がなければ移動ツール)。
   引数を渡せば従来どおり即実行(台本・Python・テストはこの形)。ツールにするコマンドは `plugin.toml` で `dialog = false` にする。
2. 平面図のクリック(`Input::Down/Up`)が `tool_click`、移動が `tool_hover` に届く。スナップは `snap_at` を通る。
3. 最後にコマンドを引数つきで `command_args` に渡す(Undo は通常どおり 1 コマンド = 1 Tx)。
4. Esc・右クリックで終了。`ToolKind` ごとに、連続して使うか(壁・複写・ドア窓)、1 回で終わるか(移動・回転)を決める。

組み込みの種別: `Wall` `Grid` `Level` `Opening(kind)` `Place(catalog)` `Modify(command)` `Pick(mode)`(引数ダイアログの「図面で指定」)。

## 宣言できるもの(`plugin.toml`)

| 欄 | 効果 |
|---|---|
| `dialog = false`(コマンド) | リボンのボタンが引数ダイアログではなくツールを始める |
| `[[contributes.commands.args]] option = true` | そのツールのオプションバーに入力欄が出る。値は `App::tool_opts` に入り、確定時のコマンド引数に足される(連続作図・オフセット・高さ・個数・間隔・複写など) |
| `ctx = true` + `when` | 選択中に「修正 \| 種類」コンテキストタブへ出る |
| `[[contributes.menus]] at = "ribbon/<ws>/<グループ>"` | リボンの置き場所 |

オプションの型は引数の `type` / `enum` / `ref`(候補)/ `default` で決まる。

## `plugin.toml` だけで足す(コード不要)

```toml
# 点をクリックしてコマンドに渡す作図ツール。command を引数なしで呼ぶとこのツールになる(ボタンは dialog = false に)
[[contributes.tools]]
command = "civil.road.point"       # 実行するコマンド
points = 2                         # クリックする点の数
args = ["x0", "y0", "x1", "y1"]    # 点 1 の x, y、点 2 の x, y ... を入れる引数名
chain = true                       # 実行後、最後の点を次の始点にして続ける(省略は false)

# スナップ対象の線分: component の start / end(どちらも [x, y])を、全要素から拾う
[[contributes.snaps]]
component = "RoadEdge"
start = "start"
end = "end"

# 一時寸法: 選択した 1 要素の from → to の距離。値を直すと command に { arg = 数値 } を渡す
[[contributes.temp_dims]]
component = "RoadEdge"
from = "start"
to = "end"
command = "civil.road.edit"
arg = "length"
```

- ツールの途中の値(オプションバー)は、コマンドの引数に `option = true` を付けると `tool_opts` で足される。
- ツールが走っている間は「配置 \| コマンド名」のコンテキストタブが出る。
- 実装は `apps/daidalos-viewer/src/decl.rs`。読み込みは `daidalos-contrib` の `Host::tool_decls / snap_decls / dim_decls`。
- 上限: スナップと一時寸法の宣言は要素を全走査する(数万要素で遅ければ component の索引に替える)。一時寸法の寸法線は線分から 0.8 m ずらして出す。
- テストや組み込みは `App::extra_decls` に同じ表を足せる(`tests/gui_ops.rs` の `plugin_toml_declarations_...`)。

## ツールを足すとき(Rust 側)

1. `ToolKind` に種別を足す(修正系なら `modify.rs` の `TOOLS` に ID と名前を足し、`wants_tool` と `modify_click` に流れを書く)。
2. `command_args` の「ツールを始める」`match` に、どの呼び方でツールになるかを足す。
3. `tool_command`(オプションバーの引数の取り先)・`tool_context`(コンテキストタブの名前)・`tool_click` を埋める。
4. テスト: `apps/daidalos-viewer/tests/gui_ops.rs` のように `command_args(id, {})` → `wclick x y` → 結果を確かめる。台本は `examples/gui/*.txt`(`wclick`・`whover`・`key`)。

## スナップ対象を足す

`snap_at`(viewer)が「線分の一覧」を作って `daidalos_arch::snap_with` / `snap_candidates`(`domains/arch/src/snap.rs`)に渡す。
壁・通り芯・`daidalos_testkit::Line` を持つ要素(梁・配管など)は自動で対象。
別の幾何を対象にするには `snap_at` の `lines` に足す(点だけなら `snap_ends`)。種類: 端点・中点・交点・直角・平行・整列・線上・極角度・直交・格子。
Tab で候補を切り替える(`snap_cycle`)。記号の描画は `snap_marker`、整列の破線は `dashed`。

## 一時寸法を足す

`tempdim::TempDimProvider` を実装して `App::add_dim_provider` で登録する。`dims(doc, selection)` が `TempDim` の一覧を返す:

- `a`/`b` 寸法線の両端(平面の座標)、`value` 今の値(m)
- `command` と `args`: 値をクリックして数値を入れたときに、選択に対して実行するコマンド。`args` の文字列 `"$v"` が `scale * 入力 + bias` で置き換わる
  (例: 開口の位置 `offset = 入力 + 幅/2` は `scale = 1, bias = 幅/2`)

組み込みは `ArchDims`(壁の長さ、開口の両側)。寸法は純粋なデータなので、将来 `plugin.toml` から宣言する形にも伸ばせる。

## コンテキストタブ

ツール中は `App::tool_context()` が「配置 \| 壁」「修正 \| 移動」などのタブ名とボタン(`tool.end` ほか)を返し、シェルの `app.rs` が
リボンの `context` に差し込む(始めたときに自動で開く)。`tool.*` の ID は `App::tool_action` が処理する。

## 未実装・今後

- 宣言ツールは点の列だけ(要素を拾う・数値入力の型は Rust 側)。一時寸法の宣言は「2 点間の距離」だけ
- 拘束(寸法ロック・EQ)、ワークプレーン、レベルの立面作成

## 動的な断面(ライブカット)

`apps/daidalos-viewer/src/livecut.rs`(状態と `core.cut`)・`domains/arch/src/cutview.rs`(2D の断面図と 3D の切り箱)・`apps/daidalos-shell/src/cut_ui.rs`(グリップ・矢印キー・プロパティ欄)。

- 断面線は `arch.sectionview`(2 点のツール。3D でも平面図でもクリックできる。オプション `depth`・`flip`・`onface` = 壁・通り芯の面で切る)。引くと、3D(左)と 2D の断面図(右)が横に並ぶ。
- 状態は `App.section_cut`(切断線)と `view.ext.cut`(奥行き・反転・水平か)。保存したビュー(`ViewKind::Section` + `ViewDef.ext.cut`)を開くと同じ状態に戻り、`live_view` が対応するビュー。
- `core.cut`: `mode` = vertical / horizontal、`x0 y0 x1 y1`、`z`、`along`(壁・通り芯の名前)、`depth`、`flip`、`move`(切断線の左法線方向・水平断面は高さ)、`save`・`name`、`export`(.dxf・.svg・.pdf)、`off`。
- 動かすたびに 3D の切り箱(`view.section`)を作り直し、2D は `cut_tick` が間引いて作り直す(ドラッグ中は 40 ms に 1 回・下書き)。確定(`cut_commit`)で精密な図にし、保存済みのビューがあれば切断位置を書き戻す(1 Undo)。
- 複数の断面は、ビューとして保存して切り替える(プロジェクトブラウザのビュー一覧)。

## モデル比較(差分)

Revit の Compare 相当。2 つの版(旧・新)の差分を、3D・2D に色分けし、一覧・統計・CSV・HTML レポートにする。差分は導出データで、文書(.dai)には書かない。

- 差分エンジン: `crates/daidalos-diff`。`compare(旧の側, 新の側, 設定) -> DocDiff { added, removed, moved, changed, unchanged, matched_by }`。要素の対応づけは 手動 → 同じ ID(同じ系列と自動判定) → 種類+名前+最近傍 → 種類+カテゴリ+近さ(改名)の貪欲法。分類は component の JSON を一般に比べる(座標を持つ component の差は移動に任せ、移動した要素の位置由来の値は無視)ので、ドメインを足しても追加の実装はいらない。許容値(移動・寸法・回転)は `DiffOpts`。旧の側は複数の文書(フロアごとの .dai)を取れる(鍵は `key(文書番号, ID)`)。統計は `stats(&diff, GroupBy::Kind | Category | Level)`、CSV は `csv`・`stats_csv`。
- 表示: `apps/daidalos-viewer/src/diff.rs`。`App::diff_start(旧の文書の並び, 名前, 設定)`・`diff_end`・`diff_select(要素, Focus)`。3D は `Scene` の色(`SceneItem::tint`、不透明度 1 未満は半透明の別バケットで描く)と、旧位置・削除のゴースト(旧版の形状を `geom.library` に写す。ID は `ghost_id`)、2D は `compose_plan` が、今の図の色を差し替えて旧版の図(旧位置・削除)と矢印・距離を足す。表示モードは 色分け・旧のみ・新のみ・重ね合わせ・左右分割・スワイプ(2D)。
- 画面: `apps/daidalos-shell/src/diff_ui.rs`(ダイアログ・差分パネル(変更点・統計・表示)・凡例・プロパティの「比較」グループ)。コマンドは `io.diff`・`io.diff.end`・`io.diff.csv`・`io.diff.report`(`domains/core-io/plugin.toml`、リボンの「交換」)。
- 旧版の入手: 別の .dai(複数可)・今のスナップショット・Undo 履歴の N 手前(`Document::snapshot_back`)・保存済みの版(ディスク)。
- 台本・画面確認: `examples/gui/diff_1.txt`(`diff <動詞>`)。素材は `DAIDALOS_DIFF_OUT=<dir> cargo test -p daidalos-viewer --test diff` が住宅の旧・新・フロア別の .dai を書き出す。
- 上限: 3D のスワイプ・左右分割は未対応(2D のみ)。重量の数量は材料の密度を持たないので出さない(延長・面積・体積)。形状の数量は外接箱とメッシュ体積による近似。

## ギズモ(移動・回転)と選択の強調

選択した要素の基準点(外接箱の中心)に、3D・平面図・断面図でギズモが出る。実装は `crates/daidalos-view/src/gizmo.rs`(数学の純関数)と
`apps/daidalos-viewer/src/gizmo.rs`(入力・コマンド呼び出し・描画)。台本は `examples/gui/gizmo_*.txt`(`gz` 行、下記)。

- 操作: W 移動 / E 回転(mech・struct のワークスペースの E は各自のコマンド。ビュー左上のボタンで切替) / L ワールド・ローカル。
  ドラッグ中: Ctrl 増分スナップ(0.1 m・15°)、Tab で距離・角度の数値入力(数字・`.`・`-`、Enter で確定)、Esc 取消。
  端点・交点などの既存スナップ(F3)は XY の移動に効く。離すと 1 コマンド(連動の Tx も 1 つにまとめ、Undo 1 回)。
- 回転は Z まわりだけ(`Transform` が `rotation_z` しか持たないため。X・Y のリングは薄く出すだけで掴めない)。
- 強調: 選択 = 橙(太い輪郭 + 半透明の塗り)、ホバー = 水色、連鎖選択で足された要素 = 紫。Tab(ドラッグしていないとき)でカーソルに重なる候補を順に選ぶ。
  Shift / Ctrl+クリックで追加・解除、窓・交差の矩形選択、右クリックの「同じ種類をすべて選択」。

### `[[contributes.move_handlers]]`

種類ごとに、ドラッグ確定で呼ぶコマンドを差し替える。無い種類は `core.move` / `core.rotate`。

```toml
[[contributes.move_handlers]]
kind = "Pipe"            # Kind の名前か component 名。文字列でも配列でもよい
move = "mep.move"        # 引数は core.move と同じ(dx dy dz、m)。現在の選択に対して実行する
rotate = "mep.rotate"    # 省略可。引数は core.rotate と同じ(angle 度・cx cy は回転の中心、反時計回りが正)
```

選択が複数の種類にまたがるときは分けず 1 回だけ呼ぶ。宣言のある種類を含めば、その最初のハンドラ(選択の並び順)を使い、
どれも無ければ `core.move`。`rotate` が無いハンドラの回転は `core.rotate`。解決は `daidalos_contrib::resolve_handler`。

### ドライラン(ドラッグ中のプレビュー)

コマンドを毎フレーム実行しない。ハンドラの引数に `dry_run`(boolean)が宣言されているときだけ、約 60 ms 間隔で
同じ引数に `dry_run = true` を足して呼ぶ(宣言が無いコマンドは呼ばず、選択要素だけのゴーストに戻る。実行して壊すのを防ぐため)。
`dry_run = true` のときコマンドは文書を変えず、次の JSON を返す:

```json
{"moved": [{"id": 12, "delta": [dx, dy, dz]}], "added": [...], "removed": [id, ...]}
```

`moved` の要素ごとの移動量でゴースト(3D は外接箱、2D は図形)を描く。`added`・`removed` は件数だけ読む(描画は未対応)。
形が違えば無視して選択要素のゴーストにする。

### `[[contributes.select_expanders]]`(連鎖選択)

```toml
[[contributes.select_expanders]]
kind = "Pipe"
command = "mep.select.connected"   # 現在の選択に対して実行し、結果 {"ids": [id, ...]} を新しい選択にする
title = "つながっている配管を選択"     # 省略可
```

ダブルクリックと、右クリックの「つながっているものを選択」(宣言があり、コマンドが登録されているときだけ出る)で呼ぶ。
コマンドが無い・失敗したときは何もしない。最初の要素は選択色、足された要素は紫で強調する。

### 数値の位置・向き

`core.place`(`x`・`y`・`z` m、`rz` 度。指定した欄だけ絶対値で置く)。インスペクタの「位置・向き」欄が呼ぶ。
機械の部品(`Part`)は `mech.move` / `mech.rotate`(`Transform` を足して書く。`move_handlers` で宣言済み)。

### 台本の `gz` 行(`App::run_line`)

`gz mode move|rotate` / `gz space world|local` / `gz ctrl on|off` / `gz <3|2> <x|y|z|xy|yz|zx|free|rz> <dx> <dy> <dz|度> [hold]` / `gz up`。
3 は 3D、2 は平面図・断面図。`hold` を付けるとドラッグしたまま止める(ゴーストの確認用)。
