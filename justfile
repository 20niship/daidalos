# よく使うコマンド。`just --list` で一覧

# ベンチを持つクレート(solidcraft を release でビルドしないように絞る)
bench_crates := "-p daidalos-core -p daidalos-dag -p daidalos-store -p daidalos-geom"

build:
    cargo build --workspace

test:
    cargo test --workspace

lint:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings

fmt:
    cargo fmt --all

deny:
    cargo deny check

bench:
    cargo bench {{bench_crates}}

# 段 C のベンチ(solidcraft を release でビルドするので別にする)
bench-kernel:
    cargo bench -p daidalos-kernel
