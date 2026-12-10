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
- `io.cad.text`: 文字(TEXT・複数行や折り返しがあれば MTEXT)を置く。`x`・`y` は平面図の座標(m)。リボンのツールとして平面図をクリックして置け、オプションバーで文字・高さ・回転・レイヤ・色・折り返し幅・揃えを決める
- `io.cad.style`: 文字スタイル(STYLE)のフォント・高さ・幅係数・傾きを書き換える
- `io.cad.layers`: レイヤ管理パネル(表示・凍結・ロック・色・線種・太さ・図形数)

## 描画

平面図は `cadplot::plan_items`、3D は `cadplane::lines3d`(`ViewState.cad3d`)。色(ByLayer・ByBlock・ACI・RGB)・線の太さ(1/100 mm × 縮尺)・線種(破線・一点鎖線などを実際に分割)・文字(回転・揃え・MTEXT の書式除去)・ハッチ(ソリッドとパターン線)・ブロック(入れ子・配列)・寸法(ブロックがなければ測定値から作る)・レイヤの表示/非表示が効く。3D では線だけ(塗りは輪郭、文字は描かない)。

## 文字

- 解析と配置は `cadtext.rs`(egui・描画に依存しないのでユニットテストできる)。MTEXT の書式コード(`\L \l \O \o \K \k \S \H \W \Q \T \C \c \f \U+XXXX \~ \P \p`)と `%%c %%d %%p %%u %%o` を読み、行ごとの文字の列(色・高さ・下線など書式つき)にして、折り返し幅(単語は空白、全角は文字単位、行頭禁則あり)・行間の係数・アタッチメント点(1〜9)で並べる。
- TEXT は回転・幅係数・傾き・鏡像(generation_flags の左右反転・上下逆さ)・水平揃え(左・中・右・アライン・中央・フィット)と垂直揃え(基線・下・中・上)を DXF の定義どおりに扱う。
- 色は ByLayer・ByBlock・ACI・RGB を解決して文字にも適用する。MTEXT 内の `\C`・`\c` で文字列の一部だけ色が変わる(平面図も 3D も)。
- 3D は `ViewState.text3d`。平面の x 方向と法線に沿って(平面の上から読める向きで)、`daidalos-render` の文字のアトラスで描く。文字は画面に重ねて描くので、壁などの奥にあっても隠れない。
- プロパティ欄の「図形の値」に、内容(MTEXT は複数行の入力欄)・高さ・回転・幅係数・傾き・揃え・文字スタイル・折り返し幅・行間・鏡像を出す。CAD 文書を選ぶと文字スタイルの一覧(フォント・高さ・幅係数・傾き)を編集できる。
- 文字コード: DXF は R2007 以降が UTF-8、それ以前は `$DWGCODEPAGE`(Shift_JIS の ANSI_932 も読める。書き出しは ANSI_1252 と `\U+XXXX`)。DWG は版の文字コードで往復する。日本語(全角・半角混在・複数行)は DXF・DWG の 2000〜2018 でテストしている。R2000 の DXF は RGB を持てず、近い ACI に直る。
- フォントは図面側のフォント名を持つだけで、描画はシステムの日本語フォント 1 つ。字幅は全角 1・半角 0.55(幅の狭い文字は 0.3)の概算なので、折り返しの位置や右・中央揃えは AutoCAD と数%ずれることがある。縦書きは対象外。
