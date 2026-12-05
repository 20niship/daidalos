# docs

設計検討用の UI モック(単一 HTML、ブラウザで直接開ける)とスクリーンショット。
モック内の製品名は旧仮称「Hashira」のまま。数値はすべてモック用の概算。

## モック
| ファイル | 内容 |
|---|---|
| [mock/ui.html](mock/ui.html) | 統合 UI。`#mock` で画面、`#architecture` でプラグイン構成。15 ワークスペース・20 プラグイン |
| [mock/factory-3d.html](mock/factory-3d.html) | 工場レイアウトの 3D ビュー |
| [mock/domain-mapping.html](mock/domain-mapping.html) | 既存製品の機能とドメインの対応図 |

3D 表示は three.js r128 を cdnjs から読み込む。

## 画像
| ファイル | 内容 |
|---|---|
| ![](images/3-shell-mock.png) | 統合 UI(意匠) |
| [images/4-shell-arch.png](images/4-shell-arch.png) | アーキテクチャ図 |
| [images/5-shell-plugin-panel.png](images/5-shell-plugin-panel.png) | プラグインパネル |
| [images/1-factory.png](images/1-factory.png) | 工場 3D |
| [images/2-mapping.png](images/2-mapping.png) | ドメイン対応図 |
| `images/ws-*.png` | 各ワークスペース: struct, mep, elec, civil, mech, cam, cfd, env, render, qto |
