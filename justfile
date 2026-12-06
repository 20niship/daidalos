# よく使うコマンド。`just --list` で一覧

# ベンチを持つクレート(solidcraft を release でビルドしないように絞る)
bench_crates := "-p daidalos-core -p daidalos-dag -p daidalos-store -p daidalos-geom"

build:
    cargo build --workspace --exclude daidalos-kernel

# solidcraft(daidalos-kernel)は重いのでテストしない。段 C の動作は bench-kernel や smoke を必要なときだけ手で回す
test:
    cargo test --workspace --exclude daidalos-kernel

lint:
    cargo fmt --all --check
    cargo clippy --workspace --exclude daidalos-kernel --all-targets -- -D warnings

fmt:
    cargo fmt --all

deny:
    cargo deny check

bench:
    cargo bench {{bench_crates}}

# 段 C のベンチ(solidcraft を release でビルドするので別にする)
bench-kernel:
    cargo bench -p daidalos-kernel

# ビューア(factory2)。10 万要素のダミーは `just run --big`
run *args:
    cargo run -p daidalos-viewer -- {{args}}

# 操作スクリプトを流して docs/images/m3 の画面を撮り直す(GPU が要る)
shots:
    cargo run -p daidalos-viewer -- --headless --script apps/daidalos-viewer/scripts/m3.txt --out docs/images/m3
    cargo run -p daidalos-viewer -- --headless --big 100000 --script apps/daidalos-viewer/scripts/big.txt --out docs/images/m3

# 10 万要素の描画ベンチ(GPU が要る)
bench-render:
    cargo run -p daidalos-viewer -- --bench 100000

# M5 の UI シェル(デスクトップ版)
desktop *args:
    cargo run -p daidalos-desktop -- {{args}}

# --- Python(M6)。拡張モジュールは cargo でビルドして python/daidalos/ に置く。仮想環境は python/.venv ---

# Python の仮想環境(3.12 以上。uv が要る)
py-venv:
    cd python && uv venv --python 3.12 .venv && uv sync --python 3.12

# daidalos._native をビルドして python/daidalos/ に置く
py-build:
    cargo build -p daidalos-py
    cp target/debug/libdaidalos_py.so python/daidalos/_native.abi3.so

# pytest(同じテストをヘッドレスとアプリ内の 2 経路に通す)
py-test: py-build
    cd python && uv run pytest -q

# factory2 を開いて編集・Undo・保存・Python プラグインまで通すデモ
py-demo: py-build
    cd python && uv run python ../examples/m6_demo.py
# factory2 を .dai / IFC / DXF / glTF に書き出す(出力先は実行時の引数。Git には上げない)。例: just export-factory2 ~/Desktop/programs/daidalos-shots/m8io
export-factory2 dir:
    cargo run -p gen-factory2 -- {{dir}}

# factory2.dai だけを作る(CI 用)
gen-factory2 dir:
    cargo run -p gen-factory2 -- {{dir}} --dai-only

# M11 の例のデータ(合成の地形・点群)を target/example-data に作る(Git には上げない)
gen-road *dir:
    cargo run -p gen-road -- {{dir}}
