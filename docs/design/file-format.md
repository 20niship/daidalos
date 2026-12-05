# `.dai` ファイル形式

`.dai` は SQLite の単一ファイル。部分読み込み・差分保存・壊れにくさのために SQLite を使う。実装は `crates/daidalos-store`。

## テーブル(スキーマ版 1)

| テーブル | 列 | 内容 |
|---|---|---|
| `meta` | `key`, `value` | `app_version`、`next_id`(ID を再利用しないための払い出し位置)、`plugins`(必要なプラグインと版の JSON) |
| `elements` | `id` | 要素の存在 |
| `components` | `name`, `plugin` | component テーブルの一覧と提供元 |
| `c_<component 名>` | `id`, `data` | component ごとのテーブル。`data` は値の JSON(UTF-8 のバイト列) |
| `mesh_cache` | `element_id`, `lod`, `hash`, `mesh` | 表示メッシュのキャッシュ。`hash` は形状パラメータのハッシュ |
| `oplog` | `seq`, `record` | 操作ログ(Tx ごとのコマンド ID・引数・発行元・時刻の JSON) |

## 決まりごと

- スキーマの版は `PRAGMA user_version`。開くときに版ごとの移行を順に当てる。アプリより新しい版のファイルは開かない
- 値は JSON。f64 はビット単位で同じ値に戻る(serde_json の `float_roundtrip`)
- 未登録の component(プラグインがない)は読み込んだバイト列のまま保持し、保存時に書き戻す
- 保存は 1 つの SQLite トランザクション。直前に保存・読み込みした相手なら、変わった行だけを書く(差分保存)。それ以外は全体を書き直す
- 導出 component も保存する(読み込み直後から表示できるように)。値は再計算で作り直せる
- Undo / Redo の履歴は保存しない
