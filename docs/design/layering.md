# 層と examples の規則

抽象化された層(`crates/`・`domains/`・`apps/`)と、具体例(`examples/`)を混ぜない。依存は上から下へだけ流れる。
この規則は `apps/daidalos-viewer/tests/architecture.rs` が自動で検査する。

## 層

| 層 | 場所 | 持つもの | 依存してよい先 |
|---|---|---|---|
| core | `daidalos-core`・`daidalos-units` | ECS の文書・基本 component・単位 | units だけ |
| 基盤 | `crates/*`(`daidalos-{dag,geom,store,command,job,contrib,declui,testkit,view,render,io,rebar}` など。domain・UI に依存しない) | 形状・コマンド・保存・描画の汎用部品 | core・基盤 |
| 汎用 domain | `domains/*` | 工種ごとの**汎用エンジン**(モデル化・検証・数量・図面のロジック) | core・基盤・他の domain |
| apps | `apps/*`(`daidalos-viewer`・`daidalos-shell`・`daidalos-desktop`・`daidalos-py` など) | UI・実行ファイル・Python 連携 | すべて |
| examples | `examples/*` | **現場固有のデータと台本**(寸法・部屋構成・ライン表・機器表・数量ルール・単価・工事名) | (データ。コードは持たない) |

- `catalog/` は現場に依らない標準の参照データ(機器カタログ・単価マスタの標準部分)。domain が `include_str!` してよい。現場固有の項目(住宅の単価など)は入れず、`examples/<name>/` に置く。
- `crates/`・`domains/` の `Cargo.toml`・`src`・`plugin.toml` に `examples/` へのパス・`include_str!`・依存を書かない(逆向き依存の禁止)。
- examples 専用の Rust クレートが要るときは `examples/` 配下に置く。workspace member にしてよいが、`crates/`・`domains/` から依存しない。
- テスト(`tests/`・`apps/daidalos-viewer/tests/`)が `examples/` のデータを読むのは可。

## examples に置いてよいもの / いけないもの

置いてよい: 台本(`*.txt`)と生成スクリプト(`gen_*.py`)、`qto_rules.json`(数量ルールの規則表)、`prices.csv`、スケジュール CSV、工事名・脚注、部屋名・符号・ライン番号・寸法。

置いてはいけない: domain の挙動を変える Rust コード、他のプロジェクトでも使える汎用ロジック(それは domain へ)。

domain の `src` に書いてはいけない(`architecture.rs` が一部を検査する): 特定の家・プラント・道路の寸法、室名、ライン番号、機器符号、工事名、単価、仕様名。

## 現場固有をデータで渡す仕組み

| 何を | どう渡すか |
|---|---|
| 数量ルール(カテゴリ・仕様名・数式)と単価 | `qto.rules path=examples/<name>/qto_rules.json`(集計 `Agg` → 式 `expr` → 行。`when` で適用するモデルを決め、`prices` の CSV も読む) |
| 工事名・脚注(図面の表題欄) | `core.project title=… note=…` |
| プラントの形状・ライン・機器 | `plant.add ops=[…]`(JSON 配列。P&ID の表題は `{"op":"meta","attrs":{"pid_title":…}}`) |
| 別棟(主棟の外形・外壁の集計から外す) | 名前を `別棟` で始める(`daidalos_core::components::ANNEX_PREFIX`) |
| 電気の器具・回路 | `el.device`・`el.board`(住宅にも工場にも使える低圧の分岐回路モデル) |

どれも UI のコマンド(リボン・パレット)から操作できる。

## GUI の操作と宣言の分担

- 引数ダイアログ・表エディタ・部品フォーム・候補コンボは、`plugin.toml` の引数宣言(`format`・`ref`・`pick`・`columns`・`item`)から `apps/daidalos-shell` が生成する。現場固有の値(部屋名・寸法・ライン番号)はシェルにも domain にも書かない。
- 候補(`ref`)は `App::candidates`(種類名は汎用、通り芯・レベル・フィーチャは domain の関数)から取る。
- 複写・移動・配列・鏡像・削除は `domains/core-edit` が、component の `ComponentInfo::coords`(座標の欄の宣言)だけを見て汎用に変換する。
- `gui_parity`(`apps/daidalos-shell/tests/gui_parity.rs`)が、examples の全 `cmd` 行をフォームで表せることと、フォーム経由でも台本と同じモデルになることを検査する。GUI だけの手順の例は `examples/gui/`。

## 拡張点(下の層が上の層を知らずに使う)

- `daidalos_io::SheetSet`: `io.drawings` の実装。`domains/drawing` が実装し、アプリ(`daidalos-viewer`)が `core.io` に渡す。
- `daidalos_qto::register_rule`・`register_skip_building`: domain が数量ルール・土木の判定を足す。
- `catalog/rules/*.json`(鉄骨・プロセス配管・工場建屋の既定)は組み込みの規則表。現場固有の規則表は `qto.rules` で読む。

## 既知の例外

なし(`architecture.rs` の `KNOWN` は空)。増やすときはここにも理由を書く。
