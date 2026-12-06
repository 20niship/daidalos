"""OpenFOAM 連携。dd.cfd の領域・境界条件・発熱源から OpenFOAM のケース(blockMesh / buoyantSimpleFoam)を書き出し、
`buoyantSimpleFoam` があれば実行し、結果の VTK(レガシー ASCII)を読み戻す関数を持つ。

OpenFOAM がない環境では、ケースの書き出しまでで止まる(CI も同じ)。結果をコンターに載せる(CfdResult への反映)は未実装。
"""

import shutil
import subprocess
from pathlib import Path

import daidalos as dd

HEADER = "FoamFile\n{\n    version 2.0;\n    format ascii;\n    class %s;\n    object %s;\n}\n\n"
SOLVER = "buoyantSimpleFoam"


def _f(cls: str, obj: str, body: str, loc: str = "") -> str:
    head = HEADER % (cls, obj)
    if loc:
        head = head.replace("    object", f'    location "{loc}";\n    object')
    return head + body


def write_case(case: Path, domain: dict, bcs: list[dict], heats: list[dict]) -> list[str]:
    """ケースのフォルダを書く。書いたファイル(case からの相対)を返す。

    domain: min・max(m)・cell(m)。bcs: role(supply / exhaust)・at・size・flow(m³/h)・temp(℃)。heats: kw・at・size。
    """
    case = Path(case)
    lo, hi, cell = domain["min"], domain["max"], domain["cell"]
    n = [max(1, round((hi[k] - lo[k]) / cell)) for k in range(3)]
    files: dict[str, str] = {}
    verts = "\n".join(
        f"    ({x} {y} {z})" for z in (lo[2], hi[2]) for y, x in ((lo[1], lo[0]), (lo[1], hi[0]), (hi[1], hi[0]), (hi[1], lo[0]))
    )
    files["system/blockMeshDict"] = _f(
        "dictionary",
        "blockMeshDict",
        f"""convertToMeters 1;

vertices
(
{verts}
);

blocks ( hex (0 1 2 3 4 5 6 7) ({n[0]} {n[1]} {n[2]}) simpleGrading (1 1 1) );

edges ();

boundary
(
    walls {{ type wall; faces ((0 4 7 3) (1 2 6 5) (0 1 5 4) (3 7 6 2) (0 3 2 1) (4 5 6 7)); }}
);
""",
    )
    # 設備と給排気は snappyHexMesh(障害物)と fvOptions(発熱)・境界の patch で表す。ここでは設定の骨格と値を書く
    sup = [b for b in bcs if b["role"] == "supply"]
    exh = [b for b in bcs if b["role"] != "supply"]
    q_in = sum(b["flow"] for b in sup) / 3600.0
    t_in = sum(b["temp"] for b in sup) / len(sup) + 273.15 if sup else 293.15
    files["constant/g"] = _f("uniformDimensionedVectorField", "g", "dimensions [0 1 -2 0 0 0 0];\nvalue (0 0 -9.81);\n", "constant")
    files["constant/thermophysicalProperties"] = _f(
        "dictionary",
        "thermophysicalProperties",
        "thermoType { type heRhoThermo; mixture pureMixture; transport const; thermo hConst; equationOfState perfectGas; specie specie; energy sensibleEnthalpy; }\n"
        "mixture { specie { molWeight 28.96; } thermodynamics { Cp 1006; Hf 0; } transport { mu 1.8e-05; Pr 0.7; } }\n",
        "constant",
    )
    files["constant/turbulenceProperties"] = _f("dictionary", "turbulenceProperties", "simulationType LES;\nLES { LESModel Smagorinsky; delta cubeRootVol; turbulence on; printCoeffs on; }\n", "constant")
    files["system/controlDict"] = _f(
        "dictionary",
        "controlDict",
        f"application {SOLVER};\nstartFrom startTime;\nstartTime 0;\nstopAt endTime;\nendTime 2000;\ndeltaT 1;\nwriteControl timeStep;\nwriteInterval 500;\n",
        "system",
    )
    files["system/fvSchemes"] = _f("dictionary", "fvSchemes", "ddtSchemes { default steadyState; }\ngradSchemes { default Gauss linear; }\ndivSchemes { default bounded Gauss upwind; }\nlaplacianSchemes { default Gauss linear corrected; }\ninterpolationSchemes { default linear; }\nsnGradSchemes { default corrected; }\n", "system")
    files["system/fvSolution"] = _f("dictionary", "fvSolution", "solvers { \"(p_rgh|U|h|k)\" { solver PBiCGStab; preconditioner DILU; tolerance 1e-6; relTol 0.1; } }\nSIMPLE { nNonOrthogonalCorrectors 0; residualControl { p_rgh 1e-4; U 1e-4; h 1e-4; } }\n", "system")
    # 給気・排気・発熱の値(case.json)。外部のスクリプトや snappyHexMesh の設定が読む
    import json

    files["case.json"] = json.dumps(
        {"domain": domain, "supply_m3s": q_in, "supply_K": t_in, "exhaust": [b["flow"] / 3600.0 for b in exh],
         "bcs": bcs, "heats": heats, "heat_kw": sum(h["kw"] for h in heats)},
        ensure_ascii=False, indent=1,
    )
    for rel, text in files.items():
        p = case / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text, encoding="utf-8")
    return sorted(files)


def read_vtk(path: Path) -> dict:
    """レガシー VTK(ASCII)の STRUCTURED_POINTS を読む。{dims, origin, spacing, scalars: {名前: [値]}, vectors: {名前: [[x,y,z]]}}"""
    toks = Path(path).read_text().split()
    out: dict = {"dims": None, "origin": [0.0] * 3, "spacing": [1.0] * 3, "scalars": {}, "vectors": {}}
    i, n = 0, len(toks)
    while i < n:
        t = toks[i]
        if t == "DIMENSIONS":
            out["dims"] = [int(v) for v in toks[i + 1 : i + 4]]
            i += 4
        elif t == "ORIGIN":
            out["origin"] = [float(v) for v in toks[i + 1 : i + 4]]
            i += 4
        elif t in ("SPACING", "ASPECT_RATIO"):
            out["spacing"] = [float(v) for v in toks[i + 1 : i + 4]]
            i += 4
        elif t == "SCALARS":
            name, count = toks[i + 1], (out["dims"][0] * out["dims"][1] * out["dims"][2] if out["dims"] else 0)
            i += 4  # SCALARS name type ncomp
            if toks[i] == "LOOKUP_TABLE":
                i += 2
            out["scalars"][name] = [float(v) for v in toks[i : i + count]]
            i += count
        elif t == "VECTORS":
            name, count = toks[i + 1], (out["dims"][0] * out["dims"][1] * out["dims"][2] if out["dims"] else 0)
            i += 3
            v = [float(x) for x in toks[i : i + 3 * count]]
            out["vectors"][name] = [v[k : k + 3] for k in range(0, len(v), 3)]
            i += 3 * count
        else:
            i += 1
    if out["dims"] is None:
        raise ValueError(f"{path}: STRUCTURED_POINTS の DIMENSIONS がありません")
    return out


@dd.command("ofoam.run", "OpenFOAM で詳細解析")
def run(ctx, path: str = "openfoam", run: bool = False):
    try:
        dom = ctx.query("CfdDomain")
        bc = ctx.query("BoundaryCondition")
        hs = ctx.query("HeatSource")
    except Exception as e:  # dd.cfd の component が見えないとき
        raise RuntimeError(f"解析領域・境界条件・発熱源を読めません(先に流体ワークスペースで設定してください): {e}")
    if len(dom) == 0:
        raise RuntimeError("解析領域がありません(cfd.domain)")
    domain = {"min": [float(v) for v in dom.min[0]], "max": [float(v) for v in dom.max[0]], "cell": float(dom.cell[0])}
    bcs = [{"role": bc.role[i], "label": bc.label[i], "at": [float(v) for v in bc.at[i]], "size": [float(v) for v in bc.size[i]],
            "flow": float(bc.flow[i]), "temp": float(bc.temp[i])} for i in range(len(bc))]
    heats = [{"kw": float(hs.kw[i]), "at": [float(v) for v in hs.at[i]], "size": [float(v) for v in hs.size[i]]} for i in range(len(hs))]
    files = write_case(Path(path), domain, bcs, heats)
    msg = f"OpenFOAM のケースを {path} に書き出しました({len(files)} ファイル)"
    if not run:
        return msg
    exe = shutil.which(SOLVER)
    if exe is None:
        return msg + f"。{SOLVER} が見つからないので実行していません(OpenFOAM をインストールして環境を読み込んでください)"
    for cmd in (["blockMesh"], [SOLVER]):
        subprocess.run(cmd, cwd=path, check=True, capture_output=True)
    return msg + "。実行しました(結果の読み戻しは foamToVTK の出力を read_vtk で読めますが、コンターへの反映は未実装)"
