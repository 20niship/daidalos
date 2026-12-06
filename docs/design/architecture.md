# アーキテクチャ

決定事項だけを書く。元は `docs/mock/ui.html` の「アーキテクチャ」ページ。

## 中心は 1 つのコマンドレジストリ

- すべての操作はコマンドレジストリを通る。リボン・コマンドパレット・コンテキストバー・右クリック・ショートカット・Python・MCP・HTTP API・CLI は、レジストリの入口にすぎない
- どの入口から呼んでも、同じ権限チェック・同じ Undo・同じ操作ログを通る(実行 → Tx → 操作ログ)
- 実装側は native(Rust)・wasm(wasmtime)・python(別プロセス)・script(Rhai)のどれでもよい

## UI の原則

- アプリを分けずにワークスペースを切り替える。リボン・パネル配置・表示スタイル・選択フィルタをワークスペース単位で持つ
- 全コマンドをパレット(Ctrl K)から呼べる。使えないものは理由付きで下位に出す
- 出すコマンドは各コマンドの `when` 条件で決める
- インスペクタは component ごとに担当プラグインがセクションを出し、提供元を常に表示する
- 重い処理はジョブにする。結果は ChangeSet で届き、確認してから適用する
- UI の操作もコマンドなので、操作ログをそのまま Python マクロにできる

## プラグイン

- manifest(`plugin.toml`)で貢献点(commands・menus・keybindings・workspaces・tools・inspectors・panels・components / rules・validators・optimizers / solvers・io・settings / l10n)を宣言する
- ホストは manifest だけを読んで UI を組み立て、コードはコマンドが初めて呼ばれたときに読み込む(遅延アクティベーション)
- ライフサイクル: 発見 → 解決(semver)→ 静的な登録 → アクティベーション → 実行(Snapshot と権限付きハンドル。書き込みは ChangeSet かコマンドだけ)→ 停止
- サードパーティの UI は宣言的なスキーマで書かせ、描画はホストが行う。自由な egui パネルは native だけ
- API は WIT と semver で固定する。権限(component 単位の読み書き・ネット・ファイル)は manifest で宣言し、宣言外は実行時に拒否する
- 同じキー・同じ component への書き込みの衝突はホストが検出して表示する。プラグインごとに実行時間・メモリ・呼び出し回数を計測し、予算超過はジョブ側に回す

## Python

- 組み込みコンソール(A)・プラグインホスト(B、別プロセス)・ヘッドレス(C、`pip install daidalos`)の 3 形態で API は 1 つ(`import daidalos as dd`)
- Python は再生成スレッドで動かさない。変更はコマンドキューに積む
- データは列で渡す(Arrow)。要素オブジェクトは必要になったときだけ作る

### M6 で決めたこと(`crates/daidalos-py`)

- **Backend の切り替え**: Python の API は 1 つの層(`python/daidalos/`)に書き、裏は `daidalos._native.Session`。`Session` の各メソッドは「`Env`(Document・Host・Context)を受け取るクロージャ」を持ち主のスレッドで実行する。持ち主はヘッドレス(`Local`、Mutex で持つ)とアプリ内(`Bridge`、チャンネルで UI スレッドへ送る。UI が毎フレーム `Console::pump` で処理)の 2 通りで、同じテストが両方を通る。別プロセスの RPC(B)は同じ `Session` の第 3 の持ち主として足せる
- **コマンドキュー**: Python スレッドは結果が返るまで待つ(GIL は手放す。60 秒でタイムアウト)。変更はすべて `daidalos_command::execute`(`Source::Python`)を通る。`doc.transaction` は `py.tx`、`dd.run` は `Host::execute`
- **Python のコマンド(`Tier::Python`)**: `PyLoader` が `plugin.toml` の `entry = "module:attr"` を import する。ホストは manifest の `read` の component だけを Arrow の表で渡し、関数が `ctx.set` で積んだ書き込みを `Exec::set_value`(manifest の `write` で権限確認)で適用する。Python 側はドキュメントを直接触らない(UI スレッドから呼ばれても自分自身を待たない)
- **ジョブ**: `@dd.optimizer` は `NativePlugin::runs_as_job` で常に `daidalos-job` に回る。結果は `Output::ChangeSet`(確認してから適用、1 つの Undo)
- **Arrow の受け渡し**: `pyo3-arrow`(arrow 60 と同じ版)で `RecordBatch` を pyarrow に渡す(Arrow C Data Interface の PyCapsule、コピーなし)
- **組み込みの CPython**: abi3-py312 で libpython にリンクし、`Python::initialize` を自分で呼ぶ(`daidalos_py::runtime`)。`sys.path` に `python/` と venv の site-packages を足し、システムの dist-packages は外す。`PYO3_PYTHON` は `.cargo/config.toml` の `[env]` で `python3.12` に固定

## コアモデル(M1 で実装済み)

| クレート | 役割 |
|---|---|
| `daidalos-units` | 単位(内部は SI)、表示書式、文字列の解析 |
| `daidalos-core` | `Document`(`bevy_ecs::World` を包む)、`ElementId`、component の登録、Tx / Undo / Redo、ChangeSet、操作ログ、Snapshot、Arrow 書き出し |
| `daidalos-dag` | 導出 component の差分再計算・循環検出・計測・予算超過の切り出し |
| `daidalos-store` | `.dai`(SQLite)の保存・読み込み・差分保存([file-format.md](file-format.md)) |
| `daidalos-geom` | 段 A・B の形状、BVH、断面、干渉(M2) |
| `daidalos-kernel` | 段 C: `Modelling` トレイト越しに SolidCore で B-rep、非同期キュー、計測(M2) |
| `daidalos-view` | カメラ・選択・断面ボックス・分離・カテゴリ表示、ビュー定義(`ViewDef`)、2D 図面(`Drawing`)と平面図の自動生成(M3) |
| `daidalos-render` | wgpu の描画: インスタンシング、MSAA、エッジ、表示スタイル、ID バッファのピッキング、カリングと LOD、2D 図面と文字、PNG 書き出し(M3) |
| `daidalos-testkit` | サンプルモデル(`factory2()`)、10 万要素のダミー工場(`dummy_factory(n)`) |
| `apps/daidalos-viewer` | winit のビューア。操作スクリプトでヘッドレスに画面を撮れる(M3) |

- 要素は bevy の Entity だが、外へは永続の `ElementId`(u64、削除しても再利用しない)だけを見せる
- 変更はすべて `Tx` を通す。1 つの Tx が 1 つの Undo。差分は変更前後の値(JSON)で持つ。commit せずに捨てた Tx は元に戻す
- 導出 component は入力から作り直せるので Undo に積まない。Undo で入力が戻れば、次の再計算で導出も戻る
- 導出の依存は今は同じ要素の中だけ。タイプ要素の変更を参照元へ伝えるのは、要素をまたぐ依存が必要になった時点で入れる
- Snapshot は今は全コピー。重くなったら列単位のコピーオンライトにする

## 依存の版の決定

- solidcraft は git 依存でタグ `v0.55.0` に固定する。計画にあった `v0.2.0` は実在するが、当時のクレートは `solvecraft-*` 名で SolidCore も `solidcraft-kernel-api` もまだなく(カーネルは truck)、計画のクレートを取り込めないため
- 上げるときは CI でスモークテスト(`crates/daidalos-kernel/tests/smoke.rs`)が通ることを確かめる
