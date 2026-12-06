"""同じテストを 2 つの経路に通す: `local`(ヘッドレス・C)と `bridged`(アプリ内と同じ別スレッド経由・A)。"""

from pathlib import Path

import pytest

import daidalos as dd
from daidalos import _native

REPO = Path(__file__).resolve().parents[2]
PLUGIN_DIRS = [REPO / "domains", REPO / "plugins"]


@pytest.fixture(scope="session")
def factory2_path(tmp_path_factory) -> Path:
    p = tmp_path_factory.mktemp("m6") / "factory2.dai"
    _native.write_factory2(str(p))
    return p


@pytest.fixture(params=["local", "bridged"])
def backend(request) -> str:
    return request.param


@pytest.fixture
def open_doc(backend, tmp_path, factory2_path):
    """`open_doc(plugin_dirs=...)` で factory2 のコピーを開く(テストごとに別のファイル)"""

    def _open(plugin_dirs=PLUGIN_DIRS):
        p = tmp_path / "f.dai"
        if not p.exists():
            p.write_bytes(factory2_path.read_bytes())
        dirs = [str(d) for d in plugin_dirs]
        if backend == "local":
            return dd.open(p, dirs)
        return dd._core._wrap(_native.open_bridged(str(p), dirs))

    return _open


@pytest.fixture
def doc(open_doc):
    return open_doc()
