# CAD(DXF・DWG)を図形として扱う

DXF・DWG を図形ごとの要素として文書に取り込み、編集し、`.dai` に保存し、DXF・DWG に書き戻す。実装は `crates/daidalos-io`(`cadent.rs`・`cadplot.rs`・`cadplane.rs`・`cadprops.rs`・`cad_cmd.rs`)と `apps/daidalos-shell/src/cad_ui.rs`。旧来の `io.link`(線だけを重ねるリンク)と `io.dxf.import`(SVG プレビュー)はそのまま残す。

## component(`.dai` に保存される)

| 名前 | 内容 |
|---|---|
| `CadDoc` | ファイル 1 つ分のルート。単位(`unit`・`unit_m`)、`ltscale`、平面図に重ねるか(`plan`)、モデル空間の図形を除いた CAD 文書全体(`base`。ブロック定義・文字スタイル・寸法スタイル・ヘッダ変数) |
| `CadLayer` | レイヤ表の 1 行。色・線種・線の太さ・表示・フリーズ・ロック・印刷。書き戻しはこちらを正とする |
| `CadLinetype` | 線種表の 1 行。`pattern` は長さの列(正 = 線、負 = 空き、0 = 点) |
| `CadEntity` | 図形 1 つ。`kind`・`layer`・`color`(`ByLayer`/`ByBlock`/ACI/`#rrggbb`)・`linetype`・`lineweight`(1/100 mm)・`ltscale`・`visible`・`handle`・`data`(acadrust の図形の JSON)。座標は図面の単位のまま |
| `CadPlane` | 3D の平面。原点・x 軸・法線・平面内の回転と倍率・図面の基準点・基準レベル |

## コマンド(リボン「交換」)

- `io.cad.open`: DXF・DWG を開く。`unit`(auto は INSUNITS)、`place`(`plan` 平面図に重ねる / `plane` 3D の平面に置く / `both`)、`z`・`level`。Undo 1 回で全部戻る
- `io.cad.save`: 拡張子で DXF・DWG に書き戻す。`version`(keep・R12〜2018)
- `io.cad.layer`: レイヤの追加・属性変更・名前変更・削除・全表示・全非表示・指定レイヤだけ表示
- `io.cad.entity`: 図形のレイヤ・色・線種・線の太さ・線種尺度・表示、または `/Circle/radius` のような値の位置を書き換える
- `io.cad.move`: 図形の移動・複写
- `io.cad.plane`: 3D の平面を決める(水平 + レベル / 選んだ壁の面 / 3 点)。値の変更・外す
- `io.cad.layers`: レイヤ管理パネル(表示・凍結・ロック・色・線種・太さ・図形数)

## 描画

平面図は `cadplot::plan_items`、3D は `cadplane::lines3d`(`ViewState.cad3d`)。色(ByLayer・ByBlock・ACI・RGB)・線の太さ(1/100 mm × 縮尺)・線種(破線・一点鎖線などを実際に分割)・文字(回転・揃え・MTEXT の書式除去)・ハッチ(ソリッドとパターン線)・ブロック(入れ子・配列)・寸法(ブロックがなければ測定値から作る)・レイヤの表示/非表示が効く。3D では線だけ(塗りは輪郭、文字は描かない)。
