
## 開発にあたってのルール

- 画像、動画、音声,BIM/CAD/3D/点群/GIS のデータ、PDF などのドキュメント、アーカイブ、大きなデータ形式はGitにはあげず、artifactに記載するかローカルにおいておくこと
- 実装の完了は CI を待たず、ローカルで全部検証して判断する(`just lint`、`cargo test --workspace`、必要なら `just bench` や実際に動かした確認)。検証が通ったら完了とし、commit・push・PR の merge に進んでよい
- CI は nightly test のように扱う。完了条件にせず、監視や、通すことを目的にした作業は基本的にしない。CI が落ちていても、ユーザーが指示したときだけ対処する
- **ビルド設定は常に固定する。** solidcraft(`daidalos-kernel` と solidcraft 系の依存)のビルドは圧倒的に重い(初回で 1 時間以上)ので、一度ビルドしたら使い回す。設定が変わるとキャッシュが無効になり、solidcraft が丸ごと再ビルドされる。今後、これを絶対に起こさないこと
  - 固定している設定は `.cargo/config.toml` と `Cargo.toml` の `[profile.dev]`(と `rust-toolchain.toml`)。この場だけの変更で上書きしない: `--release`・`--profile`・`--features`・`--target`、`RUSTFLAGS`・`CARGO_TARGET_DIR`・`CARGO_INCREMENTAL`・`CARGO_PROFILE_*` などの環境変数、ツールチェーンの切り替え(`+nightly` など)は使わない。`cargo clean` もしない
  - どうしても設定を変える必要があるときは、一時的な環境変数やフラグではなく、`Cargo.toml` や `.cargo/config.toml` を書き換えて、恒久的な新しい設定として固定する(その変更を commit する。変更後は solidcraft の再ビルドが 1 回走ることを承知のうえで、ユーザーに先に知らせる)
- solidcraft のテストはしない
- 日常の `cargo test` / `clippy` / `build` は `--exclude daidalos-kernel` を付けて solidcraft に触れない(`just test` / `just lint` / `just build` は付けてある)。kernel を直す必要があるときは、ユーザーが指示した場合だけ、固定した設定のまま `cargo build -p daidalos-kernel` で一度だけビルドする
- 重いビルド・テストは同じ target で 2 本同時に走らせない(ロック待ちで遅くなる)
- `git worktree` は使わない。worktree ごとに target ができ、solidcraft のビルドが worktree の数だけ走って極端に遅くなるため。例外は、独立した複数のエージェントが並列で実装し、同じフォルダで作業すると衝突しそうなときだけ。その場合も一時的に使い、終わったらすぐ `git worktree remove` で片付ける。worktree を使うときは `CARGO_TARGET_DIR` で元の target を共有するのではなく、solidcraft をビルドしない作業(ドキュメントなど)に限る
