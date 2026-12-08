# 設計上の課題(監査記録)

重要度: 致命 = データ破損・誤った結果、高 = 二重実装・層違反で変更が壊れやすい、中 = 保守性、低 = 整理。
致命・高のうち直したものは「対応済み」に、残りは「未対応」に書く。検査は `apps/daidalos-viewer/tests/{architecture,consistency}.rs`。

## 対応済み

| 重要度 | 内容 | 対応 |
|---|---|---|
| 高 | `.dai` を開く経路と新規の経路で component の登録リストが二重(登録漏れで型のない生データになる) | `domains.rs::register_all` に一本化。`consistency.rs` が domains/ の `register` 呼び出し漏れを検出 |
| 高 | domain の `src` に特定の家・プラント・道路の名称・単価・仕様名 | 規則表(`qto.rules`)・`core.project`・`plant.add` の `meta` で examples のデータにした(`layering.md`) |
| 高 | `crates/daidalos-shell` が `examples/scripts` を `include_str!` | `apps/daidalos-shell/samples/` に移した |
| 中 | 別棟の除外が「物置」という名前の文字列比較(env・mep・io に重複) | `daidalos_core::components::is_annex` に一本化 |
| 高 | 配筋の component が arch と rc で二重(`RebarSet` と `RcRebarSet`)。積算も別々 | `crates/daidalos-rebar` の `RebarSet`(径は mm・折れ線の組)1 つにし、arch・rc・qto・図面・形状が同じ component を読む。`.dai` の旧 `RcRebarSet`・旧 `RebarSet` は読み込み時の移行を入れていない(配筋は `arch.rebar`・`rc.rebar` で作り直せる出力のため) |
| 高 | `daidalos-io` が arch・mep に依存(図面一式 1800 行が io にあった) | `domains/drawing` に移し、io は `SheetSet` トレイトだけ持つ。アプリが実装を渡す |
| 高 | 工場の数量ルール(ALC 外壁 t100・折板屋根・土間 t200、鉄骨、プロセス配管)が qto の Rust にあった | `catalog/rules/*.json` の規則表にし、汎用エンジンに `element` の測度を足した。数量は元と一致 |
| 高 | `daidalos-py`・`daidalos-shell` が domain・viewer に依存する crate なのに `crates/` にあった | アプリ層なので `apps/` に移した。`crates/` は基盤だけ(`architecture.rs` が検査) |

## 確認済み(単一の情報源)

- 日影・日射・レンダの太陽は `daidalos_env::sun` を共有(`rd` は env の関数を呼ぶ)。レンダは設計モデルの `Geometry` と材質をそのまま使う(`モデルの材質を変えるとレンダの画像が変わる`)。
- 梁断面 → 積算・構造(m9)、設備 → 電気(m10)、建物高さ → 日影(m13)、機械部品 → CAM(m12)は既存テストで更新を確認。
- 全コマンドの undo/redo と、保存 → 開く → 再保存の一致を `consistency.rs` で検査(house・plant・civil2 の台本)。

## 未対応

| 重要度 | 内容 | 方針 |
|---|---|---|
| 中 | プロセス全体のグローバル可変状態: `qto` の `EXTRA`・`SKIP_BUILDING`(ルール登録)、`env`・`cam`・`pointcloud` のキャッシュ(`static Mutex`) | 文書(`Document`)か `Host` に持たせる。複数の文書を同時に開くと混ざる |
| 中 | 巨大ファイル: `domains/drawing/src/lib.rs` 1862 行、`daidalos-viewer/lib.rs` 1557、`plant/build.rs` 1494、`plant/draw2.rs` 1316、`civil/sheets.rs` 1207、`daidalos-render/lib.rs` 1135、`civil/works.rs` 1120 | 図面の種類・部材の種類ごとのモジュールに分ける |
| 中 | `unwrap`・`expect`・`panic!` の多い crate(src。テスト含む): daidalos-io 58、testkit 55、shell 42、mech 22、qto 18 | 外部入力に触れるもの(io・shell)から `Result` にする |
| 中 | エラーの握りつぶし(`let _ =`・`.ok();`)が domains・crates の src に 87 か所 | ファイル書き出し・ジョブの結果は失敗をステータスに出す |
| 低 | コマンド名・引数の不統一(`civil.sheet` の `key` と `plant.sheet` の `key`、`io.drawings` の `dir`/`path` など) | `docs/design/architecture.md` の命名規則に合わせて整理 |
| 低 | 図面の表題欄の日付・設計者(`io/drawings.rs`)が固定 | `core.project` の項目に足す |
| 低 | Python と Rust の境界: `daidalos-py` と `python/daidalos` の両方にコマンド呼び出しの薄い層がある | Rust 側に寄せて Python は型付きラッパだけにする |
