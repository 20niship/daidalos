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
