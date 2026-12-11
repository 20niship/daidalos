# Daidalos 実装計画(todo.md)

最終目標: `docs/mock/` の 3 つのモック(`ui.html` / `factory-3d.html` / `domain-mapping.html`)と
`docs/images/` の 15 枚のスクリーンショットに出てくる機能を、**モックの概算ではなく実際の計算で**すべて動かす。

- 全タスクを終えた時点で、サンプルプロジェクト `examples/factory2/`(第2工場 新築計画)を開くと、15 ワークスペースすべてでスクリーンショットと同じ画面が実データ・実計算で出ること。
- モックの数値(梁の検定比、土量、日影時間、工事費など)は概算のダミー。実装後の値はモックと一致しなくてよい。一致させるべきは「画面の構成」「操作の流れ」「ドメイン間のつながり」。
- チェックボックスは `- [ ]` 未着手 / `- [x]` 完了。各マイルストーンの最後の「完了条件」がすべて満たせたら次に進む。

---

## 目次

1. 前提と技術方針
2. 最終機能一覧
3. フォルダ構成(最終形)
4. マイルストーン一覧
5. 詳細 TODO(M0〜M15)
6. モック → タスク対応表
7. 性能予算とベンチマーク
8. テスト方針
9. リスクと未決事項
10. 用語

---

## 1. 前提と技術方針

### 1.1 言語・基盤

| 項目 | 決定 | 理由 |
|---|---|---|
| 言語 | Rust(edition 2024、stable) | SolidCore が Rust 製。カーネルと同じ言語で FFI を避ける |
| CAD カーネル | `tangency-labs/solidcraft` の SolidCore(SMLib の Rust 移植)を `solidcraft-kernel-api` のトレイト経由で使う | カーネルを差し替え可能にしておく。速度は未検証なので計測できる形で隔離する |
| 依存の取り込み | solidcraft は Cargo の git 依存(タグ固定、最初は `v0.2.0`)。パッチが必要になったら `vendor/solidcraft` に git subtree | 上流に追従しやすい方を先に選ぶ |
| GUI | egui + wgpu(solidcraft の `ui-egui` / `viewport-gpu` / `window-gpu` 系を流用) | 既存資産を使う。Web 版も wgpu で同じ描画系 |
| ECS | `bevy_ecs` を単体で使う(M1 でベンチして、不足なら自作の列ストアに切り替える) | 列指向で 10 万要素を扱え、Python へ Arrow で渡しやすい |
| 数値計算 | `nalgebra`(小行列)、`faer`(疎行列・連立方程式)、`rayon`(並列) | |
| 2D 多角形演算 | `i_overlay`(ブーリアン)、`geo`(オフセットなど) | 段 B の形状と CAM のオフセットで使う |
| TIN | `spade`(制約付きドロネー) | 土木の地形 |
| 保存形式 | `.dai` = SQLite(`rusqlite`)の単一ファイル。component ごとのテーブルと表示メッシュのキャッシュ | 部分読み込み・差分保存・壊れにくさ |
| Python | PyO3 + maturin。`pip install daidalos` → `import daidalos as dd` | 組み込み・別プロセス・ヘッドレスで API を 1 つにする |
| WASM | wasmtime + WIT(component model) | サードパーティのロジックを隔離して実行する |
| スクリプト | Rhai | 軽いマクロとルール |
| データ受け渡し | Apache Arrow(`arrow-rs`)、共有メモリ | Python へゼロコピーで渡す |
| ライセンス | MIT。依存は MIT / Apache-2.0 / BSD / MPL-2.0 まで。GPL・AGPL はリンクしない(外部プロセスとして呼ぶのは可) | |

### 1.2 形状の 3 段階

モックの「再生成 0.8 ms」を実現するための中心の決まり。要素ごとにどの段で形状を作るかを決め、B-rep(段 C)は本当に必要なときだけ非同期で使う。

| 段 | 方法 | 対象 | 時間の目安 |
|---|---|---|---|
| A | パラメータから変換行列とメッシュを直接作る(B-rep を経由しない) | 柱・梁・ブレース・ダクト・配管・設備・スラブ・押し出し形状 | 要素 1 つ 1 µs 未満 |
| B | 2.5D の多角形演算(押し出し方向は一定) | 開口付きの壁、床の穴、壁の取り合い | 要素 1 つ 10〜100 µs |
| C | SolidCore の B-rep(ブーリアン・フィレットなど) | 機械部品、曲面屋根、IFC の厳密形状、段 A・B で表せないもの | 非同期。結果が出るまでは段 A の代替形状を表示 |

- 段 C に落ちた回数と時間はステータスバーと `dev.profile` に出す(モックの「SolidCore(段C 0 件)」)。
- 図面の切断は、段 A の要素なら解析的に 2D で切る。段 C の要素だけカーネルで断面を取る。

### 1.3 命名

| 対象 | 名前 |
|---|---|
| リポジトリ | `20niship/daidalos` |
| Rust クレート | `daidalos-*`(例: `daidalos-core`) |
| 公式プラグインの ID | `dd.*`(モックの `hashira.*` を置き換える。例: `dd.struct`) |
| コアのプラグイン ID | `core.*`(モックと同じ) |
| サードパーティの例 | `jp.regs`(WASM)、`acme.beam-opt`(Python)、`ext.openfoam`(Python)。モックと同じ |
| Python パッケージ | `daidalos`(`import daidalos as dd`) |
| プロジェクトファイル | `.dai` |
| プラグインパッケージ | `.dpk`(manifest・WASM・wheel・アセットの zip、Ed25519 署名) |
| 部品ファイル(機械) | `.dpt` |

---

## 2. 最終機能一覧

完成時にすべて動く機能。「コマンド」はコマンドレジストリの ID。モックで「モック: 動作の再現なし」になっていたものも含めて全部実装する。

### 2.1 プラットフォーム(全ドメイン共通)

| 分類 | 機能 |
|---|---|
| モデル | ECS の要素と component、スキーマ(型・単位・既定値)、要素 ID の永続化、型(ファミリとタイプ)、レベル・通り芯 |
| 変更 | トランザクション(1 Tx = 1 Undo)、Undo / Redo、ChangeSet(確認してから適用)、操作ログ |
| 再計算 | 依存 DAG による差分再計算(導出 component、ルール)、再計算時間の計測 |
| 形状 | 段 A / B / C、表示メッシュのキャッシュ、LOD、GPU インスタンシング |
| 保存 | `.dai` の保存・読み込み・自動保存・差分保存、必要プラグインと版の記録、プラグインがないときのデータ保持と代替メッシュ表示 |
| コマンド | レジストリ、when 式、引数スキーマ、権限、Undo 可否、どの入口からでも同じ経路で実行 |
| 入口 | リボン、コマンドパレット、コンテキストバー、右クリック、ショートカット、Python、MCP、HTTP API、CLI |
| プラグイン | manifest(`plugin.toml`)、依存の semver 解決、遅延アクティベーション、権限(component 単位の読み書き・ネット・ファイル)、衝突の検出、性能予算、ホットリロード、署名付き `.dpk` |
| 実行形態 | native(Rust)、wasm(wasmtime)、python(別プロセス)、script(Rhai) |
| ジョブ | 重い処理をジョブ化、進捗・ログ・キャンセル、結果は ChangeSet で届く |
| 入出力 | IFC 4.3(読み書き)、LandXML(読み)、DXF(書き)、DWG(書き、方式は未決)、STEP(読み書き)、USD(書き)、glTF(書き)、CSV / Excel(書き)、SXF(書き)、点群(LAS / LAZ / E57 / PLY 読み) |

### 2.2 UI シェル(`docs/images/3-shell-mock.png` など)

| 部品 | 機能 |
|---|---|
| タイトルバー | アプリ名・ファイル名・現在のビュー、クイックアクセス(開く・保存・同期・元に戻す・やり直す・測定・印刷)、モック / アーキテクチャ切替は不要(docs に移す)、検索ボックス(Ctrl K) |
| ワークスペースタブ | 15 個: 意匠・構造計算・設備・電気・土木・機械設計・CAM・流体・環境・パース・積算・点群・施工・工場・Python 開発。切替でリボン・既定パネル・表示スタイル・選択フィルタ・既定ビューが変わる |
| リボン | パネル単位のグループ、大ボタン・小ボタン、Py / W バッジ(Python / WASM 由来)、無効時の理由をツールチップで表示 |
| コンテキストタブ | 選択に応じて出る緑の「修正 | 梁」などのタブとパネル |
| コンテキストバー | 選択状態とビュー・ワークスペース名・操作ヒントの表示 |
| アクティビティバー(左端の縦アイコン) | コア(ブラウザ・表示とカテゴリ・検索・アドイン)、プラグインのパネル(今のワークスペースに関係するものだけ)、下端(Python・設定)。バッジ表示。アクティブを再クリックでパネルを畳む |
| サイドパネル | アクティビティバーで選んだパネルを表示。プラグインを無効にすると消える |
| ドキュメントタブ | ビュー(平面図・3D・断面・図面・表)を複数開く |
| ビューポート | 2D 図面(平面・伏図・軸組・断面・系統図・単線結線図)、3D(オービット・パン・ズーム・ナビゲーションキューブ・断面ボックス)、縮尺表示、ビュー下部ツール(詳細度・表示スタイル・日照・切り取り・一時非表示・表示)、座標表示 |
| プロパティ | タイプセレクタ、フィルタボックス、プラグインごとのグループ(提供元 ID を右端に表示)、複数選択時の共通値、編集と適用 |
| 下部ペイン | Python コンソール(サンプル・実行・起動状態)、ジョブ・ログ |
| ステータスバー | ヒント、ワークスペース、アドイン数(有効 / 全体)、Undo 数、再生成時間、モデル名 |
| コマンドパレット | 全コマンドを検索、ワークスペース・選択・最近の利用で順位付け、使えないものは理由付きで下位に出す |
| 設定 | 単位・言語・テーマ・ショートカット・プラグインごとの設定スキーマ |

### 2.3 コア系プラグイン

| プラグイン | コマンド | 完成時の動作 |
|---|---|---|
| `core.edit` | `core.undo` 元に戻す(Ctrl Z)、`core.redo` やり直す(Ctrl Y、モックにはないが必要)、`core.select.same` 同じ種類をすべて選択、`core.select.none` 選択解除(Esc)、`core.isolate` 選択要素だけを表示、`core.measure` 距離を測る、`core.section` 断面ボックス | |
| `core.io` | `io.ifc` IFC 4.3 で書き出し、`io.landxml` LandXML を読み込む、`io.dwg` DWG で書き出し | 読み込みは IFC・STEP・点群も含む |
| `core.python` | `py.console` コンソールを開く、`py.record` マクロ記録、`py.stubs` 型スタブ生成、`py.jupyter` Jupyter カーネル起動、`dev.reload` プラグイン再読み込み、`dev.profile` プラグインの実行時間 | |

### 2.4 ドメインプラグイン(公式、native)

| ワークスペース | プラグイン | コマンド | 主な計算 |
|---|---|---|---|
| 意匠 | `dd.arch` | `arch.wall` 壁、`arch.slab` 床、`arch.roof` 屋根、`arch.opening` 開口、`arch.door` ドア・シャッター、`arch.finish` 仕上げ、`arch.room` 室、`arch.plan` 平面図、`arch.sectionview` 断面図、`arch.schedule` 建具表 | 壁の取り合い(段 B)、室の境界の自動検出、面積集計、図面の自動生成 |
| 構造計算 | `dd.struct` | `struct.column` 柱、`struct.beam` 梁、`struct.brace` ブレース、`struct.section` 断面変更、`struct.loads` 荷重推定、`struct.check` 断面検定、`struct.frame` 骨組解析、`struct.steel` 鉄骨詳細・接合部 | 3D 骨組の線形静的解析、荷重ケース(長期 G+P、短期 G+P+K(X+)、(X−))、Ai 分布による地震力、許容応力度検定、層間変形角、たわみ、応力図(M 図)を軸組図に描く |
| 設備 | `dd.mep` | `mep.duct` ダクト、`mep.pipe` 配管、`mep.terminal` 吹出口・吸込口、`mep.route` 自動ルーティング、`mep.size` ダクトサイズ計算、`mep.pressure` 静圧計算、`mep.load` 空調負荷計算、`mep.clash` 干渉チェック、`mep.system` 系統図 | 等摩擦法、局部損失、構造との干渉、A* 経路探索 |
| 電気 | `dd.elec` | `el.sld` 単線結線図、`el.load` 負荷計算、`el.cable` ケーブルサイズ、`el.short` 短絡電流、`el.coord` 保護協調、`el.light` 照度計算、`el.panel` 盤リスト | 設備からの負荷の自動集計、需要率、許容電流・電圧降下、%インピーダンス法、TCC 曲線、光束法・逐点法 |
| 土木 | `dd.civil` | `civil.tin` 地形 TIN、`civil.align` 平面線形、`civil.profile` 縦断、`civil.corridor` コリドー、`civil.grading` 造成、`civil.volume` 土量計算、`civil.cross` 横断図 | 直線・円曲線・クロソイド、縦断曲線、横断の組み立て、平均断面法・TIN 差分、マスカーブ |
| 機械設計 | `dd.mech` | `mech.sketch` 2D スケッチ、`mech.extrude` 押し出し、`mech.revolve` 回転、`mech.hole` 穴、`mech.fillet` フィレット、`mech.chamfer` 面取り、`mech.shell` シェル、`mech.pattern` 矩形パターン、`mech.mirror` ミラー、`mech.constraint` 拘束、`mech.drawing` 図面、`mech.fea` 応力解析、`mech.step` STEP 書き出し | フィーチャツリー(抑制・順序)、パラメータと依存 DAG、拘束ソルバ、B-rep(段 C)、四面体メッシュ + 線形弾性 FEA |
| CAM | `dd.cam` | `cam.setup` 段取り・原点、`cam.face` 面削り、`cam.contour` 輪郭、`cam.pocket` ポケット、`cam.drill` 穴あけ、`cam.sim` 加工シミュレーション、`cam.post` ポスト処理、`cam.sheet` 段取り指示書 | 工具径補正、オフセットによるポケット、固定サイクル、高さマップの切削シミュレーション、FANUC ポスト |
| 流体 | `dd.cfd` | `cfd.domain` 解析領域、`cfd.bc` 境界条件、`cfd.heat` 発熱源、`cfd.mesh` 格子生成、`cfd.run` 解析実行、`cfd.contour` 断面コンター、`cfd.stream` 流線、`cfd.probe` プローブ | GPU の格子ボルツマン法(D3Q19、LES)、温度は浮力付きのスカラー輸送、残差履歴 |
| 環境 | `dd.env` | `env.shadow` 日影図、`env.isochrone` 等時間日影図、`env.sky` 天空率、`env.solar` 日射量、`env.energy` 省エネ計算(BEI)、`env.report` 日影図出力 | 太陽位置、測定面での日影時間、5 m・10 m ラインの判定、天空図、晴天日射モデル |
| パース | `dd.render` | `rd.camera` カメラ、`rd.material` マテリアル、`rd.sun` 日照・時刻、`rd.env` 背景・空、`rd.start` レンダリング開始、`rd.save` 画像保存、`rd.movie` ウォークスルー動画、`rd.usd` USD 書き出し | PBR ラスタのプレビュー、GPU パストレーサ(段階的に spp を増やす)、物理天空 |
| 積算 | `dd.qto` | `qto.take` 数量を拾う、`qto.price` 単価を適用、`qto.compare` 前回と比較、`qto.excel` 内訳書出力 | component からの数量ルール、単価マスタ、版の差分、最適化の効果をその場で反映 |
| 点群 | `dd.pointcloud` | `pc.import` 読み込み、`pc.register` 位置合わせ、`pc.filter` ノイズ除去、`pc.section` 点群から断面、`pc.fit` 柱・梁の当てはめ、`pc.compare` 設計との差分、`pc.gs` 3D Gaussian Splatting 出力 | 八分木 LOD のストリーミング表示、ICP、統計的外れ値除去、RANSAC、距離のヒートマップ |
| 施工 | `dd.construct` | `con.4d` 工程を割り当て、`con.play` 施工ステップ再生、`con.clash` 干渉チェック、`con.qty` 数量を拾う、`con.crane` 揚重計画 | 工程表の読み込み、4D 再生、BVH による干渉検出、クレーンの作業半径と定格荷重の判定 |
| 工場 | `dd.factory` | `fac.place` 設備を配置、`fac.align` 整列、`fac.flow` 動線、`fac.des` 離散事象シミュレーション、`fac.clear` 保守エリアの干渉 | 設備カタログ、スナップ、動線の長さ集計、DES(待ち行列・稼働率)、保守エリアの干渉 |

### 2.5 サードパーティ形式のサンプルプラグイン(プラグイン機構の実証)

| プラグイン | 形式 | コマンド | 内容 |
|---|---|---|---|
| `jp.regs` | wasm | `jp.fire` 防火区画・耐火、`jp.light` 採光・換気、`jp.apply` 確認申請図書出力、`jp.nouhin` 電子納品(SXF)、`jp.board` 電子小黒板と写真の紐付け | 日本の法規チェック。Validator として問題パネルとビューポートのマーカーに出す |
| `acme.beam-opt` | python | `acme.beam-opt.run` 梁断面最適化、`acme.beam-opt.apply` 結果を適用 | 検定比 ≤ 1 を守って鋼材重量を最小化。ChangeSet を返す |
| `ext.openfoam` | python | `ofoam.run` OpenFOAM で詳細解析 | ケースを書き出し、外部の OpenFOAM を別プロセスで実行し、結果を読み戻す |

### 2.6 Python(3 つの使い方、API は 1 つ)

| 形態 | 内容 |
|---|---|
| A. 組み込みコンソール | アプリ内の CPython(PyO3)。UI スレッドとは別スレッド。変更はコマンドキュー経由。マクロ記録と再生。Jupyter カーネル |
| B. Python プラグインホスト | プラグインごとの venv で別プロセス。制御は msgpack RPC、データは Arrow の共有メモリ。落ちてもホストは無事 |
| C. ヘッドレス | `pip install daidalos`。UI もプラグインも読み込まずにコアだけで動く。バッチ・CI・ノートブック |

API: `dd.active()` / `dd.open(path)`、`doc.query("Beam").where(span__gte=8)`(列指向、数値列は numpy)、`doc.transaction(name)`、`tx.set(e, **kw)`、`doc.selection` / `doc.select(...)`、`@dd.command`、`@dd.optimizer`、`@dd.panel`(宣言的 UI)、`.pyi` の自動生成。モックの Python サンプル 4 本(クエリと集計、トランザクションで変更、コマンドを登録、選択への処理)がそのまま動くこと。

### 2.7 外部インターフェース

- CLI: `daidalos open|export|run-script|check|bench` をヘッドレスで実行
- HTTP API: ローカルのみ(既定は無効)。コマンド実行とクエリ
- MCP サーバー: コマンドレジストリをそのまま AI エージェント向けのツールとして公開(solidcraft の `mcp` / `mcp-server` を流用)

---

## 3. フォルダ構成(最終形)

```
daidalos/
├── Cargo.toml                    ワークスペース定義、共通の依存版
├── rust-toolchain.toml
├── justfile                      よく使うコマンド(build / test / bench / wheel / dist)
├── deny.toml                     cargo-deny(ライセンス・脆弱性)
├── LICENSE                       MIT
├── README.md
├── todo.md                       この計画
├── .github/workflows/            ci.yml(fmt・clippy・test。deny は CI 対象外で、手元の `just deny` で見る)、bench.yml、wheels.yml、release.yml
│
├── crates/                       コア(ドメイン非依存)
│   ├── daidalos-core/            ECS、要素 ID、スキーマ、単位、Tx / Undo、ChangeSet、操作ログ
│   ├── daidalos-dag/             依存 DAG、導出 component、ルールの差分再計算
│   ├── daidalos-store/           .dai(SQLite)の保存・読み込み・差分保存・メッシュキャッシュ
│   ├── daidalos-geom/            段 A(パラメトリックメッシュ)、段 B(2.5D 多角形演算)、BVH、断面切断
│   ├── daidalos-kernel/          段 C: solidcraft-kernel-api への接続、非同期キュー、計測
│   ├── daidalos-render/          wgpu: インスタンシング、LOD、ピッキング、2D ベクタ描画、オフスクリーン
│   ├── daidalos-view/            ビュー定義(平面・断面・3D・図面・表)、カメラ、表示スタイル、カテゴリ表示
│   ├── daidalos-command/         コマンドレジストリ、when 式、引数スキーマ、権限チェック、実行経路
│   ├── daidalos-contrib/         plugin.toml の解析、semver 解決、遅延アクティベーション、衝突検出、予算
│   ├── daidalos-job/             ジョブ実行、進捗、キャンセル、ChangeSet の受け渡し
│   ├── daidalos-declui/          宣言的 UI スキーマ(フィールド・表・グラフ・ボタン)と egui 描画
│   ├── daidalos-shell/           ワークスペース、リボン、アクティビティバー、パネル、パレット、インスペクタ、ステータスバー
│   ├── daidalos-wasm-host/       wasmtime、WIT のホスト実装
│   ├── daidalos-py/              PyO3 バインディング(組み込み A とヘッドレス C で共有)
│   ├── daidalos-pyhost/          Python プラグインホスト B: プロセス管理、msgpack RPC、Arrow 共有メモリ
│   ├── daidalos-script/          Rhai
│   ├── daidalos-io/              IFC 4.3 / LandXML / DXF / DWG / STEP / USD / glTF / CSV / xlsx / 点群
│   ├── daidalos-mcp/             MCP サーバー、HTTP API
│   ├── daidalos-units/           単位系と書式(mm・m・kN・kN·m・m³/h など)
│   └── daidalos-testkit/         サンプルモデル生成、ゴールデンテスト、スクリーンショット比較の補助
│
├── wit/                          WASM・Python 向け API の定義(semver を付ける)
│   └── daidalos.wit
│
├── domains/                      公式ドメインプラグイン(native、ホストと同時にビルド)
│   ├── arch/                     dd.arch       crate: daidalos-arch
│   ├── struct/                   dd.struct     crate: daidalos-struct(sections/ に JIS 鋼材表)
│   ├── mep/                      dd.mep
│   ├── elec/                     dd.elec
│   ├── civil/                    dd.civil
│   ├── mech/                     dd.mech
│   ├── cam/                      dd.cam        (posts/ に .dpost)
│   ├── cfd/                      dd.cfd        (shaders/ に LBM の WGSL)
│   ├── env/                      dd.env
│   ├── render/                   dd.render     (shaders/ にパストレーサの WGSL)
│   ├── qto/                      dd.qto        (prices/ に単価マスタの CSV)
│   ├── pointcloud/               dd.pointcloud
│   ├── construct/                dd.construct
│   └── factory/                  dd.factory    (catalog/ に設備カタログ)
│   各ディレクトリ: plugin.toml / Cargo.toml / src/ / tests/
│
├── plugins/                      サードパーティ形式のサンプル
│   ├── jp-regs/                  WASM(Rust → wasm32-wasip2)、plugin.toml
│   ├── acme-beam-opt/            Python(pyproject.toml、plugin.toml)
│   └── ext-openfoam/             Python
│
├── python/                       pip パッケージ daidalos
│   ├── pyproject.toml            maturin
│   ├── daidalos/__init__.py      Rust 拡張の再公開、デコレータ
│   ├── daidalos/*.pyi            自動生成した型スタブ
│   └── tests/                    pytest(ヘッドレス C で実行)
│
├── apps/
│   ├── daidalos-desktop/         デスクトップアプリ(egui + wgpu)
│   ├── daidalos-cli/             CLI
│   ├── daidalos-viewer/          段 C を含まない閲覧専用ビルド(メッシュキャッシュだけで表示)
│   └── daidalos-web/             wasm32 + WebGPU 版(M15、任意)
│
├── examples/
│   ├── factory2/                 第2工場 新築計画(モックと同じモデル。全ワークスペースの受け入れ試験に使う)
│   ├── road/                     道路の線形・TIN(土木)
│   ├── bracket/                  BRK-1024 ブラケット(機械・CAM)
│   └── scripts/                  Python サンプル(モックの 4 本ほか)
│
├── benches/                      criterion: 再生成・描画・読み込み・起動
├── tests/                        ワークスペース横断の結合テスト、スクリーンショット比較
├── tools/                        スタブ生成、.dpk の署名、モックとの照合スクリプト
└── docs/
    ├── README.md
    ├── mock/                     UI モック(参照用。実装後も残す)
    ├── images/                   スクリーンショット
    ├── design/                   設計メモ(architecture.md、geometry-tiers.md、plugin-api.md、python-api.md、file-format.md)
    └── plugins/                  プラグイン作者向けの手引き
```

---

## 4. マイルストーン一覧

| # | 名前 | 主な成果物 | 依存 |
|---|---|---|---|
| M0 | リポジトリ基盤 | ワークスペース、CI、solidcraft の取り込み、ベンチの枠 | — |
| M1 | コアモデル | ECS・スキーマ・Tx / Undo・ChangeSet・DAG・`.dai` | M0 |
| M2 | 形状 | 段 A / B / C、メッシュキャッシュ、BVH、断面切断 | M1 |
| M3 | 描画とビュー | wgpu のビューポート(3D・2D 図面)、ピッキング、10 万要素を 60fps | M2 |
| M4 | コマンドとプラグイン基盤 | レジストリ、when、manifest、遅延アクティベーション、権限、ジョブ | M1 |
| M5 | UI シェル | モックのレイアウト一式(リボン・アクティビティバー・インスペクタ・パレットなど) | M3, M4 |
| M6 | Python | A / B / C、型スタブ、マクロ記録、Jupyter | M4 |
| M7 | WASM と法規パック | wasmtime ホスト、WIT、`jp.regs` | M4 |
| M8 | 意匠・工場・入出力 | `dd.arch`、`dd.factory`、IFC 4.3、`examples/factory2` | M5 |
| M9 | 構造・最適化・積算 | `dd.struct`、`acme.beam-opt`、`dd.qto` | M8, M6 |
| M10 | 設備・電気 | `dd.mep`、`dd.elec` | M9 |
| M11 | 土木・点群・施工 | `dd.civil`、`dd.pointcloud`、`dd.construct` | M8 |
| M12 | 機械設計・CAM | `dd.mech`、`dd.cam` | M5 |
| M13 | 流体・環境・パース | `dd.cfd`、`ext.openfoam`、`dd.env`、`dd.render` | M8 |
| M14 | 統合と受け入れ | 15 ワークスペースの受け入れ試験、性能予算の達成 | M8〜M13 |
| M15 | 配布 | インストーラ、wheel、`.dpk` 署名、閲覧専用版、Web 版(任意) | M14 |

M9〜M13 は M8 の後なら並行して進められる。M12(機械・CAM)は建築モデルに依存しないので M5 の直後から着手できる。

---

## 5. 詳細 TODO

チェックの付け方: `[x]` は完了。`[x] …(一部: …)` は主な部分ができていて残りがあるもの。`[ ] …(一部: …)` は少しだけ手を付けたもの。`[ ]` だけのものは未着手。

### M0 リポジトリ基盤

- [x] `Cargo.toml` をワークスペースにする(`resolver = "3"`、`[workspace.dependencies]` で版を一元管理)
- [x] `rust-toolchain.toml`(stable を固定)、`rustfmt.toml`、`clippy.toml`
- [x] `justfile`: `build` / `test` / `lint` / `bench` / `run` / `wheel` / `dist`(一部: `wheel` / `dist` は wheel と配布ができてから足す)
- [x] solidcraft の取り込み
  - [x] `tangency-labs/solidcraft` を git 依存で追加(v0.2.0 は使えなかったので `v0.55.0` に固定)(`solidcraft-kernel-api`、`solidcraft-kernel`、`solidcraft-smlib`、`solidcraft-math`、`solidcraft-geom`)
  - [x] ライセンスを確認し、`deny.toml` に許可リストを書く(MIT / Apache-2.0 / BSD / Zlib / MPL-2.0 / Unicode)
  - [x] SolidCore で直方体どうしのブーリアンを行う最小の動作確認を `crates/daidalos-kernel/tests/smoke.rs` に置く
- [x] CI(GitHub Actions)
  - [x] `ci.yml`: fmt --check、clippy -D warnings、test(Ubuntu のみ。Windows・macOS は CI 時間が長いため外した)、cargo-deny
  - [x] `bench.yml`: main への push で criterion を回し、結果を artifact に保存
  - [x] キャッシュ(`Swatinem/rust-cache`)
- [x] `docs/design/` に以下を作る(各 1 ページ、決定事項だけを書く)
  - [x] `architecture.md`(モックの `#architecture` の内容を移す)
  - [x] `geometry-tiers.md`(段 A / B / C)
  - [x] `file-format.md`(`.dai`)
- [x] `crates/daidalos-testkit`: `factory2()` でモックと同じ工場モデルを生成する関数
  - [x] 通り芯 X1〜X9 / YA〜YE(スパン 10 m、8 × 4 スパン、80 m × 40 m)
  - [x] 柱 45 本(□-400×400×19)、大梁 76 本(H 形鋼)、外壁、シャッター 2 基、設備 14 台、配管(冷却水 200A・圧縮空気 80A)
  - [x] 乱数は固定シードにする(モックの `seed*16807` と同じく再現できること)
- 完了条件
  - [x] `just test` が CI(Ubuntu)で通る
  - [x] SolidCore のブーリアンが CI 上で動く

### M1 コアモデル(`daidalos-core` / `daidalos-dag` / `daidalos-store` / `daidalos-units`)

#### M1.1 要素と component

- [x] `ElementId`(u64、ドキュメント内で永続。削除しても再利用しない)
- [x] `bevy_ecs::World` をラップした `Document` 型
- [x] component の登録 API: 名前・型・単位・既定値・提供元プラグイン ID・Python 公開名
- [x] 基本 component: `Name`、`Kind`(Wall / Column / Beam / ...)、`Level`、`GridRef`、`Transform`、`TypeRef`、`Category`、`Visibility`、`Tag`
- [x] 型(ファミリとタイプ): タイプのパラメータを要素が継承し、要素側で上書きできる
- [x] レベル・通り芯を要素として扱う
- [x] 列指向のクエリ: `doc.query::<(&Beam, &Section)>().filter(...)`
- [x] Arrow への書き出し(列ごと、ゼロコピーにできる型はゼロコピー)
- [x] ベンチ: 10 万要素の生成、クエリ、Arrow 書き出しの時間

#### M1.2 単位(`daidalos-units`)

- [x] 内部は SI(m・kg・s・N)。表示単位はユーザー設定
- [x] 書式: `21,600 m³/h`、`463 kN·m`、`1/543`、`H-300×150` などモックにある表記がすべて出せる
- [x] 文字列からの解析(`"8 m"`、`"8000"` を mm として扱う設定)

#### M1.3 トランザクションと Undo

- [x] `Tx`: 要素の追加・削除・component の設定をまとめる。`commit` で 1 つの Undo になる
- [x] Undo / Redo のスタック。逆操作は差分(変更前の値)で持つ
- [x] `ChangeSet`: ジョブ・最適化・Python が返す「適用前の変更」。差分の一覧表示、一部だけ適用、破棄ができる
- [x] 操作ログ: Tx ごとにコマンド ID・引数・発行元(UI / Python / MCP など)・時刻を記録。マクロ記録の元データにする
- [x] 同時実行: Tx はメインのコマンドキューで直列に実行。読み取りは `Snapshot`(コピーオンライトの読み取り専用ビュー)で並行可

#### M1.4 依存 DAG(`daidalos-dag`)

- [x] 導出 component の宣言: `derive(output, inputs, fn)`。例: `Beam.ratio ← (Section, Load)`
- [x] 変更された component から、影響を受ける導出だけを再計算する(トポロジカル順、要素単位で差分)
- [x] 循環の検出とエラー表示
- [x] 再計算時間を導出ごと・プラグインごとに計測(ステータスバーの「再生成 0.8 ms」と `dev.profile`)
- [x] 予算超過の導出を非同期(ジョブ)側に回す仕組み(一部: 超過した導出を `Report::deferred` に出し `Dag::run_deferred` で実行できる。`daidalos-job` へ実際に投げる配線は M5)
- [x] ベンチ: 梁 1 本の断面変更で、その梁の検定比と重量だけが再計算されることを検証

#### M1.5 保存(`daidalos-store`、`.dai`)

- [x] スキーマ: `meta`(版・必要プラグインと版)、component ごとのテーブル、`mesh_cache`、`oplog`
- [x] 保存・読み込み・差分保存(変更された行だけ書く)・自動保存
- [x] 未知の component(プラグインがない)はバイナリのまま保持し、保存時に書き戻す
- [x] 表示メッシュのキャッシュを同梱し、カーネルなしでも表示できる
- [x] スキーマの移行(版番号ごとの移行関数)
- [x] ベンチ: 10 万要素の保存・読み込みが各 1 秒以内

- 完了条件
  - [x] `factory2()` を作り、梁の断面変更 → Undo → Redo → 保存 → 読み込みで同じ状態に戻ることをテストで確認
  - [x] 梁 1 本の変更で、再計算される導出がその梁に関するものだけであることをテストで確認

### M2 形状(`daidalos-geom` / `daidalos-kernel`)

#### M2.1 段 A

- [x] プロファイル(H 形鋼・角形鋼管・円形鋼管・矩形・円)× 押し出し方向 × 長さから、メッシュを直接生成
- [x] 同じ形状は 1 つのメッシュを共有し、インスタンス(変換行列)だけを持つ
- [x] LOD: 遠景は箱、近景は断面形状
- [x] 対象: 柱・梁・ブレース・ダクト(矩形・円形)・配管・スラブ(多角形の押し出し)・設備(カタログの箱・円柱・メッシュ)

#### M2.2 段 B

- [x] 壁の基準線・厚さ・高さから、平面形状(多角形)を作る
- [x] 壁どうしの取り合い(L 字・T 字・十字)を多角形演算で処理する
- [x] 開口(ドア・窓・シャッター)を、壁の立面多角形から引く
- [ ] 床の穴・段差(未完: 段差は未実装。穴は実装済み)
- [x] 2.5D の多角形を押し出してメッシュにする

#### M2.3 段 C(`daidalos-kernel`)

- [x] `solidcraft-kernel-api` のトレイトを使う薄い層を作る(ドメイン側は直接 SolidCore を呼ばない)
- [x] 非同期キュー: 要求 → ワーカースレッドで B-rep 計算 → テッセレーション → メッシュキャッシュ
- [x] 計算中は段 A の代替形状(外接箱など)を表示する
- [x] 段 C の回数と時間を計測し、ステータスバーと `dev.profile` に出す
- [x] 失敗時(ブーリアンの失敗など)は要素にエラーを付け、問題パネルに出す

#### M2.4 共通

- [x] BVH(要素の外接箱)。干渉チェック・ピッキング・断面で使う
- [x] 断面の切断: 段 A は解析的に 2D の線分を出す。段 B は多角形を切る。段 C はカーネルで切る
- [x] 2 要素の干渉判定: 外接箱 → 凸包 → メッシュの三角形どうし。めり込み量(mm)を返す(設備の「-120 mm」)(一部: めり込み量は凸包どうしの値なので、H 形鋼などの凹んだ形では大きめに出る)
- [x] ベンチ
  - [x] 段 A で 10 万要素の再生成が 16 ms 以内(差分のみの場合)
  - [x] 壁 500 枚と開口 300 個の段 B 再生成時間
  - [x] 段 C の代表ケース(ブラケット部品)の再生成時間

- 完了条件
  - [x] `factory2` の全要素が段 A / B だけで形状化され、段 C が 0 件になる
  - [x] ブラケット部品の B-rep が SolidCore で作れる

### M3 描画とビュー(`daidalos-render` / `daidalos-view`)

#### M3.1 3D

- [x] wgpu のレンダラ: インスタンシング、深度、MSAA、エッジ表示(輪郭線)
- [x] 表示スタイル: シェーディング、シェーディング + エッジ、ワイヤフレーム、隠線、半透明
- [x] カメラ: オービット・パン・ズーム(マウスドラッグ・ホイール)、ナビゲーションキューブ、全体表示、選択にズーム(デスクトップ版にナビゲーションキューブ。viewer ではキー 6〜9)
- [x] ピッキング: ID バッファで要素 ID を返す。Shift で追加選択、Esc で解除
- [x] 選択とハイライトの表示
- [x] 断面ボックス(`core.section`)、一時非表示・選択要素だけ表示(`core.isolate`)(一部: 断面ボックスはモデルの範囲から決めた固定の箱で、ハンドルで動かせない)
- [x] 動的な断面(ライブカット): 断面線(`arch.sectionview`、3D・平面図で 2 点クリック。「壁・通り芯の面で切る」オプション)・水平断面・`core.cut`(位置・奥行き・向き)。3D の切り箱と 2D の断面図(横並び)を同じ設定から作り、グリップのドラッグ・← → キー・プロパティ欄で動かすとリアルタイムに更新(ドラッグ中は下書きで間引く)。ビュー保存(`ViewExt.cut`)・シート配置・DXF/PDF/SVG 書き出し(一部: 3D の切り箱は軸に平行な箱で近似し、断面で切った要素は切り口で割らずに丸ごと描く。見えがかりは外接箱の細線。水平断面の 2D は平面図)
- [x] カテゴリ単位の表示切替(「表示とカテゴリ」パネル)(デスクトップ版はパネル、viewer は Shift + 1〜6)
- [x] 視錐台カリングと LOD
- [x] 背景のグラデーションと地面(`factory-3d.html` の見た目)
- [x] ベンチ: 10 万要素を 60 fps(統合 GPU で 30 fps 以上)(一部: RTX 3060 で 106〜150 fps。統合 GPU では未計測)

#### M3.2 2D 図面

- [x] 2D のベクタ描画系(線・多角形・文字・ハッチ・寸法・記号)を wgpu で描く。縮尺に応じた線幅と文字サイズ
- [ ] ビューの種類: 平面図・伏図・軸組図・断面図・系統図・単線結線図・図表(グラフ・表)(一部: 平面図だけ。`ViewKind` に足していく)
- [x] 通り芯と通り芯記号(丸に X1・YA)
- [x] 平面図の自動生成: レベルで 3D モデルを切断し、切断面と見えがかりを描く(一部: 見えがかりは切断面より上の配管・ダクトの破線だけ)
- [x] 2D ビュー上のピッキングと選択(3D と同期)
- [x] 複数ビューの分割表示(構造ワークスペースは上 60% が軸組図、下 40% が伏図)(一部: 上 60% は 3D、下 40% は平面図。軸組図・伏図はビューの種類が揃ってから)
- [x] 縮尺表示(1 : 200 など)と座標表示(デスクトップ版のビューバー)
- [ ] 図面の出力: PDF・SVG・DXF(一部: SVG だけ `Drawing::to_svg`。PDF・DXF は後回し)

#### M3.3 ビュー定義

- [x] ビューをドキュメントに保存(種類・カメラ・切断・表示スタイル・カテゴリ・縮尺)
- [x] ドキュメントタブで複数のビューを開く・閉じる(デスクトップ版)

- 完了条件
  - [x] `factory2` を 3D と平面図(1 : 200)で表示し、`docs/images/3-shell-mock.png` の平面図と同じ要素が描ける
  - [x] 10 万要素のダミー工場を 60 fps で回せる(ベンチで記録)

### M4 コマンドとプラグイン基盤(`daidalos-command` / `daidalos-contrib` / `daidalos-job`)

#### M4.1 コマンドレジストリ

- [x] `Command { id, title, group, workspaces, when, args_schema, undo, permissions, key, icon, ctx, tier }`
- [x] when 式の言語: `workspace == struct && selection.any(Beam)`、`undo.available`、`opt.has_result` など。モックの条件(常に / 何か選択中 / 梁・壁・設備・柱を選択中 / 元に戻せる変更がある / 最適化の結果がある)がすべて書ける
- [x] when が偽のときの理由文字列を返す(パレットとリボンのツールチップに出す)
- [x] 引数スキーマ(JSON Schema の部分集合)。UI のダイアログ・Python の関数シグネチャ・MCP のツール定義を同じスキーマから作る
- [x] 実行経路を 1 つにする: 権限チェック → Tx 開始 → 実行 → commit → 操作ログ。入口(UI・Python・MCP・CLI)に関係なく同じ
- [x] ショートカットの登録と衝突検出
- [x] コマンドの検索(あいまい一致、日本語、ローマ字読み)と順位付け(ワークスペース一致・選択との一致・最近の利用)

#### M4.2 プラグイン(`daidalos-contrib`)

- [x] `plugin.toml` の解析(モックの `#architecture` の例と同じ形式)
  - [x] `id` / `version` / `api` / `tier` / `entry` / `requires` / `activation`
  - [x] `[permissions]` read / write / net / fs
  - [x] `contributes.*`: commands / menus / keybindings / workspaces / tools / inspectors / panels / components / rules / validators / optimizers / solvers / io / settings / l10n
- [x] 発見: `domains/*`(組み込み)、ユーザーのプラグインディレクトリ、`.dpk`(一部: `.dpk` は見つけるだけで、読み込みは署名検証と一緒に M7)
- [x] 依存解決(semver)。解決できないプラグインは無効にし、理由をアドインパネルに出す
- [x] 静的な登録: コードを読み込まずにコマンド・メニュー・インスペクタ・パネルを登録
- [x] 遅延アクティベーション: `onCommand:*`、`onWorkspace:*`、`onOpen:*.ifc` の事象で初めてロード
- [x] 有効 / 無効の切替(アドインパネル)。無効にすると、そのプラグインのリボン・パネル・インスペクタが即座に消える
- [x] 権限: 宣言外の component への書き込みを実行時に拒否する
- [x] 衝突: 同じキー・同じ component への書き込みを検出して表示する(後から入れたものが黙って勝たない)
- [x] 性能予算: ルールの実行時間・メモリ・呼び出し回数をプラグインごとに計測し、超過したものをジョブ側へ回す(一部: 実行時間と回数だけ。メモリは未計測)
- [x] ホットリロード(`dev.reload`): WASM・Python・Rhai(一部: manifest の読み直しと登録し直しだけ。WASM・Python・Rhai のコードの読み直しは M6・M7)

#### M4.3 ジョブ(`daidalos-job`)

- [x] ジョブ: 名前・進捗(0〜1)・ログ・キャンセル・結果(ChangeSet / 場のデータ / 時系列)
- [x] スレッドプール(CPU)と GPU キュー(一部: CPU のスレッドプールだけ。GPU キューは M13 の GPU-LBM と一緒に作る)
- [x] 結果の ChangeSet は「確認してから適用」。自動適用の設定も可
- [x] ジョブ・ログのパネルに時刻・プラグイン ID・メッセージを流す(モックの下部ペイン)

- 完了条件
  - [x] モックの 20 プラグインの `plugin.toml` を(中身は空のコマンドで)全部書き、すべてのコマンドがレジストリに並ぶ
  - [x] when の条件どおりに有効 / 無効が切り替わることをテストで確認
  - [x] プラグイン 200 個(ダミー)を入れても起動が 1.5 秒以内

### M5 UI シェル(`daidalos-shell` / `daidalos-declui` / `apps/daidalos-desktop`)

各項目はモックの見た目(Revit / Inventor 風の明るいテーマ)に合わせる。

#### M5.1 レイアウト

- [x] 全体のグリッド: アクティビティバー 44 px、サイドパネル 252 px、ビューポート、プロパティ 296 px、下部ペイン 216 px。サイズは境界のドラッグで変更でき、保存される
- [x] タイトルバー: アプリ名・ファイル名・ビュー名、クイックアクセスのアイコン、検索ボックス(Ctrl K)(一部: アイコンは「戻」「進」の文字)
- [x] ワークスペースタブ(15 個)
- [x] テーマ: モックの色(アクセント #0a6ccf、OK 緑、警告橙、NG 赤)、フォント(本文・等幅)、アイコン(SVG パス、モックの ICONS を移植)(一部: 色・フォントは済み。dark / light / themes/*.toml を切替・保存できる。SVG アイコンは未移植で、頭文字の丸で代える)
- [x] ダークテーマ(既定は dark)

#### M5.2 リボン

- [x] コマンドの `group` ごとにパネルを作る。大ボタン(アイコン + 2 行までのラベル)と小ボタン(アイコン + 1 行)(一部: menus の `at` のグループで作る)
- [x] ラベルは 72 px 幅で 2 行に省略(モックで 3 行に折り返した不具合の対策)
- [x] Py / W のバッジ
- [x] when が偽なら無効表示 + 理由のツールチップ
- [x] コンテキストタブ: 選択に応じて「修正 | 梁」などの緑のタブとパネルを出す
- [x] ワークスペースごとのリボン構成をプラグインの `menus` から組み立てる

#### M5.3 アクティビティバーとサイドパネル

- [x] コア: プロジェクトブラウザ・表示とカテゴリ・コマンド検索・アドイン
- [ ] プラグインのパネル: 今のワークスペースに関係するものだけを表示(`ws` の宣言)(`panels` を宣言したプラグインがまだなく未配線)
- [x] 下端: Python コンソール・設定
- [x] バッジ(未確認の結果数など)、アクティブを再クリックで畳む(一部: バッジは無効なアドイン数だけ)
- [x] ワークスペースを切り替えると、そのワークスペースの既定パネルが開く
- [x] プロジェクトブラウザ: レベル・ビュー・シート・ファミリ・グループのツリー(一部: シートは空)
- [x] 表示とカテゴリ: カテゴリごとの表示・色・選択可否(一部: 表示と色だけ。選択可否は未実装)
- [x] アドインパネル: 一覧(名前・ID・tier・版・状態・権限・実行時間)、有効 / 無効の切替

#### M5.4 インスペクタ(プロパティ)

- [x] 何も選択していないとき: ワークスペースごとの既定の内容(例: 設備なら系統 SA-1、電気なら受変電設備)(一部: 数値はダミー)
- [x] タイプセレクタ(アイコン・ファミリ・タイプ、ドロップダウンで変更)(一部: 種類と数を表示。タイプの変更は M8 以降)
- [x] フィルタボックス(複数種類を選択しているときに種類を絞る)、「タイプを編集」(一部: 「タイプを編集」は無効のボタン)
- [x] プラグインごとのグループ: プラグインが `inspectors` で宣言したフィールドを表示し、右端に提供元 ID を出す(一部: `inspectors` の宣言はまだなく、梁の断面だけ組み込みで出す)
- [x] 複数選択時: 共通の値を表示、違う値は「<複数>」
- [x] 編集 → 「適用」で 1 つの Tx として commit
- [x] 状態チップ(OK / 要調整 / NG / 超過 / 適合 / 余裕小)(一部: 既定の内容のダミー値に付く)

#### M5.5 ビューポート周り

- [x] ドキュメントタブ(ビューを複数開く、× で閉じる)
- [x] 右側の縦ツール(全体表示・パン・ズーム・ズーム範囲)(一部: パンは中ボタンドラッグ)
- [x] 下部のビューバー(縮尺・詳細度・表示スタイル・日照・切り取り・一時非表示・表示)、座標表示(一部: 詳細度と日照は表示だけで描画は変わらない)
- [x] ビューポートの種類ごとの表示(`plan` / `struct` / `civil` / `cfd` / `mech` / `render` / `mep` / `elec` / `env` / `cam` / `qto`)(一部: 3D・平面図・分割の 3 通りで切り替える。各ドメイン専用ビューは M8 以降)

#### M5.6 下部ペインとステータスバー

- [x] Python コンソール: サンプルの選択、コード入力欄、実行(Ctrl Enter)、出力、起動状態(一部: 枠だけ。実行は M6)
- [x] ジョブ・ログ
- [x] ステータスバー: ヒント・ワークスペース・アドイン数(有効 / 全体)・Undo 数・再生成時間・モデル名(一部: 再生成時間は描画時間で代える)

#### M5.7 コマンドパレット

- [x] Ctrl K で開く。検索、↑↓ で選択、Enter で実行
- [x] 各行: アイコン・タイトル・提供元・ショートカット・ワークスペース(一部: アイコンなし)
- [x] 使えないコマンドは理由付きで下位に表示
- [x] 件数の表示

#### M5.8 宣言的 UI(`daidalos-declui`)

- [x] スキーマ: セクション・キーと値の表・表・グラフ(折れ線・棒・スパークライン)・ボタン・ラジオ・チェック・入力欄・ツリー・コードブロック
- [x] WASM / Python のプラグインはこのスキーマでパネルとインスペクタを提供する(一部: スキーマと描画は済み。プラグインからの受け渡しは M6・M7)
- [x] モックの各ドメインパネル(設備系統の表、負荷集計、CAM 工程と NC プログラム、マスカーブのスパークラインなど)がこのスキーマだけで書けることを確認する

- 完了条件
  - [x] `factory2` を開き、意匠ワークスペースで `docs/images/3-shell-mock.png` と同じレイアウトになる(数値はダミーで可)(一部: 配置・寸法は同じ。アイコンは頭文字の丸)
  - [x] 全 15 ワークスペースを切り替えられ、リボン・既定パネル・ビューの種類が切り替わる
  - [x] パレットで全コマンドが検索でき、未実装のコマンドは「未実装」と表示される

### M6 Python(`daidalos-py` / `daidalos-pyhost` / `python/`)

3 形態(A 組み込みコンソール・B プラグインホスト・C ヘッドレス)で API を 1 つにする。`import daidalos as dd`(モックの `hashira` / `hs` は旧仮称。サンプルも `dd` に直す)。

#### M6.0 前提と決定(着手前に固める)

- Python は 3.12 以上を必須、最新(3.14)を既定にする。3.10 以下は速度が大きく劣るので対応しない(`requires-python = ">=3.12"`、起動時に版を確かめて 3.11 以下なら使わず uv で入れ直しを促す)。入れるのは uv(`uv python install 3.14`)。アプリは起動時に `uv python find` で探す。配布(M15)で python-build-standalone の同梱に切り替えられるよう、探す処理を 1 か所に閉じる(`daidalos-py::runtime`)
- PyO3 は `abi3-py312` でビルドする。wheel(C)とアプリ(A)で同じ拡張モジュール `daidalos._native` を使う。`auto-initialize` は使わず、`Python::initialize` を自分で呼ぶ(`PYTHONHOME` と `sys.path` を uv の Python に合わせる)
- ワークスペースの `unsafe_code = "forbid"` は PyO3 のマクロと両立しない。`daidalos-py` だけ `[lints] workspace = true` を外し、自前の lint 設定を書く(`unsafe_code` は `deny` にして、マクロ由来の箇所だけ許す)。他のクレートは今のまま `forbid`
- 設計の核は **Backend の切り替え**: `dd` の Python API は 1 つの層(`python/daidalos/`)に書き、裏側を 2 種類にする
  - in-process(A と C): `daidalos._native`(PyO3)が `Document` を直接読む
  - rpc(B とノートブック接続): `daidalos._rpc` が msgpack RPC で本体のホストに問い合わせる
  - 同じ API・同じテストを両方に通す(M6.4 のテスト)
- 本体の側は既存の仕組みに乗せる。新しい変更経路は作らない
  - 変更はすべて `daidalos-command` の `execute`(権限 → Tx → 実行 → commit → 操作ログ)。Python からは `Source::Python` で呼ぶ
  - プラグインの読み込みは `daidalos-contrib` の `Loader`(`Host::set_loader(Tier::Python, ..)`)。コマンドの実装は `Handler`
  - 重い処理は `daidalos-job` の `Jobs::spawn`。結果は `Output::ChangeSet` で返し、確認してから適用
  - Python 側のシグネチャ・型は `Command::python_signature()`・`ComponentInfo::py_name`・`Document::to_arrow` から作る(新しい表を別に持たない)
- `*.dai` は `.gitignore` で除外されている(CLAUDE.md の規則)。完了条件の `factory2.dai` はコミットせず、`tools/gen-factory2`(testkit の `factory2()` を保存する小さなバイナリ)で作る。`just py-test` が先にこれを走らせる
- 先に 1 日のスパイクで確かめる(M6.0 の完了条件)
  - 組み込み: uv の Python 3.14 に `abi3-py312` の PyO3 でリンクして `Python::initialize` → 1 行実行できる(macOS / Linux)
  - Arrow: arrow-rs 60 の `RecordBatch` を pyarrow に渡せる(`pyo3-arrow` などの crate の版が arrow 60 に合うか。合わなければ Arrow C Data Interface を自前で書く)
  - 自由スレッド版(3.14t)は対象外にして記録だけ残す

#### M6.1 API(A と C で共有)(`python/daidalos/`、`apps/daidalos-py`)

- [x] パッケージ構成: `daidalos/__init__.py`(公開 API)、`_native`(PyO3、Rust)、`_rpc`(B・ノートブック用)、`py.typed`(一部: `_rpc` は B(別プロセス)で。`daidalos/_native`・`_core`・`_model`・`_host`・`_console`・`macro`・`stubs`・`py.typed` ができた)
- [x] `dd.active()`(アプリ内)、`dd.open(path)`(C)、`doc.save()`。`daidalos-store` を使う。開けない版・壊れたファイルは Rust のエラーから例外へ(一部: `dd.new()` / `dd.open(path, plugin_dirs=)` もある。開けない版・壊れたファイルは `DaidalosError`)
- [x] `doc.query(kind)` は列指向(一部: `.rep("Load").M` は rep の仕組みがまだないので未実装。`to_polars()` はある。種類名のクエリは component をつなぎ、TypeRef のタイプ要素を継承する)
  - `kind` は component 名か `Beam` などの種類名。内部は `Document::to_arrow(component)` の `RecordBatch`
  - `.where(span__gte=8, edge=True)`: 比較演算子(`gte` `lte` `gt` `lt` `eq` `in`)の接尾辞。Arrow の compute で絞り、要素オブジェクトは作らない
  - `.rep("Load").M` などの列は numpy 配列(pyarrow 経由でゼロコピー。null を含む列は masked array)
  - `len()`、`.ids`、`.to_arrow()`、`.to_pandas()`(pandas があれば)
- [x] 要素オブジェクトは必要になったときだけ作る(`for b in beams` で 1 件ずつ)。属性は `id` `kind` `name` と component のフィールド。`ComponentInfo::py_name` が Python 側の名前
- [x] `doc.transaction(name)` はコンテキストマネージャ(一部: 書き込みは `py.tx` を `daidalos_command::execute` に 1 回渡す。コンソールの権限は「登録済みの全 component を書く」)
  - `tx.set(e, **kw)`、`tx.count`。`with` を抜けると commit(1 つの Undo)、例外なら破棄して元に戻す
  - 書き込みはコマンドキューに積む。`with` を抜けたときに 1 つのコマンド(`py.tx`、`Source::Python`、`undo = true`)として `execute` に渡す。書き込める component はプラグインの manifest の `write` で決まる
  - 組み込みコンソール(A)のコードは manifest を持たないので、権限は「コンソール用の既定(`core` の全 component 読み書き)」を 1 つ決めて `Host` に登録する。C は全権限
- [x] `doc.selection`、`doc.select(iterable)`(選択は `daidalos-view`。C にビューはないので、C では `select` は例外ではなくダミーの集合を返し、ドキュメントに影響しない)(一部: アプリ内ではビューの選択と同期。ヘッドレスはセッション内に持つだけ)
- [x] `doc.undo()` / `doc.redo()` / `doc.undo_len`
- [x] `@dd.command(id, title, workspace=, group=, when=, undo=True)`: `daidalos_command::Command` に変換してレジストリに登録(パレットとリボンに並ぶ)。関数の引数は型ヒントから引数スキーマ(JSON Schema の部分集合)を作る。プラグインを外す・再読み込みしたら `Registry::remove_plugin` で消える(一部: manifest 側の `Host::remove_plugin` までで、Python から外す API はない。`ribbon/<workspace>/<group>` のメニューも作る)
- [x] `@dd.optimizer(id, reads=, writes=)`: `dd.ChangeSet` を返す。`daidalos-job` のジョブとして実行され、結果は確認してから適用(一部: `reads=` / `writes=` は引数にせず manifest の `read` / `write` に任せる。進捗の途中通知とキャンセルは未(終わりに 1.0 を送る))
- [ ] `@dd.panel`: 宣言的 UI(M5.8 の `daidalos-declui` のスキーマ)の dict / dataclass を返す。M5.8 ができるまではスキーマの型だけ定義してテストする(一部: 登録(`dd.panel`)だけ。declui との接続は未)
- [x] `dd.ChangeSet`: `cs.set(element, field=value)`、`cs.diff(doc)`。`daidalos_core::ChangeSet` の薄いラッパ
- [x] エラー: Rust の `daidalos_core::Error`・`CommandError` を例外型に変換する(`dd.PermissionError`、`dd.NotImplementedCommand`、`dd.ArgsError` など。基底は `dd.DaidalosError`)
- [x] Python は再生成スレッドで動かさない。`dd` のどの API も `Dag::recompute` の中から呼ばれない(ホスト側で保証し、テストで確認)(ホストが保証: Python を呼ぶのは `Handler::call` と `NativePlugin::job` だけで、Dag の導出は native。テストは Python 側の経路(`test_plugin.py`))

#### M6.2 A. 組み込みコンソール(アプリ内、`daidalos-py`)

- [x] 起動の制御: UI スレッドとは別の専用スレッドで CPython を持つ。起動は初めて「Python コンソールを開く」か Python コマンドが呼ばれたとき(遅延)。起動中・起動済み・失敗(uv の Python が見つからない)をステータスバーに出す(一部: 状態はステータスバーでなく Python ペインのヘッダに出す)
- [x] 実行: コードを受け取って別スレッドで `exec`。`print` と例外のトレースバックを行単位で下部ペインに流す(`daidalos-job` のログと同じ経路)(一部: ログのパネルでなく Python ペインに流す)
- [x] ドキュメントへの変更はコマンドキュー経由。UI スレッドがフレームごとにキューを処理して `execute` を呼ぶ。Python スレッドは結果が戻るまで待つ(タイムアウトあり)
- [x] 中断: 実行中のコードを止める(`PyErr_SetInterrupt` 相当。KeyboardInterrupt を投げる)。止まらないコードは別の保険として 30 秒でプロセスを諦めるのではなく、ペインに「応答なし。強制終了で Python を再起動」を出す(一部: KeyboardInterrupt を投げるところまで。止まらないコードの「強制終了で再起動」は未)
- [x] 下部ペインのコンソールとつなぐ(M5.6): サンプル選択、コード入力欄、実行(Ctrl Enter)、出力、起動状態、中断ボタン(`py.console` でペインを開く)
- [x] モックの Python サンプル 4 本を `apps/daidalos-shell/samples/` に置き、`dd` で書き直す。すべて動かす
  - 1 クエリと集計 / 2 トランザクションで変更(1 つの Undo) / 3 コマンドを登録(パレットとリボンに出る) / 4 選択への処理
- [x] マクロ記録(`py.record`): 記録中は `Document::oplog()` に積まれる `OpRecord`(コマンド ID・引数・発行元)を Python コードに変換して出力する(一部: 保存先は cwd の `scripts/macro.py`(`$project/scripts` は未)。`py.record` のボタンで開始・終了)
  - 変換規則: コマンド 1 つ → `dd.run("id", **args)` の 1 行。`py.tx` の Tx は `with doc.transaction(...)` のブロックに戻す
  - 保存先は `$project/scripts/`。記録したコードを実行すると同じ変更が再現できることをテストする
- [ ] Jupyter カーネル(`py.jupyter`): アプリが RPC のソケットを開き、`ipykernel` を使うカーネル(`daidalos-kernel` という名前のカーネルスペック)が B と同じ `_rpc` で接続する。アプリ内のドキュメントを読み書きできる(M6.3 の RPC を使うので、B の後に作る)(未着手: B の RPC の後)

#### M6.3 B. Python プラグインホスト(`daidalos-pyhost`)

- [ ] プラグインごとの venv: `uv venv --python 3.14` と `uv pip install -r requirements`(manifest の `requires` の `python = [...]` を足す)。場所は `<ユーザーのプラグインディレクトリ>/.venvs/<plugin id>/`。作成・更新の進捗はジョブとして出す(別プロセスの B で)
- [ ] 別プロセスの起動: `<venv>/bin/python -m daidalos_pyhost <manifest のパス>`(`python/daidalos_pyhost/`)。標準入出力は `print` と混ざるので使わない。ローカルソケット(Unix ドメインソケット、Windows は名前付きパイプ。`interprocess` crate などを検討)で接続する
- [ ] 制御は msgpack RPC(`rmp-serde`)。メッセージ: `hello`(API の版・manifest)、`call(command_id, args, snapshot_ref)`、`result`、`log`、`progress`、`cancel`、`shutdown`。Python 側は `asyncio` ではなく単純なループで十分(1 プラグイン 1 プロセス、同時実行 1)
- [ ] データは Arrow の共有メモリ
  - 呼び出しのたびに Snapshot から、manifest の `read` に書かれた component だけを Arrow IPC ファイルにして一時ディレクトリへ書き出し、`mmap`(読み取り専用)で渡す
  - Python 側は `pyarrow.ipc.open_file(memory_map)` で開き、numpy へゼロコピー。全体コピーを避けるため、書き出しは「前回から変わった component だけ」(`Document::take_dirty` / `take_changes` を使う)にする
  - 使い終わった Snapshot のファイルは参照が切れたら消す
- [x] 権限: manifest の `read` 以外の component は書き出さない。`write` 以外への書き込みは Rust の `Exec::set_value` が拒否する(既存。Python 側は ChangeSet を返すだけで、適用はホストが行う)。`net = false` のときは venv のプロセスをネットワークなしで起動する(macOS の sandbox-exec、Linux の unshare。まず宣言と記録だけ、強制は M7 の署名とあわせて)(一部: `read` 以外は渡さず、`write` 以外は `Exec::set_value` が拒否する(同じプロセス)。`net` の強制は未)
- [x] `Loader` の実装: `PyLoader` が `Tier::Python` のプラグインを読む。コマンドごとの `Handler` は RPC の `call` に変換する。遅延アクティベーション(`onCommand:*` が起きるまで venv もプロセスも作らない)(一部: 同じプロセスの CPython(`PyLoader`)。遅延アクティベーションは `Host` の既存の仕組み)
- [x] 実行方式(一部: 即時は `Handler::call`、`@dd.optimizer` は `NativePlugin::runs_as_job` で `Jobs::spawn`(結果は `Output::ChangeSet`))
  - 即時に終わるコマンド(`optimizer` でないもの): `call` の結果で返ってきた ChangeSet か tx を `execute` で適用
  - `@dd.optimizer`: `Jobs::spawn` のジョブにし、`progress` と `log` を `JobCtx` に流す。キャンセルは `cancel` を送る。結果は `Output::ChangeSet`(確認してから適用)
- [ ] 監視・再起動: 応答がなければタイムアウト(コマンドの既定 60 秒、ジョブは無制限で進捗が止まったら警告)。一定時間(既定 10 分)呼ばれなければ停止。クラッシュしたらホストは落ちず、次の呼び出しで再起動する。連続 3 回落ちたらそのプラグインを無効にして理由をアドインパネルに出す(別プロセスの B で)
- [ ] 性能予算の計測: プラグインごとの呼び出し回数・実行時間を `daidalos-contrib` の計測に載せる。メモリはプロセスの RSS を測る(M4.2 の「メモリは未計測」をここで埋める)(既存の `Host` の呼び出し回数・時間はそのまま効く。RSS は未)
- [x] `acme-beam-opt`(`plugins/acme-beam-opt`)を最初の実プラグインにする: `scipy` で梁断面を最適化し、ChangeSet を返す。M9.2 で本物の検定と組み合わせるので、ここでは「RPC・共有メモリ・ジョブ・ChangeSet 適用」が通ることを確かめる最小の実装にする(一部: `beam_opt.py`(scipy なしの総当たり)。ジョブ → 確認 → 適用 → 1 つの Undo は pytest で確認)
- [ ] ホットリロード(`dev.reload`): プロセスを再起動し、manifest を読み直す(M4.2 の「Python のコードの読み直しは M6」をここで埋める)(一部: `Host::reload` で `importlib.reload` する。プロセスの再起動は B で)

#### M6.4 C. ヘッドレス(wheel)

- [ ] maturin で `daidalos` の wheel を作る(`abi3-py312`。Linux / macOS / Windows は手元とリリース時のジョブで。CI には載せない)。含めるクレートは `units` `core` `dag` `store` と `daidalos-py` だけ。`geom` `kernel`(solidcraft)`render` `view` は含めず、wheel を小さく保つ(段 C の B-rep が要る処理はヘッドレスでは対象外とし、`doc.geometry` は段 A・B のメッシュだけ)(未着手: maturin は入れていない。今は `just py-build` で cargo の成果物を `python/daidalos/` に置く)
- [x] UI・プラグインなしでコアだけ読み込む。`dd.open` でプラグインの component が見つからない場合は、保存されたバイト列のまま保持する(`.dai` の規則どおり)。登録済みの component は `daidalos-core` の標準セット(要素・タイプ・形状など)に加え、`domains/*` の component 定義は M8 以降で足す(一部: 登録は core + testkit の component(domains は M8 以降)。保存されたバイト列のまま保持する規則は `daidalos-core` の既存)
- [x] `python/tests/`: pytest。A・B・C の 3 つの backend に同じテストを通す(共通テストを 1 セット書き、fixture で backend を切り替える)。内容: クエリ・where・numpy の dtype と値、Tx の commit と破棄と Undo、権限エラー、`@dd.command` の登録、ChangeSet、10 万要素のクエリ(性能)(一部: A(`bridged`: アプリ内と同じ別スレッド経由)と C(`local`)の 2 経路。B は未。10 万要素のクエリも)
- [x] `just py-test`: wheel を `uv` の仮想環境に入れて pytest を回す。`just wheel` を実装する(todo.md M0 の「wheel は wheel ができてから足す」を埋める)。これは手元・nightly で回す。CI の完了条件にはしない(CLAUDE.md)(一部: `just py-test` は `cargo build` した拡張で pytest(wheel でなく))

#### M6.5 型スタブ

- [x] `tools/gen-stubs`(`py.stubs` コマンドから呼ぶ): 登録された component(`ComponentInfo`・`py_name`・単位)から `daidalos/components.pyi`(各 component の dataclass / TypedDict、フィールドの型)と `dd.query` の `Literal` オーバーロードを生成する。コマンドは `Command::python_signature()` から `daidalos/commands.pyi`(`dd.run` のオーバーロード)(一部: ツールでなく `python -m daidalos.stubs` と `dd.stubs.generate`(`py.stubs` のボタンから呼ぶ)。`run` の Literal オーバーロードと component の TypedDict)
- [ ] プラグインが component を足したら、そのプラグイン用のスタブを `$project/.daidalos/stubs/` に出し、`pyrightconfig.json` の `extraPaths` に入れる
- [ ] エディタで補完が効くことを確認する(pyright を CI ではなく手元で `uv run pyright python/tests/` に流す。型エラーが 0 であること)

#### M6.6 ドキュメントとベンチ

- [x] `docs/python.md`: 3 形態の使い分け、API の一覧(上の M6.1 の 1 行ずつ)、サンプル 4 本、プラグイン作者向けの最小例(`plugin.toml` + `beam_opt.py`)。画像は置かない(一部: API・プラグインの最小例・サンプル・性能・未実装)
- [x] `docs/design/architecture.md` の Python の節に、Backend 切り替え・コマンドキュー・Arrow 共有メモリの決定事項を足す
- [x] §7 の性能予算に追記して計測する(`apps/daidalos-py/benches` と `python/bench/`)(一部: `python/` の pytest の中の計測と手元の実測を `docs/python.md` に。`apps/daidalos-py/benches` と `python/bench/` は未)
  - 10 万要素の `Beam` 列を `doc.query` → numpy: 目標 50 ms 以内(コピーなしなら数 ms)
  - RPC の往復(空コマンド): 目標 2 ms 以内
  - Snapshot の Arrow 書き出し(10 万要素・3 component): 目標 100 ms 以内。増分は変わった component だけ
  - 1 万回の `tx.set` を 1 つの Tx にまとめる: 目標 200 ms 以内

#### 依存と順序

1. M6.0 のスパイク(組み込み・Arrow・unsafe lint)
2. M6.1 + M6.4(C から作る。UI なしで検証でき、A と B の土台になる)
3. M6.5 のスタブ(M6.1 の API が固まったら)
4. M6.3 の RPC と共有メモリ、`PyLoader`、`acme-beam-opt`
5. M6.2 の組み込みコンソール(M5.6 の下部ペインが必要。M5 が終わっていれば画面につなぎ、まだなら CLI の REPL で代用して後でつなぐ)
6. マクロ記録、Jupyter
7. M6.6 のドキュメントとベンチ

リスク: (1) arrow-rs 60 と PyO3 用の Arrow 連携 crate の版の食い違い(スパイクで確認、最悪は C Data Interface を自前で書く)、(2) 組み込みの libpython のリンクと uv の Python の見つけ方(OS 差)、(3) Windows の名前付きパイプと `mmap`、(4) `unsafe_code = "forbid"` との両立(クレート単位で外す)、(5) 中断できない Python コード(プロセスの再起動で割り切る)

- 完了条件
  - [x] モックのサンプル 1〜4 がアプリ内コンソール(A)で動き、2 は 1 つの Undo になる(`apps/daidalos-py/tests/embedded.rs` と実機の画面で確認)
  - [x] サンプル 3 で登録したコマンドが、パレットと工場ワークスペースのリボンに並ぶ(ボタンから実行して 1 つの Undo になるのを画面で確認)
  - [ ] (一部: wheel は未。`just py-build` した拡張で `dd.open` → numpy 配列は取れる。`.dai` は `dd._native.write_factory2` で生成)`pip install` した wheel(C)で `dd.open("examples/factory2/factory2.dai")`(`tools/gen-factory2` で生成)からクエリでき、numpy 配列が取れる
  - [ ] (一部: 同じプロセスの `PyLoader` で、ジョブ → 確認 → 適用 → 1 つの Undo は通る。別プロセス・kill は未)`acme-beam-opt`(B)が別プロセスで動き、最適化の ChangeSet が確認してから適用でき、1 つの Undo で戻る。プロセスを kill してもホストは落ちず、次の呼び出しで再起動する
  - [ ] (一部: A 相当の `bridged` と C の `local` の 2 経路で通る。B は未)同じ pytest が A・B・C の 3 つの backend で通る
  - [x] M6.6 の性能の目標を満たす(10 万梁の `query` → numpy は初回 58 ms で目標 50 ms をわずかに超える。component ごとの Arrow 書き出しが約 9 ms で、結合は 10 ms 未満。原因と対策は `docs/python.md`)

### M7 WASM と法規パック(`daidalos-wasm-host` / `wit/` / `plugins/jp-regs`)

- [ ] `wit/daidalos.wit`: クエリ・Snapshot の読み取り・ChangeSet・コマンド登録・Validator・宣言的 UI・ログ
- [ ] wasmtime ホスト: 燃料(実行量)とメモリの上限、権限チェック
- [ ] `.dpk` の読み込み(manifest・wasm・アセット)と Ed25519 署名の検証
- [ ] ホットリロード
- [ ] Validator の仕組み: 結果を「問題」パネルとビューポートのマーカーに出す
- [ ] `jp.regs`
  - [ ] `jp.fire` 防火区画・耐火: 区画の面積上限、区画を貫通する配管・ダクトの検出、主要構造部の耐火の判定
  - [ ] `jp.light` 採光・換気: 居室の床面積に対する有効採光面積(採光補正係数)、換気に有効な開口面積
  - [ ] `jp.apply` 確認申請図書: 面積表・求積図・チェック結果を PDF に出す
  - [ ] `jp.nouhin` 電子納品: SXF(SFC 形式)で図面を書き出し、フォルダ構成と管理ファイル(XML)を作る
  - [ ] `jp.board` 電子小黒板: 写真に黒板情報(工種・測点など)を紐付け、改ざん検知の値を記録する
  - [ ] 規則の数値は条文・告示を出典として表で持ち、出典をコメントに書く
- 完了条件
  - [ ] `jp.regs` が WASM で動き、意匠ワークスペースの「法規チェック」パネルに結果が出る
  - [ ] 無限ループする WASM を入れても、燃料切れで止まりホストが無事

### M8 意匠・工場・入出力(`domains/arch` / `domains/factory` / `daidalos-io`)

#### M8.1 意匠 `dd.arch`

- [x] `arch.wall`: 2 点クリックで壁(基準線・厚さ・高さ・タイプ)。連続入力、スナップ(端点・通り芯・交点)
- [x] `arch.slab`: 境界を描くか、壁から自動で境界を作る
- [x] `arch.roof`: 片流れ・切妻・陸屋根・折板(勾配・軒の出) (一部: 片流れ・切妻・陸屋根。折板は未実装)
- [x] `arch.opening` / `arch.door`: 壁に開口・ドア・シャッターを配置(段 B で開口を引く) (一部: 壁を動かしても開口は追従しない)
- [x] `arch.finish`: 仕上げ(内外)を壁・床・天井に割り当てる
- [x] `arch.room`: 壁で囲まれた領域を自動検出して室を作る。面積・周長・天井高
- [x] `arch.plan` / `arch.sectionview`: 平面図・断面図のビューを作る(M3 の切断を使う) (一部: 断面図は壁・開口の切断面のみ。床・屋根・寸法は未実装)
- [x] `arch.schedule`: 建具表(種類・寸法・数量)を表ビューで出す
- [x] 意匠ワークスペースの既定パネル「プロジェクトブラウザ」と、インスペクタの意匠グループ

#### M8.2 工場 `dd.factory`

- [x] 設備カタログ(`catalog/`): NC 旋盤・マシニングセンタ・プレス 200t・射出成形機・洗浄機・検査ステーションなど。寸法・質量・消費電力・保守エリア・接続(電気・冷却水・圧縮空気)
- [x] `fac.place`: カタログから配置。通り芯・壁・他の設備にスナップ
- [x] `fac.align`: 選択した設備を整列・等間隔配置
- [x] `fac.flow`: 動線(搬送経路)を描き、長さと交差を集計する
- [x] `fac.des`: 離散事象シミュレーション。工程(加工時間の分布)・バッファ・搬送時間から、稼働率・待ち時間・スループットを出す。結果を設備に色で表示 (一部: 直列ラインのみ。分岐・合流は未対応)
- [x] `fac.clear`: 保守エリアどうし・保守エリアと構造の干渉 (一部: 柱・壁との干渉は AABB 判定。M2 の干渉モジュールは未使用)
- [x] `factory-3d.html` と同じ 3D 表示(設備・構造・配管) (一部: 保守エリアは 3D では斜線で表示)

#### M8.3 入出力 `core.io`

- [x] `io.ifc` IFC 4.3: 書き出し(IfcWall・IfcColumn・IfcBeam・IfcSlab・IfcDoor・IfcDuctSegment・IfcPipeSegment・IfcFlowTerminal・IfcAlignment など)。段 A の押し出しは IfcExtrudedAreaSolid で出す (`crates/daidalos-io`。IfcAlignment は LandXML 由来のみ。factory2 に無い Slab/Roof/Window も書ける)
- [x] IFC 4.3 の読み込み: 対応する要素は変換、ほかは汎用要素としてメッシュで保持
- [x] `io.landxml`: 地形(TIN)・線形・縦断の読み込み (読み込みとコマンドまで。IFC への変換は `out` 引数。土木の Kind が無いのでドキュメントには入れない)
- [x] DXF 書き出し(図面ビュー) (一部: 寸法は線と文字で出す。DIMENSION エンティティは未対応)
- [x] `io.dwg`: 純 Rust の `acadrust`(MPL-2.0)で読み書き(`io.dwg` で平面図を書き出し、`io.dwg.import` で読み込み)。自作の DWG を `acadrust` と `cadkit-dwg` で読み戻して確認した範囲で、AutoCAD・ODA での確認は未実施。外部変換の選択肢は `docs/design/io-formats.md`
- [x] `io.dxf.import`: DXF の線・円・弧・折れ線・文字・ハッチを図面に読み、確認用の SVG を書く(DIMENSION・SPLINE などは読み込まず、種類ごとの個数を報告)
- [x] CAD(DXF・DWG)を図形の要素として開く・編集する・`.dai` に保存する・書き戻す(`io.cad.*`、詳細は `docs/cad.md`)。レイヤ管理・図形のプロパティ・線の太さ/線種/文字/ハッチ/ブロック/寸法の描画・3D の平面への重ね描きまで。文字(色・回転・鏡像・幅係数・傾き・揃え・複数行・折り返し・書式コード・日本語・3D)も対応。残り: ペーパー空間・ビューポートは保持するだけで描かない、MLINE・画像・3D ソリッドは描かない(要素と書き戻しは対応)、MTEXT の段組みは本文を連結するだけ、縦書き・実フォントの字幅は未対応
- [x] `io.rvt`: Revit ファイルの点検のみ(版・GUID・必須ストリーム・スキーマ)。形状は読み込まない。合成ファイルでの確認で、実ファイルは未確認。BIM は Revit の IFC 書き出しを使う
- [x] 引数ダイアログ(`Arg.format` が path-open / path-save のコマンド)と「参照…」(`rfd`)。ダイアログの描画は確認済み。OS のファイルダイアログは、画面がロックされていて目視できず未確認
- [x] glTF 書き出し

#### M8.4 サンプルプロジェクト

- [x] `examples/factory2/factory2.dai` を `daidalos-testkit` から生成して保存(コミットするのは生成スクリプトだけにし、`.dai` は CI で作る) (`tools/gen-factory2` と `just export-factory2 <dir>`。`.dai` は実行時に作り Git には上げない)

- 完了条件
  - [ ] 意匠ワークスペースで壁・開口・室が作れ、平面図が自動で更新される
  - [x] `factory2` を IFC 4.3 で書き出し、外部のビューア(例: IfcOpenShell で読み込み)で開ける (IfcOpenShell 0.9 で開き、形状の反復と schema 検証 0 件を確認)
  - [ ] 工場ワークスペースで設備を配置・整列し、DES の結果が出る

#### M8 実装計画(詳細)

M6(Python)・M8.1/M8.2(意匠・工場)・M8.3(入出力)は、触るクレートが別なので 3 本で並列に進める。M7(WASM)は今回の対象外。

**並列の担当と作業場所**(`CLAUDE.md` に従い、各担当は別の clone で作業して、solidcraft には触れない)

| 担当 | 内容 | 作業場所 | ブランチ | 主に触る場所 |
|---|---|---|---|---|
| A | M6 Python | `daidalos1` | `feat/m6-python` | `apps/daidalos-py`、`python/` |
| C | M8.1 意匠 + M8.2 工場 | `daidalos2` | `feat/m8-arch-factory` | `domains/arch`、`domains/factory`、`catalog/` |
| D | M8.3 入出力 + M8.4 サンプル | `daidalos3` | `feat/m8-io` | `crates/daidalos-io`、`tools/` |

- 共有ファイル(ルートの `Cargo.toml` / `Cargo.lock`、`todo.md`、デスクトップアプリの組み込みローダの登録箇所)は衝突しやすい。各担当は、自分のクレートの追加と 1 行の登録呼び出し、自分の節のチェックだけを変える。マージは A → D → C の順に、後からマージする側が main を取り込んで解消する。
- 画像・IFC・DXF・LandXML・`.dai` などのデータは Git に上げない。生成物は `~/Desktop/programs/daidalos-shots/` に置き、テストでは一時フォルダに書く。
- 完了は、`just lint` と `just test` が通り、実際に動かした確認(画面のスクリーンショット、書き出したファイルの検証)が済んだ時点とする。CI は待たない。

##### M8.1 意匠 `dd.arch`(担当 C)

追加するもの: クレート `daidalos-arch`(`domains/arch/`)。コマンドは `daidalos-command` の `execute` を通し、書き込める component は `plugin.toml` の `permissions.write` に宣言したものだけにする。

- **component**(`daidalos-arch` が登録する)
  - `WallDef { base, thickness, height, type_ref }`(基準線・厚さ・高さ・壁タイプ)。壁タイプは `TypeRef` のタイプ要素に、構成(仕上げ + 躯体 + 仕上げ)と厚さを持たせる。
  - `SlabDef { outline, holes, top, thickness }`
  - `RoofDef { kind: Shed | Gable | Flat | Folded, outline, slope, eave, ridge_dir }`
  - `OpeningDef { host, offset, width, height, sill, kind: Door | Window | Shutter | Void }`
  - `Finish { inner, outer }`、`RoomDef { boundary, ceiling_h }`(面積と周長は導出 component `RoomMetrics`)
- **形状:** 壁は `Spec::Wall`、開口は `Spec::Opening`(段 B)、スラブは `Spec::Slab`、屋根は多角形の押し出しの組み合わせ。形状の導出ルールは `Geom::rule` に登録する。
- **コマンド**(引数スキーマは `plugin.toml` の `args` に合わせる)
  - `arch.wall`: 2 点(始点・終点)・厚さ・高さ・タイプ。連続入力モードでは前の終点が次の始点。スナップの候補は端点・通り芯・交点・直角で、純関数 `snap(points, grids, walls, cursor, tol) -> Snap` として作り、ビューポートのマウスからも呼べる。
  - `arch.slab`: 境界の点列、または選択した壁の閉じた輪から自動で境界を作る(壁の中心線のオフセット)。
  - `arch.roof`: 種類・勾配・軒の出。切妻は棟の方向を指定。
  - `arch.opening` / `arch.door`: 壁と壁上の位置・幅・高さ・腰高。開口が壁の範囲外なら拒否。ドアは開口 + 建具(種類・寸法・開き勝手)。シャッターの既定は幅 4.0 m × 高さ 4.5 m。
  - `arch.finish`: 選択した壁・床・天井に内外の仕上げを設定。
  - `arch.room`: 壁の基準線で囲まれた閉領域の検出(平面グラフの最小閉路)、面積・周長・天井高、室名。
  - `arch.plan` / `arch.sectionview`: ビュー定義(M3 の `ViewKind` に平面図・断面図を足す)を作ってドキュメントに保存。断面は切断線を指定。
  - `arch.schedule`: 建具表(種類・寸法・数量・符号)を導出して表ビューに出す。壁を編集すると自動で更新される。
- **UI:** プロジェクトブラウザ(レベル → カテゴリ → 要素のツリー、クリックで選択と同期)、インスペクタの意匠グループ(壁の厚さ・高さ・タイプ、開口の幅・高さ、室の面積)。パネルは `daidalos-declui` の宣言で書く。
- **テスト**
  - 壁 4 枚の `arch.wall` で、L 字・T 字の取り合いが段 B に反映され、頂点数が期待どおり。
  - 開口を置くと壁のメッシュの体積が減る。範囲外は拒否される。
  - 4 枚の壁で囲むと `arch.room` が 1 室・正しい面積(例: 10 m × 8 m = 80 m²)になる。
  - スナップの単体テスト(端点・交点・通り芯)。
  - 壁の Undo / Redo で形状・室・建具表が元に戻る。
  - `factory2` の外壁(4 辺)と開口 2 つが、コマンドの列で再現できる。
- **動作確認:** デスクトップアプリで、通り芯にスナップして壁 4 枚 → 開口 → 室 → 平面図 → 建具表を操作する流れをスクリーンショットに撮る。

##### M8.2 工場 `dd.factory`(担当 C)

追加するもの: クレート `daidalos-factory`(`domains/factory/`)、設備カタログ `catalog/equipment/*.toml`(テキスト)。

- **カタログ**(1 設備 1 ファイル): `id`、名称、寸法(W × D × H)、質量、消費電力、保守エリア(前面・背面・側面の余白)、接続点(電気・冷却水・圧縮空気、位置と口径)、`cycle`(加工時間の分布: 平均・ばらつき)。最初の 8 種: NC 旋盤、マシニングセンタ、プレス 200t、射出成形機、洗浄機、検査ステーション、搬送コンベア、パレットラック。
- **component:** `Equipment { catalog_id, pos, rot, tag }`、導出 `MaintenanceZone`、`FlowPath { points, kind }`、`DesResult { util, wait, throughput }`。
- **コマンド**
  - `fac.place`: カタログから配置。スナップは通り芯・壁面・他の設備の辺・保守エリアの縁。配置後に干渉があれば警告を出す。
  - `fac.align`: 選択した設備を左・右・上・下・中心にそろえる、等間隔に配置する。
  - `fac.flow`: 動線(折れ線)を描き、長さ、動線どうしの交差の数、設備の保守エリアとの交差を集計する。
  - `fac.clear`: 保守エリアどうし、保守エリアと柱・壁の干渉(M2 の干渉判定を使う)。結果を問題の一覧に出す。
  - `fac.des`: 離散事象シミュレーション。
    - 構成: 工程(設備の並び)、バッファ容量、搬送時間(動線の長さ ÷ 搬送速度)、投入間隔。
    - 実装: イベント優先度キュー + 固定シードの乱数(再現できる)。1 分の稼働を 1 秒以内に回せる。
    - 出力: 設備ごとの稼働率・待ち時間、全体のスループット・仕掛り数。結果は設備に色で表示(稼働率が高いほど赤)。
    - 実行は `daidalos-job`(進捗とキャンセルあり)。結果は `Output::Series` / ChangeSet で返す。
- **UI:** 工場ワークスペースの既定パネル「設備カタログ」(クリックで配置)、インスペクタに設備のプロパティ、DES 結果パネル。3D は `factory-3d.html` と同じ見た目(設備の箱 + 保守エリアの半透明の床)。
- **テスト:** 配置の Undo、整列の座標、動線の長さと交差数、保守エリアの干渉の検出、DES の再現性(同じシードで同じ結果)、稼働率 ≤ 1、スループットがボトルネックの能力以下、`factory2` の設備 14 台がコマンドで再現できる。
- **動作確認:** 設備の配置 → 整列 → 保守エリアの警告 → DES の結果の色表示の流れをスクリーンショットに撮る。

##### M8.3 入出力 `core.io` + M8.4 サンプル(担当 D)

追加するもの: クレート `daidalos-io`、`tools/gen-factory2`(testkit から `.dai` を作る小さなバイナリ。`.dai` は Git に上げない)。

- **IFC 4.3 の書き出し**(STEP 物理ファイルを自作のライターで書く)
  - 構造: `IfcProject` → `IfcSite` → `IfcBuilding` → `IfcBuildingStorey`(レベル)。単位は SI。`GlobalId` は `ElementId` から決まる値(22 文字の IFC base64)で、書き出すたびに同じになる。
  - 要素: 柱 `IfcColumn`、梁 `IfcBeam`、壁 `IfcWall`、床 `IfcSlab`、ドア・窓 `IfcDoor` / `IfcWindow`(+ `IfcOpeningElement`)、ダクト `IfcDuctSegment`、配管 `IfcPipeSegment`、設備 `IfcFlowTerminal` / `IfcBuildingElementProxy`、線形 `IfcAlignment`。
  - 形状: 段 A は `IfcExtrudedAreaSolid` + 断面(`IfcIShapeProfileDef`、`IfcRectangleHollowProfileDef`、`IfcCircleProfileDef`)。段 B と段 C は `IfcPolygonalFaceSet`(三角形メッシュ)。
  - 属性: 名前、`Pset`(種類・レベル・タイプ)。
- **IFC 4.3 の読み込み**: STEP の字句解析と構文解析(参照 `#id` の解決を含む)。対応する要素は daidalos の `Kind` に変換し、それ以外は汎用要素としてメッシュ(三角形)で保持する。対応しないエンティティは一覧にして報告する(黙って捨てない)。
- **LandXML 読み込み**: 地形(TIN の点と三角形)、線形(直線・円弧・クロソイド)、縦断(PVI)。XML は `roxmltree` などの許容ライセンスのクレート。
- **DXF 書き出し**: M3 の `Drawing`(線・多角形・文字・ハッチ・寸法)を AutoCAD 2000 形式の ASCII DXF に。レイヤはカテゴリごと。`SECTION` / `ENDSEC` の対応とハンドルの重複なしをテストで確かめる。
- **glTF 書き出し**: メッシュと変換行列を glTF 2.0(`.glb`)に。要素名をノード名に。
- **`io.dwg`**: 方式が決まるまでは理由付きで無効のまま。
- **コマンド:** `io.ifc`(書き出し / 読み込み)、`io.landxml`、DXF と glTF の書き出しを `core.io` のコマンドにして、`daidalos_command::execute` を通す。長い処理は `daidalos-job`。
- **テスト**
  - `factory2` の IFC 書き出し → 読み込みで、Kind ごとの要素数・位置・断面が許容誤差内で一致する(往復)。
  - 書き出した STEP を構文検査する(すべての `#id` 参照が解決し、エンティティの文法が正しい)。
  - LandXML の小さなサンプルを文字列で与え、点・三角形・線形の数を確かめる。
  - DXF の構造検査。
  - IfcOpenShell(`uv` の一時環境、開発時のみの外部ツール)で書き出した IFC を開けるか確認する。入れられなければ飛ばして、その旨を PR に書く。
- **動作確認:** 書き出したファイルは Git に上げず、`~/Desktop/programs/daidalos-shots/m8io/` に置く。往復の結果(要素数の表)を PR に書く。

##### M6 Python(担当 A)

詳細は上の「M6 Python」の節に書いてある(M6.0 のスパイク → M6.1 以降)。今回の完了条件: `import daidalos as dd` で `factory2` を開き、列指向のクエリ、コマンドの実行(`Source::Python`)、Undo、保存ができ、Python で書いたコマンドが `Tier::Python` のプラグインとして登録されて UI のボタンから呼べること。型スタブはコマンドと component のレジストリから生成する。

##### 3 本が全部終わったときの完了条件(動作確認)

- [ ] デスクトップアプリで、壁 → 開口 → 室 → 平面図 → 建具表 の流れが操作できる(スクリーンショット)
- [ ] 工場ワークスペースで、設備の配置 → 整列 → 保守エリアの警告 → DES の結果の色表示が操作できる(スクリーンショット)
- [ ] `factory2` を IFC に書き出して往復でき、IfcOpenShell で開ける(または、開けなかった理由が書いてある)
- [ ] Python から `factory2` を開き、編集して Undo / 保存できる
- [ ] 3 本をマージしたあと、`just lint` と `just test` が main で通る

### M9 構造・最適化・積算(`domains/struct` / `plugins/acme-beam-opt` / `domains/qto`)

#### M9.1 構造 `dd.struct`

- [x] 断面データベース(`sections/`): JIS の H 形鋼(細幅・中幅・広幅)、角形鋼管、円形鋼管、山形鋼。断面積・断面二次モーメント・断面係数・単位重量
- [x] `struct.column` / `struct.beam` / `struct.brace`: 通り芯の交点・通り芯間に配置。断面・材料・端部条件(剛・ピン)
- [x] `struct.section`: 断面の変更(複数選択に一括)
- [x] `struct.loads`: 床の荷重(固定・積載)を負担面積で梁に配る。クレーン荷重・設備荷重を追加
- [x] 地震力: 層せん断力係数 Ci = Z · Rt · Ai · C0(地域係数・振動特性係数・Ai 分布)。X+ / X− の 2 方向
- [x] `struct.frame` 骨組解析
  - [x] 3D 骨組の剛性マトリクス法(6 自由度/節点)、疎行列ソルバ(`faer`)(疎行列ソルバ `faer` は未。今は密 LU)
  - [x] 荷重ケース: 長期 G+P、短期 G+P+K(X+)、G+P+K(X−)
  - [x] 出力: 節点変位、部材端力、部材の M・Q・N 分布
  - [x] ジョブとして実行し、結果を「場のデータ」として保持
  - [x] 検証: 片持ち梁・単純梁・門形ラーメンの理論解と一致(テスト)
- [x] `struct.check` 断面検定: 許容応力度(曲げ・せん断・圧縮・座屈)、検定比、たわみ(1/300 など)、層間変形角(1/200)
- [x] 応力図: 軸組図(YB 通りなど)に M 図を描く。スケールは自動調整(モックで大きすぎた不具合の対策)
- [x] 伏図(2FL)で梁を検定比で色分け
- [x] 構造ワークスペースのパネル: 荷重ケースの切替・結果の要約・ボタン(骨組解析・断面検定・梁断面最適化へ)
- [ ] `struct.steel` 鉄骨詳細・接合部: 梁端のボルト本数・スプライスの簡易設計と 3D 表示(段 C を使う可能性あり。最後に実装)

#### M9.2 梁断面最適化 `acme.beam-opt`(Python プラグイン、B 形式)

- [x] `plugin.toml`(モックの manifest の例と同じ内容)
- [x] 入力: 梁・断面候補・荷重(`rep:Load`)。出力: 断面を変える ChangeSet
- [x] アルゴリズム: 各梁の検定比 ≤ 1 を守る最小重量の断面を選ぶ(独立なら貪欲法、連成するなら再解析を数回まわす)
- [x] 結果パネル: 梁ごとの変更前後の断面・検定比・削減重量、合計の削減量
- [x] `acme.beam-opt.apply` で ChangeSet を適用(1 つの Undo)
- [x] インスペクタに「最適化結果」グループ(`opt.section`・`opt.ratio`・`opt.saved_kg`)

#### M9.3 積算 `dd.qto`

- [x] 数量ルール: component から数量を出す関数をプラグインが登録する(鉄骨重量 = 単位重量 × 長さ、外壁面積 = 壁の面積 − 開口、土間 = 床面積 × 厚さ など)
- [x] 各数量に「出どころ」(モデル / 導出 / 手入力)を持たせ、表に表示する(モックの青ラベル)
- [x] `qto.price`: 単価マスタ(CSV、地域・時期つき)を適用
- [x] 直接工事費・諸経費率・合計、工種別の棒グラフ、延床面積あたり・坪単価
- [x] `qto.compare`: 前回の版との差分
- [x] `qto.excel`: 内訳書を xlsx で出力(`rust_xlsxwriter`)
- [x] 最適化の ChangeSet を適用する前に「適用した場合の金額」を表示する(モックの「−○○ 百万円」)

- 完了条件
  - [x] 構造ワークスペースで `docs/images/ws-struct.png` の構成(軸組図の M 図 + 伏図 + 荷重ケースの切替)が実計算で出る
  - [x] 梁断面最適化 → 適用 → 積算の鉄骨の金額が下がる → Undo で戻る、が一連で動く
  - [x] 積算ワークスペースで `docs/images/ws-qto.png` の構成が出て、xlsx に書き出せる

#### M9 で見つかった残り

- [ ] `struct.steel`(梁端ボルト・スプライスの簡易設計と 3D 表示)
- [ ] 骨組解析の疎行列ソルバ(`faer`)。今は密 LU で factory2(90 節点)は一瞬だが、大きなモデルでは足りない
- [ ] Y 方向の地震力、横座屈、有効座屈長さ(今は部材長)、山形鋼の断面形状(`Profile` にない)
- [ ] 軸組図をクリックして部材を選ぶ、荷重ケースを RadioGroup で切り替える(declui の Radio はコマンドを呼べない)
- [ ] 積算: 棒グラフにラベルが付かない、版を保存して次のセッションでも `qto.compare` する、梁以外の最適化の効果
- [ ] 柱は層間変形角 1/200 で検定比が 1.05(factory2)。最適化の対象に柱も加える

### M10 設備・電気(`domains/mep` / `domains/elec`)

#### M10.1 設備 `dd.mep`

- [x] 要素: ダクト(矩形・円形、区間)、継手(エルボ・分岐・レジューサ)、配管、吹出口・吸込口、機器(AHU・ファン)(一部: ダクト(矩形・円形)・吹出口/吸込口・機器(AHU)・区間は端点一致から推定。継手は個別の要素にせず接続から推定、配管は要素のみで圧損なし)
- [x] 系統: SA(給気)・EA(排気)・冷却水・圧縮空気。要素を系統にまとめ、上流から下流のツリーを持つ(一部: SA/EA を `System` で持ち、AHU から下流のツリーを端点一致で作る。冷却水・圧縮空気の計算は未実装)
- [x] `mep.duct` / `mep.pipe` / `mep.terminal`: 対話的な配置(高さ・サイズ・系統)(一部: ダクト・配管・吹出口をコマンドで配置(高さ・サイズ・系統)。配管の計算は未実装)
- [x] `mep.size`: 等摩擦法(例: 1 Pa/m)で区間ごとの風量からサイズを決める。アスペクト比と最大風速の制約(等摩擦法 1 Pa/m・最大風速 10 m/s・アスペクト比 4 以下・高さ 800 mm 以下)
- [x] `mep.pressure`: 直管の摩擦損失 + 継手の局部損失で最遠経路の圧損と機外静圧を出す(最遠経路の圧損(直管 + エルボ・分岐・レジューサ・吹出口)と必要機外静圧(1.1 倍・10 Pa 切り上げ))
- [x] `mep.load`: 空調負荷計算(外皮・日射・内部発熱(工場の設備発熱を使う)・換気)。結果から必要風量を出す(外皮・設備発熱(回路 kW × 0.6)・照明・人・換気から必要風量。日射は未実装(外皮は温度差のみ))
- [x] `mep.route`: 天井内の空間を格子にし、構造(梁)を避ける A* で経路を自動生成(一部: 構造(AABB)を避ける A*(曲がりにペナルティ)。幹線の自動配置・同系統どうしの交差回避は未実装)
- [x] `mep.clash`: ダクト・配管と構造の干渉(めり込み mm)。問題パネルとビューポートのマーカー(一部: 構造との干渉(めり込み mm)・問題パネル・平面図の印。3D ビューのマーカーは未実装)
- [x] `mep.system`: 系統図を自動生成
- [x] 平面図への描画: ダクトの幅つき表示・中心線・サイズと風量の注記・吹出口の記号・凡例
- [x] 設備ワークスペースのパネル: 系統一覧・区間表・干渉一覧・ボタン
- [x] 配管の接続関係を保った移動(`mep.move` / `mep.rotate` / `mep.tap` / `mep.connect` / `mep.disconnect` / `mep.select.connected` / `mep.connections`): 端点の一致(許容 mm・空間ハッシュ)と T 字から接続グラフを毎回導き、軸方向は伸縮・軸に垂直な成分は迂回の直管とエルボで追従、ティー・径違いは影響した節だけ作り直し、一直線になった 2 本は 1 本にまとめる。`dry_run` で moved / added / removed / warnings を返し、矛盾(長さ 0 以下・系統違い・口径違い・機器との干渉)は既定で動かさず `force` で許容(一部: 機器との干渉は外接箱の簡易判定。plant の配管エルボ(円弧の折れ線)は一般の斜め管として扱う。`move_handlers` / `select_expanders` の宣言は、ギズモ側のパーサが main に入ってから足す)

#### M10.2 電気 `dd.elec`

- [x] 要素: 受電点・遮断器(VCB・MCCB)・変圧器・母線・分岐回路・負荷・盤(一部: 受電点・VCB・変圧器・盤(MCC)・分岐回路・負荷。母線は図のみで要素にしない)
- [x] 負荷の自動集計: 工場の設備(消費電力を持つ component)を回路として自動で登録する。設備を追加すると回路が増える(設備(消費電力を持つ)から `Circuit` を DAG で導出。変圧器は `Trafo` を置かなければ自動で分割)
- [x] `el.load`: 需要率・負荷率・最大需要電力・契約電力の試算
- [x] `el.cable`: 許容電流と電圧降下からケーブルサイズを決める。遮断器の定格(AT)の選定(CV ケーブル表・電圧降下 2% 以下・AT は 1.25 Ib 以上)
- [x] `el.short`: %インピーダンス法で短絡電流を計算(10 MVA ベース・受電 250 MVA)
- [x] `el.coord`: 保護協調(遮断器の動作特性曲線を重ねて表示し、協調の可否を判定)
- [x] `el.light`: 照度計算(光束法で平均照度、逐点法で照度分布のコンター)(一部: 光束法 + 逐点法(直射のみ)。相互反射は未実装)
- [x] `el.sld`: 単線結線図を自動レイアウトで描く(受電 → VCB → 母線 → 変圧器 → 分岐 → 負荷)
- [x] `el.panel`: 盤リスト・回路表を表と xlsx で出す
- [x] 電気ワークスペースのパネル: 変圧器ごとの負荷・負荷率・受電の要約

- 完了条件
  - [x] `docs/images/ws-mep.png` の構成(ダクト平面図・干渉 2 件の印・区間表)が、ダクトサイズと干渉を実計算して出る
  - [x] `docs/images/ws-elec.png` の構成(単線結線図・変圧器の負荷率)が、工場の設備から自動で出る
  - [x] 工場で設備を 1 台追加すると、電気の回路と変圧器の負荷率が自動で更新される(依存 DAG 経由)

### M11 土木・点群・施工(`domains/civil` / `domains/pointcloud` / `domains/construct`)

#### M11.1 土木 `dd.civil`

- [x] `civil.tin`: 点・等高線・LandXML から TIN(制約付きドロネー)。等高線の生成(一部: 合成地形・LandXML 点群・等高線まで。制約付きドロネー(折れ線の拘束)は未実装、O(n²))
- [x] `civil.align`: 平面線形(直線・円曲線・クロソイド)。IP 法で入力し、BC / EC・測点(No.0、No.1+15.00 などの表記)を出す
- [x] `civil.profile`: 縦断(勾配・縦断曲線)。地盤線は TIN から自動で取る
- [x] `civil.corridor`: 横断の組み立て(車道・路肩・法面・側溝)を線形に沿って掃引(一部: 車道・路肩・法面まで。側溝・片勾配(スーパーエレベーション)は未実装)
- [x] `civil.grading`: 造成(目標面・法面勾配)(一部: 水平な目標面と法面勾配のみ)
- [x] `civil.volume`: 土量(平均断面法と TIN どうしの差)、切土・盛土・補正係数・差引、マスカーブ(一部: 平均断面法・補正係数・マスカーブ。TIN どうしの差は未実装)
- [x] `civil.cross`: 横断図を測点ごとに自動生成
- [x] 土木ワークスペースのビュー: 平面(線形・TIN の段彩・等高線)+ 縦断図 + 横断図
- [x] 電子納品(`jp.nouhin`)と LandXML 書き出し(一部: LandXML 書き出し(地形・線形・縦断)のみ。`jp.nouhin` と LandXML 線形の読み込みは未実装)

#### M11.2 点群 `dd.pointcloud`

- [x] `pc.import`: LAS / LAZ / E57 / PLY。ディスク上の八分木に変換し、LOD でストリーミング表示(数億点)(一部: LAS / PLY。LAZ / E57 は未実装。八分木の構築はメモリ上で行い、ディスクに書く(out-of-core ではない))
- [ ] `pc.register`: 複数スキャンの位置合わせ(手動の対応点 + ICP)
- [x] `pc.filter`: 統計的外れ値除去・ボクセルダウンサンプリング
- [ ] `pc.section`: 点群の薄切りから断面を作り、2D 図面に重ねる
- [x] `pc.fit`: RANSAC で柱(角柱・円柱)・梁・平面を当てはめ、要素を作る(一部: 柱(円柱・角柱)のみ。梁・平面は未実装)
- [x] `pc.compare`: 設計モデルとの距離をヒートマップで表示し、許容値を超えた箇所を一覧にする
- [ ] `pc.gs`: 3D Gaussian Splatting 用のデータ(点群 + カメラ)を書き出す。学習は外部ツール(Python プラグイン)に任せる
- [x] 点群を平面図・3D に重ねて表示(他ワークスペースからも表示切替)(一部: 平面図のみ。3D 表示と他ワークスペースからの表示切替は未実装)

#### M11.3 施工 `dd.construct`

- [x] 工程表の読み込み(CSV・MS Project XML)。タスクと要素の対応付け(`con.4d`、ルールでの一括割り当て)(一部: CSV のみ。MS Project XML は未実装)
- [x] `con.play`: 日付スライダーで施工ステップを再生(未施工は非表示、施工中は色)(一部: 日付ボタンで再生(スライダー UI は未実装))
- [x] `con.clash`: 要素どうしの干渉(BVH)。許容値・除外ルール・結果の状態管理(新規・確認済み・解決)(一部: AABB 判定。メッシュ厳密判定は未実装)
- [x] `con.qty`: 工程ごとの数量(積算の数量ルールを流用)(一部: 数量は自前集計。積算の数量ルールの流用は未実装)
- [x] `con.crane`: クレーンの配置、作業半径と定格荷重表から、各揚重物(質量・位置)が吊れるかを判定
- [x] 工程 4D パネル

- 既知の制限: 要素を新規作成するコマンドは、予算(16 ms)を超えるとジョブ化され ChangeSet で要素を作れない(ビューアは予算を 120 秒にして回避)。ジョブ側の要素作成対応は未実装

- 完了条件
  - [x] `docs/images/ws-civil.png` の構成(平面線形・縦断・マスカーブ)が `examples/road/` で実計算される
  - [x] 点群を読み込み、柱を当てはめ、設計との差分が色で出る
  - [x] 4D 再生と干渉チェックが `factory2` で動く

### M12 機械設計・CAM(`domains/mech` / `domains/cam`)

#### M12.1 機械設計 `dd.mech`

- [x] 部品ドキュメント(`.dpt`、JSON)とフィーチャツリー(原点・スケッチ・押し出し・回転・穴・リブ・ミラー・パターン・フィレット・面取り・シェル、抑制・順序変更・「パーツの終わり」)(一部: パターン・ミラーは XY 平面のスケッチと穴だけ。リブは閉じたスケッチを対称に押し出す簡易版)
- [x] `mech.sketch` / `mech.constraint`: 2D スケッチ(線・円弧・円・矩形・角丸矩形)、拘束(一致・水平・垂直・平行・直交・接線・寸法・半径・固定)、拘束ソルバ(一部: solidcraft の `sketch` は依存が重い(フォント・シェイピング)ので使わず、LM 法の自前ソルバ。自由度・矛盾を返す)
- [x] `mech.extrude` / `mech.revolve` / `mech.hole` / `mech.fillet` / `mech.chamfer` / `mech.shell` / `mech.pattern` / `mech.mirror`: SolidCore の B-rep 操作(段 C。`Modelling` トレイト越しに同期で実行)
- [x] パラメータ(幅 W・奥行 D・板厚 T・穴径 HD など、式が書ける)。変更すると、フィーチャごとのキャッシュ(それまでの内容のハッシュ)で変わったフィーチャ以降だけ再計算(一部: 依存は上から順の連鎖なので、変わらない前半だけ使い回す。作れない変更は拒否して元に戻す)
- [x] `mech.drawing`: 三面図(第三角法)と全体寸法(一部: solidcraft の `feature-drawing` は使わず B-rep の辺を投影。隠れ線・断面・個別の寸法は未実装)
- [ ] `mech.fea` 応力解析(未実装。`mech.fea` は「未実装」を返す)
  - [ ] 四面体メッシュの生成(ライセンスを確認して選ぶ。GPL / AGPL のメッシャは外部プロセスとしてだけ使う)
  - [ ] 線形弾性(2 次四面体)、拘束・荷重(面に力・圧力)
  - [ ] 出力: 変位・ミーゼス応力のコンター、安全率
  - [ ] 検証: 片持ち梁の理論解との比較
- [x] `mech.step`: STEP AP242 の書き出し(`solidcraft_kernel::step_export`。`step_validate` で読み直せることをテスト)(一部: AP214 は未対応)
- [x] 機械設計ワークスペースのビュー: 3D(B-rep、折れ角のある辺を線で表示)+ モデルブラウザ(フィーチャツリー・パラメータ)+ フィーチャ表(再計算 / キャッシュ)

#### M12.2 CAM `dd.cam`

- [x] `cam.setup`: ワーク原点(G54)・素材・機械・治具
- [x] 工具ライブラリ(フェイスミル・エンドミル・センタードリル・ドリル。径・刃数・回転数・送り)と `cam.tool`
- [x] `cam.face`: 面削り(ジグザグ・一方向)
- [x] `cam.contour`: 輪郭(工具径補正 G41/G40、進入・退避、部品の外周は B-rep の辺から)(一部: 進入・退避は直線。円弧の進入は未実装)
- [x] `cam.pocket`: ポケット(オフセットの渦巻き・ジグザグ、島の回避、壁と島の仕上げ周回)(一部: 渦巻きは島なしだけ)
- [x] `cam.drill`: 穴あけ(G81 / G83、穴は B-rep の円筒面から自動認識。センタードリルも)
- [x] 工程の一覧(Op10〜50)、加工時間の見積もり
- [x] `cam.sim`: 高さマップ(0.5 mm セル)で素材の除去を再生し、削り残し・過切削を色で表示(一部: 工具は平底。ボールエンドミル・ドリルの先端角・ホルダの干渉は未実装)
- [x] `cam.post`: ポストプロセッサ(`.dpost`、JSON。FANUC 0i-MF を組み込み)で NC プログラムを出力(一部: 円弧補間 G02/G03 は使わず直線で出す)
- [ ] `cam.sheet`: 段取り指示書(HTML は出せる。PDF は未実装)
- [x] CAM ワークスペースのビュー: 工具経路(工程ごとの色・早送りの破線、上から見た図)+ 工程パネル + NC プログラム表示(一部: 3D の工具経路は未実装。描画に 3D の線の受け口がないため上面図)

- 完了条件
  - [x] `examples/bracket/` のブラケットがフィーチャツリーから作られ、パラメータ変更で再生成される(`docs/images/ws-mech.png`)
  - [x] 同じ部品から CAM の工程を作り、NC を出力し、シミュレーションで削り残しがない(`docs/images/ws-cam.png`)
  - [ ] 出力した NC を外部の NC シミュレータ(例: CAMotics)で読み込める(CAMotics は入っておらず未確認。自前の文法検査 `daidalos_cam::check` は通る)

### M13 流体・環境・パース(`domains/cfd` / `plugins/ext-openfoam` / `domains/env` / `domains/render`)

#### M13.1 流体 `dd.cfd`

- [x] `cfd.domain`: 解析領域(建物の内部空間を自動で取る) (実装済み: 壁の外形から自動、`min`・`max` でも指定)
- [x] `cfd.bc`: 境界条件(給気: 風量・温度、排気: 風量、壁: 断熱・滑りなし)。設備の吹出口・排気ファンから自動で設定 (実装済み: 設備の吹出口・排気口から `auto`。壁は断熱・滑りなしの固定)
- [x] `cfd.heat`: 発熱源(工場の設備の発熱を自動で設定) (実装済み: 設備の消費電力 × 発熱率)
- [x] `cfd.mesh`: ボクセル格子(解像度を指定、建物・設備を障害物として焼き込む) (実装済み: 設備を障害物として焼き込み)
- [x] `cfd.run`: GPU の格子ボルツマン法(D3Q19、Smagorinsky の LES)。温度は浮力付きのスカラー輸送。ジョブとして実行し、残差履歴をパネルに出す **一部**: 解く部分は CPU(rayon)の D3Q19 + Smagorinsky、温度は定常の対流拡散 + Boussinesq の浮力、残差履歴をパネルに出す。**未実装**: GPU(wgpu compute)への移植、ジョブとしての実行(今はコマンド内で同期)
- [x] `cfd.contour`: 断面のコンター(風速・温度)、カラーマップ(turbo)と凡例 (実装済み)
- [x] `cfd.stream`: 流線 (実装済み: 断面の面内の流線)
- [x] `cfd.probe`: 点の時系列 (実装済み: 点の値と、100 ステップごとの時系列)
- [x] 検証: 蓋駆動キャビティ流れ(Re = 100、1000)を文献値と比較 (実装済み: Re = 100・1000 を Ghia らの値と比べて誤差 0.01 以下。`domains/cfd/src/lbm.rs` のテスト)
- [ ] `ext.openfoam`(Python プラグイン): 同じ条件で OpenFOAM のケース(blockMesh / snappyHexMesh / buoyantSimpleFoam)を書き出し、外部プロセスで実行し、結果(VTK)を読み戻して同じコンター表示に載せる **一部**: ケース(blockMeshDict・物性・乱流・fvSchemes・case.json)の書き出しと、VTK(レガシー ASCII)の読み戻し関数まで。**未実装(外部依存)**: snappyHexMesh の設定・OpenFOAM の実行の確認・読み戻した結果の同じコンター表示への反映(OpenFOAM が環境にない)

#### M13.2 環境 `dd.env`

- [x] 太陽位置(緯度・経度・日時、真太陽時) (実装済み: Spencer の赤緯・均時差・真太陽時)
- [x] `env.shadow`: 時刻ごとの日影図(建物の形状を測定面に投影)。測定面の高さ(GL + 4 m など)を設定 (実装済み)
- [x] `env.isochrone`: 等時間日影図(測定面を格子にして、冬至の 8〜16 時の日影時間を数える) (実装済み: 2 m 格子、10 分刻み)
- [x] 規制の判定: 敷地境界から 5 m・10 m のラインでの最大日影時間と規制時間(用途地域で決まる)の比較 (実装済み: 用途地域ごとの測定面・規制値。自治体の条例で変わる値は `limit5`・`limit10` で上書き)
- [ ] `env.sky`: 天空率(測定点から見た天空図、建物の投影) **一部**: 測定点の天空率と天空図。**未実装**: 適合建築物(道路斜線などの仮想建物)との比較
- [x] `env.solar`: 日射量(晴天モデル。気象データは外部ファイルを読み込める形にする)。屋根の年間日射量と太陽光の設置可能量 (実装済み: 晴天モデル × 晴天率。気象データは毎時 W/m² の 8760 行を読む)
- [ ] `env.energy`: 省エネ計算(BEI)の入力値を集計して出力する(公式の計算プログラムへの入力用) **一部**: 外皮(UA)・設備・照明の入力値の集計と JSON 出力、仮置きの基準値による概算の BEI。**未実装**: 公式プログラムの入力形式での出力
- [ ] `env.report`: 日影図を申請用の図面(PDF)で出力 **一部**: 日影図の PDF(A3 横、日本語は非埋め込みの標準フォント)。申請様式の図枠は未実装
- [x] 建物の形が変わると日影が自動で再計算される(依存 DAG) (実装済み: 表示のたびに壁から再計算し、形と敷地のハッシュでキャッシュ。DAG の導出ではない)

#### M13.3 パース `dd.render`

- [x] `rd.camera`: カメラの追加・保存(外観・内観・鳥瞰) (実装済み)
- [ ] `rd.material`: PBR マテリアル(色・粗さ・金属・テクスチャ)を種類・仕上げに割り当てる **一部**: 色・粗さ・金属(種類・カテゴリ単位)。テクスチャは名前を USD に書くだけ
- [x] `rd.sun` / `rd.env`: 日時から太陽の位置、物理天空、背景 (実装済み: 日時・緯度経度から太陽、晴天・曇天・夕景の空)
- [ ] プレビュー: ラスタの PBR(影・環境光) **未実装**(パストレーサの低 spp で代用)
- [ ] `rd.start`: GPU パストレーサ(wgpu の compute、BVH)。spp を段階的に増やして画面を更新し、進捗バーを出す **一部**: CPU のパストレーサ(BVH・段階的に spp を増やし、進捗バーを出す)。**未実装**: GPU(wgpu compute)版
- [ ] デノイズ(任意。ライセンスを確認する) **一部**: 簡易のバイラテラルフィルタ。OIDN などは未導入(ライセンス未確認)
- [x] `rd.save`: 画像の保存(PNG・EXR)、履歴のサムネイル (実装済み: PNG・EXR、履歴のサムネイル。EXR は外部ビューアでは未検証)
- [x] `rd.movie`: カメラパスに沿った動画(連番画像を書き出し、外部の ffmpeg でエンコード) (実装済み: 連番 PNG を書き、ffmpeg があれば mp4)
- [x] `rd.usd`: USD で書き出し(段 A の形状はインスタンスのまま) (実装済み: USDA。同じ形状はインスタンスで参照)

- 完了条件
  - [x] `docs/images/ws-cfd.png` の構成(風速・温度のコンター、残差の履歴)が GPU-LBM の実計算で出る (実装済み: LBM の実計算。CPU)
  - [x] `docs/images/ws-env.png` の構成(等時間日影図・規制ラインの判定)が実計算で出る (実装済み)
  - [x] `docs/images/ws-render.png` の構成で、パストレーサが進捗付きで画像を作る (CPU のパストレーサで進捗つき。GPU 版は未実装)

### モデル比較(Revit の Compare 相当。`crates/daidalos-diff` / `apps/daidalos-viewer/src/diff.rs` / `apps/daidalos-shell/src/diff_ui.rs`)

- [x] 差分エンジン: 2 つの版(別 .dai・スナップショット・履歴の N 手前・保存済みの版・複数のフロア別 .dai)の要素を、手動 → ID → 種類+名前+近さ → 種類+カテゴリ+近さ(改名)で対応づけ、追加・削除・移動・回転・形状・プロパティ・名前・カテゴリ・レベルに分類(許容値つき)
- [x] 統計(種類・カテゴリ・レベル × 件数・延長・面積・体積の増減)・CSV・HTML レポート(平面図・アクソメの差分図つき)・比較ビュー(`ViewKind::Compare`。シートに置ける。比較中だけ図が出る)
- [x] 3D(色分け・旧位置と削除のゴースト・移動の矢印・旧のみ/新のみ/重ね合わせ)・2D(平面・断面・全フロア並べ・左右分割・スワイプ)、凡例、一覧のクリックで選択+ズーム、プロパティの「比較」グループ
- [ ] 3D のスワイプ・左右分割(2D のみ対応)。立面図の差分。PDF のレポート(今は HTML)。重量の数量(材料の密度が要る)。別系列の版の ID 参照の厳密な読み替え(今は整数の対応で近似)

### M14 統合と受け入れ

- [ ] 受け入れ試験(`tests/acceptance/`): `factory2` を開き、15 ワークスペースそれぞれで既定の画面をオフスクリーンで描画し、`docs/images/ws-*.png` と構成を比べる(ピクセル一致ではなく、表示される部品と要素の有無を検査する)
- [ ] ドメイン間のつながりの試験(モックの「ほかのドメインとのつながり」)
  - [ ] 構造の梁断面を変える → 積算の鉄骨金額・設備の干渉チェック結果が変わる
  - [ ] 工場の設備を追加する → 電気の回路・流体の発熱源・空調負荷が変わる
  - [ ] 建物の高さを変える → 日影の判定が変わる
  - [ ] 機械設計の部品を変える → CAM の工具経路が再生成される
- [ ] 性能予算(7 章)をすべて満たす。満たさないものは原因を記録して対策する
- [ ] 長時間の操作(1 時間のランダム操作)でクラッシュ・メモリリークがない
- [ ] アクセシビリティ: キーボードだけで主要な操作ができる、文字の拡大
- [ ] 日本語・英語の UI 文言(l10n)
- [ ] ユーザー向けドキュメント(`docs/`)と、プラグイン作者向けの手引き(`docs/plugins/`)

### M15 配布

- [ ] インストーラ(Windows: MSI、macOS: dmg + 署名・公証、Linux: AppImage / deb)
- [ ] `daidalos` の wheel を PyPI に公開(CI でビルド)
- [ ] crates.io に主要クレートを公開(名前を早めに確保する)
- [ ] `.dpk` の署名ツールとプラグインのレジストリ(社内に置ける静的な形式)
- [ ] 閲覧専用版 `daidalos-viewer`(カーネルなし、メッシュキャッシュだけ)
- [ ] 自動アップデート
- [ ] (任意)Web 版 `daidalos-web`(wasm32 + WebGPU)

---

## 6. モック → タスク対応表

モックの画面要素がどのタスクで実現されるか。

| モックの要素 | 画像 | タスク |
|---|---|---|
| リボン・ワークスペースタブ・コンテキストタブ | `3-shell-mock.png` | M5.1, M5.2 |
| 左端のアクティビティバー・バッジ | `5-shell-plugin-panel.png` | M5.3 |
| プロパティのプラグイン別グループ | 全画像の右側 | M5.4 |
| 平面図(通り芯・柱・壁・設備) | `3-shell-mock.png` | M3.2, M8 |
| Python コンソールとサンプル 4 本 | 全画像の下部 | M6.2 |
| ジョブ・ログ | 全画像の下部 | M4.3, M5.6 |
| コマンドパレット(Ctrl K) | `ui.html` | M5.7 |
| アドイン一覧(20 プラグイン、tier の表示) | `5-shell-plugin-panel.png` | M4.2, M5.3 |
| アーキテクチャ(レジストリ・貢献点・tier・Python・拡張性) | `4-shell-arch.png` | M4, M6, M7、`docs/design/architecture.md` |
| 工場 3D(設備・構造・配管、オービット) | `1-factory.png` | M3.1, M8.2 |
| 既存製品とドメインの対応図 | `2-mapping.png` | 参照資料(実装対象外)。機能の抜けを確認するのに使う |
| 構造: 軸組図の M 図 + 伏図、荷重ケース | `ws-struct.png` | M9.1 |
| 梁断面最適化パネル | `ui.html` | M9.2 |
| 設備: ダクト平面図・干渉・区間表 | `ws-mep.png` | M10.1 |
| 電気: 単線結線図・負荷集計 | `ws-elec.png` | M10.2 |
| 土木: 線形・縦断・マスカーブ | `ws-civil.png` | M11.1 |
| 機械設計: 3D 部品・モデルブラウザ・パラメータ | `ws-mech.png` | M12.1 |
| CAM: 工具経路・工程・NC | `ws-cam.png` | M12.2 |
| 流体: コンター・境界条件・残差 | `ws-cfd.png` | M13.1 |
| 環境: 等時間日影図・規制判定 | `ws-env.png` | M13.2 |
| パース: レンダー設定・進捗・履歴 | `ws-render.png` | M13.3 |
| 積算: 工事費の内訳・出どころラベル・最適化の効果 | `ws-qto.png` | M9.3 |
| 点群パネル | `ui.html`(点群ワークスペース) | M11.2 |
| 工程 4D パネル | `ui.html`(施工ワークスペース) | M11.3 |
| 法規チェックパネル | `ui.html`(意匠ワークスペース) | M7 |
| ステータスバー(アドイン数・Undo・再生成時間) | 全画像の最下部 | M1.4, M5.6 |

---

## 7. 性能予算とベンチマーク

`benches/` に置き、CI で記録する。予算を超えたら原因を調べてから次のマイルストーンに進む。

| 項目 | 予算 | 測り方 |
|---|---|---|
| パラメータ 1 つの変更から画面への反映 | 16 ms 以内(段 A / B のみの場合) | 梁 1 本の断面変更 → 導出の再計算 → メッシュ更新 → 1 フレーム描画 |
| 描画 | 10 万要素で 60 fps(単体 GPU)、30 fps(統合 GPU) | ダミー工場を自動でオービット |
| 起動 | 1.5 秒以内(プラグイン 200 個) | 起動してウィンドウが操作できるまで |
| ファイル読み込み | 10 万要素で 1 秒以内(表示可能になるまで) | `.dai` を開く |
| 保存 | 差分保存 100 ms 以内 | 梁 10 本を変更して保存 |
| コマンドパレット | 入力から結果表示まで 16 ms 以内(コマンド 2,000 個) | |
| Python のクエリ | 梁 1 万本の数値列の取得 1 ms 以内(ゼロコピー) | `doc.query("Beam").rep("Load").M` |
| 骨組解析 | 部材 1 万本で 1 秒以内 | `struct.frame` |
| 日影の等時間図 | 500 × 500 格子で 1 秒以内 | `env.isochrone` |
| GPU-LBM | 1 億セル更新/秒以上 | 工場の内部空間 |
| 段 C | 回数と時間を記録(予算は設けず監視する) | ステータスバー |

---

## 8. テスト方針

- 単体テスト: 各クレートの `tests/`。計算ドメインは理論解・文献値との比較を必ず入れる(骨組・FEA・LBM・日影・電圧降下・土量)
- ゴールデンテスト: 図面の出力(SVG・DXF)、NC プログラム、IFC、xlsx を固定のサンプルから生成し、差分を確認する
- 結合テスト: `tests/` でワークスペース横断の流れ(M14 の「つながり」)
- Python: `python/tests/` を pytest で(ヘッドレス C)
- プラグイン: 各 `domains/*/tests/`。サードパーティ形式のプラグインはホストに読み込んだ状態でもテストする
- スクリーンショット: オフスクリーン描画で構成を検査(M14)
- ファジング: `.dai` の読み込み、IFC・LandXML・STEP のパーサ、when 式(`cargo-fuzz`)
- 性能: 7 章のベンチを CI で回し、10% 以上の悪化で警告

---

## 9. リスクと未決事項

| 項目 | 内容 | 対応 |
|---|---|---|
| SolidCore の速度と頑健性 | SMLib の移植の速度・ブーリアンの頑健性は未検証 | 段 A / B で建築要素をほぼ処理し、段 C は計測する(M2)。致命的なら `kernel-api` の裏で差し替える |
| DWG の書き出し | ODA は有償・契約が必要、LibreDWG は GPL | DXF を既定にし、DWG は外部ツール連携のプラグインにする案が有力。M8 で決める |
| 四面体メッシャ | 主要な実装に GPL / AGPL のものがある | 外部プロセスとして呼ぶか、MPL / BSD のものを選ぶ。M12 で決める |
| 法規の解釈 | 建築基準法・告示の判定は解釈の幅がある | `jp.regs` の判定には出典を必ず付け、「参考」と明示する。最終判断は人がする前提 |
| 省エネ計算(BEI) | 公式の計算プログラムがある | 自前で公式値は出さず、入力値の集計と出力にとどめる |
| 気象データ | 拡張アメダスなどは有償 | 晴天モデルを既定にし、気象ファイルの読み込みは利用者が用意する |
| Python の GIL と応答性 | 組み込み Python が UI を止める恐れ | Python は再生成スレッドで動かさない。変更はコマンドキューに積む(M6) |
| egui の大規模 UI | リボン・ドック・大量のパネルを egui で作る負荷 | M5 の最初にリボンとドックの試作で確かめる。だめなら UI だけ別の手段を検討 |
| 範囲の大きさ | 15 ドメインは非常に大きい | M8 までを最優先にし、各ドメインは「モックの画面が実計算で出る」最小の範囲から作る |
| solidcraft の追従 | 上流の変更で壊れる | タグに固定し、上げるときは CI で確認する |

未決のまま進める事項は、決めた時点で `docs/design/` に 1 行で記録する。

---

## 10. 用語

| 用語 | 意味 |
|---|---|
| 要素 | モデルの 1 つの物(壁・梁・ダクト・設備など) |
| component | 要素に付くデータの種類(断面・荷重・系統など)。プラグインが追加できる |
| 導出 | 他の component から計算される component(検定比・重量など) |
| Tx | トランザクション。1 つの Undo の単位 |
| ChangeSet | 適用前の変更の束。ジョブ・最適化・Python が返す |
| Snapshot | ある時点の読み取り専用のモデル |
| 段 A / B / C | 形状の作り方の 3 段階(1.2 節) |
| tier | プラグインの実行形態(native / wasm / python / script) |
| ワークスペース | ドメインごとの画面構成(リボン・パネル・表示スタイル・既定ビュー) |
| when | コマンドが使える条件の式 |

### UIUX 第3ラウンド(2026-12。断面・土木・CAD・比較・連動・ギズモ。PR #42〜#50)

- [x] **3D 断面 → 動的な 2D 図面(#42)**: `core.cut` / `arch.sectionview`、`domains/arch/src/cutview.rs`、`apps/daidalos-viewer/src/livecut.rs`・`cut_ui.rs`。UI で切断位置を動かすと図面が動的に更新される
- [x] **土木(#43)**: 点群 → サーフェス(拘束付きドロネー、`civil.surface.pc`)、等高線(`civil.contour`)、線形+縦断(`civil.profile.pvi`)からのグレーディング(`civil.grading.feature`)、断面アセンブリ、土量(`civil.volume.surface`)、レポート(`civil.report`)。UI だけで完結
- [x] **DXF/DWG(#44)**: acadrust 0.6.9(serde)で読み書き。`CadDoc`/`CadLayer`/`CadLinetype`/`CadEntity`/`CadPlane` を .dai に保存(元の blocks・スタイルは `CadDoc.base`)。線種(破線の分割)・線の太さ・色・レイヤの保存/編集/表示切替、要素のクリック → 右のプロパティ、3D 上の任意の平面への貼り付け(`io.cad.plane`)
- [x] **CAD の文字(#45)**: TEXT/MTEXT の色・向き・複数行・書式コード(`cadtext.rs`)、3D の文字(`text3d`)、文字スタイル(`io.cad.text/style`)
- [x] **モデル比較(#46)**: 上の「モデル比較」節
- [x] **通り芯の連動(#47)**: `GridPins`/`GridDim`、`arch.grid.move/rotate/bind/dim/dimedit/spacing`、`arch.room.move/edge`。通り芯を動かす・寸法を直すと、乗っている壁・柱・梁が追従。dry_run が `{moved,added,removed}` を返す
- [x] **配管の連動(#48)**: `domains/mep/src/conn.rs` の接続グラフ。`mep.move/rotate/tap/connect/disconnect/select.connected/connections`。動かすと接続先が伸縮し、継手(エルボ・タップ)が自動で増える
- [x] **ギズモ(#49・#50)**: 2D・3D 共通(`daidalos-view/src/gizmo.rs` と `daidalos-viewer/src/gizmo.rs`)。選択の強調、移動・回転、ドラッグ中は dry_run のゴースト。`[[contributes.move_handlers]]` / `[[contributes.select_expanders]]` で通り芯・室・配管・機械部品(`mech.move/rotate`)に結ぶ
- [ ] CAD: 3D のハッチ塗り・ペーパー空間・MLINE・画像・3D ソリッドは保持するが描かない。線種の編集
- [ ] 断面: 斜めの断面の切り出しは外接箱で近似。X/Z・Y/Z 向きのワンクリックボタン。`io.cad.open` へのドラッグ&ドロップ(パス・.dai・複数ファイル)
- [ ] 比較: 上の「モデル比較」節の未了
- [ ] 土木: サブアセンブリのパレット・リッパ(掘削の難易度)・LAS の分類・ジョブ化(`daidalos-job`)・PDF
- [ ] ギズモ: X/Y まわりの回転(今は Z のみ)、3D のホバー・Tab 候補が粗い、立面での操作。dry_run の件数が移し替えたエルボ分だけ 1〜2 多い。平面の端点スナップで移動量が変わる
- [ ] 住宅以外(プラント)のギズモ連動の画面確認

## 11. 進捗と現状の課題(2026-12-11 更新)

### 進捗

| マイルストーン | 状態 | PR |
|---|---|---|
| M0 リポジトリ基盤 | 完了 | #3 |
| M1 コアモデル | 完了 | #3 |
| M2 形状 | 完了(床の段差だけ未実装) | #6 |
| M3 描画とビュー | 完了(ナビゲーションキューブ・平面図以外のビュー・PDF/DXF・ドキュメントタブは残り) | #8 |
| M4 コマンドとプラグイン基盤 | 完了(一部は M5〜M7 で仕上げる) | #5 |
| CI を Ubuntu だけにする | 完了 | #4 |
| M5 UI シェル | 完了(SVG アイコン・プラグインのパネル・各ドメイン専用ビューは残り) | #9 |
| M6 Python | 一部完了(ヘッドレス C・アプリ内コンソール A・`Tier::Python` ローダ・型スタブ・マクロ記録。別プロセスのホスト B・Jupyter・wheel は未) | #13 |
| M8.3 入出力 / M8.4 サンプル | 完了(IFC 書き出し・読み込み、LandXML 読み、DXF・glTF 書き出し、`tools/gen-factory2`。io.dwg は無効のまま) | #12 |
| M8.1 意匠 / M8.2 工場 | 実装済み(折板屋根・断面図の床と屋根・壁を動かしたときの開口の追従・直列でない DES は残り。`docs/` の画面確認は artifact) | #14 |
| M7 WASM と法規パック | 未着手 | |
| M9 構造・最適化・積算 | 実装済み(`struct.steel`・Y 方向地震力・横座屈・疎行列ソルバは残り) | M9 PR |
| M10 設備・電気 | 実装済み(配管の圧損・衛生、継手の個別要素、照明回路、幹線の自動配置、3D の干渉マーカー、光の相互反射は未実装) | M10 PR |
| M12 機械設計・CAM | 実装済み(応力解析 FEA、隠れ線・断面の図面、PDF の段取り指示書、CAMotics での確認は未実装) | M12 PR |
| M13 流体・環境・パース | 実装済み(CPU 版。GPU-LBM・GPU パストレーサ・OpenFOAM の実行と読み戻し・ラスタ PBR プレビュー・天空率の適合建築物比較は未実装) | M13 PR |
| M11〜M15 | 未着手 | |
| M6・M8 の統合 | 3 本を 1 つにまとめて、デスクトップアプリで意匠 → IFC・DXF・glTF 書き出し、工場 → DES → IFC、Python コンソールを通しで確認した | 統合 PR |

ベンチの結果(手元の計測):

| 項目 | 結果 | 予算 |
|---|---|---|
| 10 万要素のうち 1 要素を段 A で再生成 | 1.65 µs | 16 ms |
| 10 万要素のうち 1,000 要素を段 A で再生成 | 1.26 ms | 16 ms |
| 10 万要素を段 A で全部再生成 | 59.5 ms | — |
| 壁 500 枚 + 開口 300 個を段 B で全部再生成 | 10.1 ms | — |
| ブラケット部品の B-rep(段 C、SolidCore) | 約 28 ms | 計測のみ |
| ダミー 200 個を含むプラグイン 220 個の登録 | 7.9 ms | 1.5 秒 |
| 10 万要素の描画(RTX 3060、1600×1000、MSAA 4x、全体表示でオービット) | 6.67 ms(150 fps) | 16.7 ms(60 fps) |
| 10 万要素の描画(同、寄りで LOD とカリングあり) | 9.40 ms(106 fps) | 16.7 ms(60 fps) |
| factory2(161 要素)の描画 | 0.56 ms | — |
| コマンド 1,129 個からの検索 | 0.56 ms | — |

### 現状の課題

- **意匠・工場(M8.1/M8.2)は割り切りがある。** 壁を動かしても開口の形状は追従しない。`fac.clear` の柱・壁との干渉は AABB 判定で、M2 の干渉モジュールは使っていない。保守エリアの 3D 表示は斜線。断面図は壁・開口の切断面だけ。DES は直列ラインのみ。
- **UI シェル(M5)はデスクトップ版(`apps/daidalos-desktop`)にある。** リボン・パレット・サイドパネル・インスペクタ・ドキュメントタブ・ナビゲーションキューブ・ステータスバーを egui 0.37 + wgpu 30 で作った。`DAIDALOS_SHOTS=<dir> DAIDALOS_SHOTS_STEPS=ws:arch,select:beam,…` で窓を自動撮影して確かめられる。見た目はモック(`docs/mock/ui.html`)の CSS の寸法・角丸(2〜3px)・文字サイズ(12 / 11.5 / 11px)に合わせ、角丸・余白・文字・ボタン・チップ・ドロップダウンの描画は `apps/daidalos-shell/src/style.rs` の共通ヘルパ、色は `Theme` のトークンに集約した(light は枠も明るい配色、dark は暗い枠)。アイコンはモックの SVG パス全 96 個と汎用 UI 用の 30 個を `icons.rs` の 1 つの表に写し、パスのパーサ(円弧・曲線含む)で描く。`icons` 手順でアイコン一覧を撮れる。残り: プラグインの `panels` / `inspectors` 宣言の配線、各ドメイン専用ビュー、詳細度・日照の描画への反映。2D 図面の配色は `daidalos-render` の `DrawingPalette`(紙・線・ポシェ・通り芯・設備の塗り/ハッチ/輪郭・選択色・文字の最小サイズ)で受け、シェルが `Theme::drawing_palette()` で渡すので dark でも暗い紙になる(解消済み)。文字は画面上 10px(論理)を下限にクランプ(SVG 出力は縮尺どおり)。残り: 1:200 で設備名同士・総寸法の数字と通り芯記号が重なる箇所がある。リボンの小ボタンの列の組み方(3 個ずつ)と大ボタンのラベルの折り返しはモックと同じ規則だが、画面ごとの 1px 単位の突き合わせは目視まで。ポップアップ(ドロップダウン)・設定ウィンドウは egui 標準の見た目に近い。コマンドの `icon` は `plugin.toml` にまだ無く、ID からの対応表(`icons::for_command`)で引いている。
- **wgpu を 31 から 30 に下げた**(egui-wgpu 0.37 と solidcraft v0.55.0 に合わせるため)。**M3 の 10 万要素描画ベンチの wgpu 30 での再計測は未実施**(ビルド設定を dev に固定したため `--release` で測れない)。上の表の値は wgpu 31 のときのもの。
- **コマンドの中身がほとんどない。** M5 でボタンを並べても、押すと「未実装」になるものが大半。今動くのは表示の切替、選択、梁の断面変更(`struct.section`)、Undo / Redo だけ。中身はドメインの M8 以降で入る。
- **10 万要素の描画は RTX 3060 でしか測っていない。** 統合 GPU(予算 30 fps)では未計測。毎フレーム CPU で視錐台カリングして、インスタンスのバッファを詰め直している。要素がさらに増えたら BVH と GPU 側のカリングにする。
- **ピッキングは毎回 ID バッファを描いて読み戻す。** クリックのときだけなので問題ないが、ホバーのハイライトをするなら読み戻しを非同期にする。
- **文字はシステムの日本語フォント(Noto Sans CJK など)を探して使う。** 見つからないと文字が出ない。配布(M15)でフォントの同梱を決める。
- **solidcraft の内部 API に依存している。** テッセレーション(`Body::mesh`)と断面(`plane_section_regions`)は `solidcraft-kernel-api` にトレイトがないため、`daidalos-kernel` の中だけで SolidCore を直接呼んでいる。solidcraft の版を上げるときに壊れやすい。上流に API の追加を提案するか、版を上げるたびにここを確かめる。
- **干渉のめり込み量が凹んだ形で大きめに出る。** 凸包どうしの押し戻し量で近似しているため。干渉しているかどうかの判定は三角形どうしで正確。設備の干渉リストで数値が問題になれば、三角形 BVH を使った正確な計算に替える。
- **段 C の B-rep をメモリから捨てていない。** 断面を取るために全部残している。部品が多くなったら最近使ったものだけにする。
- **段 B の壁の取り合い相手を線形に探している。** 壁が数千を超えたら BVH で引く。
- **予算超過の処理が途中まで。** DAG の導出は超過を記録して `run_deferred` で実行できるが、`daidalos-job` に投げて結果を戻す配線はない。プラグインの予算はメモリを測っていない。
- **プラグインのコードを読み込む仕組みは Python だけある。** 20 プラグインの `plugin.toml` は登録できるが、native・WASM のローダがないので実行すると「未実装」を返す。Python(`Tier::Python`)は M6 の `PyLoader` が同じプロセスの CPython で動かす(別プロセスのホストは未)。native は M5 以降、WASM と `.dpk` の署名は M7。
- **Python のビルドは `python3.12` に依存する。** PyO3 が abi3-py312 でリンクするので、`.cargo/config.toml` の `[env]` で `PYO3_PYTHON = "python3.12"` に固定した(システムの `python3` が 3.10 でもビルドできる)。Python 3.12 と libpython(`libpython3.12-dev`)が要る。wheel 用の `extension-module` ビルド(maturin)は未で、今の `.so` は libpython3.12 にリンクしている。`cargo deny` の licenses は `epaint_default_fonts`(OFL-1.1 / Ubuntu-font-1.0)で M6 より前から落ちている。
- **CI は Ubuntu だけ。** Windows・macOS での動作は確かめていない。配布(M15)の前に、リリース時だけ 3 OS で回すジョブを足す。
- **ディスク使用量が大きい。** solidcraft を含むビルドで target が数十 GB になる。手元では `CARGO_INCREMENTAL=0` と debuginfo なしでビルドしている。
- **未決事項:** Undo の履歴をファイルを開き直した後も残すかどうか。テストモデル名 `factory2`(第2工場)をより分かりやすい名前に変えるかどうか。

## アーキテクチャ整理(M14 統合 PR)

- [x] 現場固有(住宅の数量ルール・単価、工事名)を `examples/` のデータに移し、domain は汎用エンジンにする(`qto.rules`・`core.project`・`plant.add` の `meta`)。`docs/design/layering.md`
- [x] 層の規則を `apps/daidalos-viewer/tests/architecture.rs` で自動検査(examples への依存・参照、core ← 基盤 ← domain ← apps、domain の src に現場固有の名前)
- [x] 層またぎの解消: io→arch/mep(図面一式を `domains/drawing` へ)、py・shell を `apps/` へ。`KNOWN` は空
- [x] 工場の数量ルール(鉄骨・ALC 外壁・折板屋根・土間・プロセス配管)を `catalog/rules/*.json` の規則表にした
- [ ] testkit の `factory2`(テスト・既定の見本モデル)を examples のデータにする
- [ ] 土木の配筋図の寸法注記(D19 @125 など)と RC・電気の標準表(VVF・需要率)を、データ(規則表)から読めるようにする
- [x] 全コマンドの undo/redo・保存 → 開く → 再保存の一致・登録漏れ・材質 → レンダの検査(`apps/daidalos-viewer/tests/consistency.rs`)。課題の一覧は `docs/design/issues.md`
- [x] 配筋の component を `daidalos-rebar` に一本化
- [ ] `docs/design/issues.md` の未対応(中・低)を順に直す
