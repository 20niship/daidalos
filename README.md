# Daidalos

高速なマルチドメイン CAD/BIM/CIM プラットフォーム。

https://github.com/user-attachments/assets/a1d88b15-524c-48bc-94e5-c815fc858052

紹介動画(約 110 秒、無音)の説明と注意点は [#52](https://github.com/20niship/daidalos/issues/52) にあります。

- カーネル: SolidCraft SolidCore(SMLib の Rust 移植)
- コアは固定し、UI とドメインロジックはプラグインとして差し替え・追加できる
- 対象ドメイン: 意匠・構造・設備・電気・土木・機械設計・CAM・流体・環境・積算・点群・施工・工場
- 日影図・天空率(道路・隣地・北側斜線)、木造の壁量計算などの国内法規向けの検討
- アプリ内の Python コンソールから、データの操作とコマンドの追加ができる

開発初期段階です。

## 起動する

必要なもの: Rust(版は `rust-toolchain.toml` で固定)、[just](https://github.com/casey/just)、Python 3.12 以上。

```sh
git clone https://github.com/20niship/daidalos.git
cd daidalos
just desktop      # デスクトップアプリ。起動すると工場のサンプルが開く
```

初回は形状カーネル(SolidCraft)のビルドに時間がかかります。

## 基本の使い方

1. 画面上部のタブで作業分野(意匠、土木、環境など)を選ぶと、リボンとパネルが切り替わります。
2. 「新規プロジェクト」か「プロジェクトを開く」でモデルを用意します。
3. リボンのコマンドを選び、図面をクリックして作ります。数値は右のプロパティや引数ダイアログで直します。
4. コマンドが見つからないときは、`Ctrl+K`(macOS は `⌘K`)で検索します。

### 画面の操作

| 操作 | 内容 |
|---|---|
| 左ドラッグ | 範囲選択(右から左へ引くと、触れた要素も選択) |
| クリック / `Shift`+クリック / `Esc` | 選択 / 追加選択 / 解除(作図中は終了) |
| 中ドラッグ、`Alt`+左ドラッグ | 回転 |
| `Shift`+中ドラッグ | 移動 |
| ホイール | 拡大・縮小 |
| `F` / `Z` | 全体表示 / 選択要素にズーム |
| `1`〜`5` | 表示スタイル |
| `6`〜`9` | 上 / 正面 / 右 / アイソメ |
| `P` | 3D / 平面図 / 分割表示の切り替え |
| `H` / `I` / `U` | 一時非表示 / 分離 / すべて戻す |
| `F3` / `F8` | スナップ / 直交の入切 |

## Python

```sh
just py-venv      # python/.venv を作る(uv が必要)
just desktop      # 下部の「Python コンソール」で実行する
```

API とプラグインの書き方は [docs/python.md](docs/python.md) を参照してください。

## 開発

```sh
just              # コマンド一覧
just test         # テスト
just lint         # fmt と clippy
```

UI モックとスクリーンショットは [docs/](docs/) にあります。

## ライセンス

MIT
