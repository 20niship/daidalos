"""ext.openfoam: ケースの書き出しと VTK の読み戻し(OpenFOAM 本体がなくても通る部分)"""

import importlib.util
import json
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]


def load():
    spec = importlib.util.spec_from_file_location("openfoam_under_test", REPO / "plugins" / "ext-openfoam" / "openfoam.py")
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


DOMAIN = {"min": [-40.0, -20.0, 0.0], "max": [40.0, 20.0, 12.0], "cell": 2.0}
BCS = [
    {"role": "supply", "label": "SA-1", "at": [-20, 19.5, 1.5], "size": [6, 0, 2], "flow": 10800.0, "temp": 33.0},
    {"role": "exhaust", "label": "EF-1", "at": [0, -19.5, 1.5], "size": [4, 0, 2], "flow": 7200.0, "temp": 20.0},
]
HEATS = [{"kw": 11.0, "at": [0, 0, 1.25], "size": [4, 3, 2.5]}]


def test_ケースが書き出され_格子数と風量が合う(tmp_path):
    of = load()
    files = of.write_case(tmp_path / "case", DOMAIN, BCS, HEATS)
    assert "system/blockMeshDict" in files and "constant/g" in files
    block = (tmp_path / "case/system/blockMeshDict").read_text()
    assert "(40 20 6)" in block
    info = json.loads((tmp_path / "case/case.json").read_text())
    assert abs(info["supply_m3s"] - 3.0) < 1e-9 and abs(info["supply_K"] - 306.15) < 1e-9
    assert info["heat_kw"] == 11.0
    assert "buoyantSimpleFoam" in (tmp_path / "case/system/controlDict").read_text()


def test_vtk_を読み戻せる(tmp_path):
    of = load()
    p = tmp_path / "r.vtk"
    p.write_text(
        "# vtk DataFile Version 3.0\nr\nASCII\nDATASET STRUCTURED_POINTS\nDIMENSIONS 2 2 1\nORIGIN 0 0 0\nSPACING 1 1 1\n"
        "POINT_DATA 4\nSCALARS T float 1\nLOOKUP_TABLE default\n300 301 302 303\nVECTORS U float\n1 0 0 0 1 0 0 0 1 1 1 1\n"
    )
    r = of.read_vtk(p)
    assert r["dims"] == [2, 2, 1] and r["scalars"]["T"] == [300.0, 301.0, 302.0, 303.0]
    assert r["vectors"]["U"][3] == [1.0, 1.0, 1.0]
