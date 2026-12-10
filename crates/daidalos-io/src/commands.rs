//! `core.io` のコマンド。書き出し・読み込みは `daidalos_command::execute` を通り、予算を超えたらジョブで動く。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use daidalos_command::{CommandError, Exec, Handler};
use daidalos_contrib::NativePlugin;
use daidalos_core::{Document, Snapshot};
use daidalos_geom::Geom;
use daidalos_job::{JobCtx, JobError, Output};
use daidalos_view::ViewState;
use serde_json::{Value, json};

/// 実装しているコマンド
pub const COMMANDS: [&str; 25] = [
    "io.cad.open",
    "io.cad.save",
    "io.cad.layer",
    "io.cad.entity",
    "io.cad.move",
    "io.cad.plane",
    "io.cad.text",
    "io.cad.style",
    "io.issues.store",
    "io.link",
    "io.link.reload",
    "io.link.unload",
    "io.link.remove",
    "io.link.path",
    "io.coords",
    "io.drawings",
    "io.ifc",
    "io.ifc.import",
    "io.landxml",
    "io.dxf",
    "io.dxf.import",
    "io.dwg",
    "io.dwg.import",
    "io.gltf",
    "io.rvt",
];

/// パスを省いたときの出力先。環境変数 `DAIDALOS_EXPORT_DIR` か、一時ディレクトリの下
pub fn export_dir() -> PathBuf {
    std::env::var_os("DAIDALOS_EXPORT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("daidalos-export"))
}

fn arg_str<'a>(args: &'a Value, k: &str) -> &'a str {
    args.get(k).and_then(Value::as_str).unwrap_or("")
}

fn out_path(args: &Value, default: &str) -> PathBuf {
    match arg_str(args, "path") {
        "" => export_dir().join(default),
        p => PathBuf::from(p),
    }
}

fn write(path: &Path, bytes: impl AsRef<[u8]>) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn write_ifc(doc: &Document, geom: &Geom, path: &Path) -> Result<String, String> {
    write_ifc_with(doc, geom, path, &Default::default())
}

pub fn write_ifc_with(
    doc: &Document,
    geom: &Geom,
    path: &Path,
    opts: &crate::export::ExportOpts,
) -> Result<String, String> {
    let mut opts = opts.clone();
    opts.geo = crate::link::georef(doc).map(|(_, g)| (g.epsg, g.crs_name, g.survey, g.base, g.true_north));
    let (text, rep) = crate::export::export_ifc_with(doc, &geom.library, &|d, i| geom.spec(d, i), "daidalos", &opts);
    write(path, &text)?;
    let n: usize = rep.classes.values().sum();
    let mut m = format!("IFC 4.3 を書き出しました: {n} エンティティ(要素) → {}", path.display());
    if matches!(opts.coord_base.as_str(), "base" | "survey") && opts.geo.is_none() {
        m += "。座標系が未設定なので IfcMapConversion は書きませんでした(座標系・基準点で設定)";
    }
    if !rep.skipped.is_empty() {
        m += &format!("。書かなかった要素 {} 件", rep.skipped.len());
    }
    Ok(m)
}

/// `io.ifc` の設定(mvd・coord_base・pset_map = `IFCCOLUMN=Pset_X,IFCBEAM=Pset_Y`)
fn ifc_opts(args: &Value) -> crate::export::ExportOpts {
    crate::export::ExportOpts {
        mvd: arg_str(args, "mvd").into(),
        coord_base: arg_str(args, "coord_base").into(),
        pset_map: arg_str(args, "pset_map")
            .split(',')
            .filter_map(|r| r.split_once('='))
            .map(|(c, p)| (c.trim().to_ascii_uppercase(), p.trim().to_string()))
            .filter(|(c, p)| !c.is_empty() && !p.is_empty())
            .collect(),
        geo: None,
    }
}

/// `io.dxf` のレイヤ対応表(`カテゴリ=レイヤ名:色番号,…`。色番号は省略可)
pub fn layer_map(s: &str) -> Vec<(String, String, u8)> {
    s.split(',')
        .filter_map(|r| r.split_once('='))
        .map(|(c, l)| {
            let (l, n) = l.split_once(':').unwrap_or((l, "0"));
            (c.trim().into(), l.trim().into(), n.trim().parse().unwrap_or(0))
        })
        .collect()
}

pub fn write_glb(doc: &Document, geom: &Geom, path: &Path) -> Result<String, String> {
    let (bytes, rep) = crate::gltf::export_glb(doc, &geom.library);
    write(path, bytes)?;
    Ok(format!(
        "glTF を書き出しました: ノード {}・メッシュ {} → {}",
        rep.nodes,
        rep.meshes,
        path.display()
    ))
}

pub fn write_dxf(doc: &Document, geom: &Geom, elevation: f64, scale: f64, path: &Path) -> Result<String, String> {
    write_dxf_with(doc, geom, elevation, scale, path, &[])
}

pub fn write_dxf_with(
    doc: &Document,
    geom: &Geom,
    elevation: f64,
    scale: f64,
    path: &Path,
    map: &crate::dxf::LayerMap,
) -> Result<String, String> {
    let d = daidalos_view::plan::plan(doc, geom, &ViewState::default(), elevation, scale);
    write(path, crate::dxf::drawing_to_dxf_with(&d, doc, scale, map))?;
    Ok(format!(
        "DXF を書き出しました: 図形 {} → {}",
        d.items.len(),
        path.display()
    ))
}

fn import_ifc(path: &Path, out: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut imp = crate::import::import_ifc(&text).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(out);
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    daidalos_store::Store::create(out)
        .and_then(|mut s| s.save(&mut imp.doc))
        .map_err(|e| e.to_string())?;
    let r = &imp.report;
    let mut msg = format!("IFC を読み込みました: {:?} → {}", r.kinds, out.display());
    if !r.generic.is_empty() {
        msg += &format!("。メッシュで保持: {:?}", r.generic);
    }
    if !r.unsupported.is_empty() {
        msg += &format!("。読み込まなかったエンティティ: {:?}", r.unsupported);
    }
    Ok(msg)
}

/// DXF・DWG を図面に読み、SVG の確認用プレビューを書く
fn import_cad(path: &Path, dwg: bool, out: &str) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let cad = if dwg {
        crate::cad::read_dwg(bytes)?
    } else {
        crate::cad::read_dxf(bytes)?
    };
    let (d, rep) = crate::cad::drawing_from_cad(&cad);
    let svg = match out {
        "" => export_dir().join(path.with_extension("svg").file_name().unwrap_or_default()),
        o => PathBuf::from(o),
    };
    write(&svg, d.to_svg(1.0))?;
    let mut msg = format!(
        "{} を読み込みました({}): 図面の図形 {}(読み込み {:?}) → {}",
        if dwg { "DWG" } else { "DXF" },
        rep.version,
        d.items.len(),
        rep.read,
        svg.display()
    );
    if !rep.skipped.is_empty() {
        msg += &format!("。読み込まなかった図形: {:?}", rep.skipped);
    }
    Ok(msg)
}

pub fn write_dwg_plan(doc: &Document, geom: &Geom, elevation: f64, scale: f64, path: &Path) -> Result<String, String> {
    let d = daidalos_view::plan::plan(doc, geom, &ViewState::default(), elevation, scale);
    let cad = crate::cad::cad_from_drawing(&d, doc)?;
    write(path, crate::cad::write_dwg(&cad)?)?;
    Ok(format!(
        "DWG を書き出しました: 図形 {} → {}",
        d.items.len(),
        path.display()
    ))
}

fn inspect_rvt(path: &Path, out: &str) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let info = crate::rvt::inspect_rvt(bytes)?;
    if !out.is_empty() {
        write(
            Path::new(out),
            serde_json::to_string_pretty(&info).map_err(|e| e.to_string())?,
        )?;
    }
    Ok(info.summary())
}

fn import_landxml(path: &Path, out: &str) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let lx = crate::landxml::parse(&text).map_err(|e| e.to_string())?;
    let mut msg = format!(
        "LandXML を読み込みました: 地形 {}(点 {}・三角形 {})、線形 {}(要素 {})、縦断 {}",
        lx.surfaces.len(),
        lx.surfaces.iter().map(|t| t.points.len()).sum::<usize>(),
        lx.surfaces.iter().map(|t| t.triangles.len()).sum::<usize>(),
        lx.alignments.len(),
        lx.alignments.iter().map(|a| a.segments.len()).sum::<usize>(),
        lx.alignments.iter().map(|a| a.profiles.len()).sum::<usize>(),
    );
    if !lx.warnings.is_empty() {
        msg += &format!("。警告 {} 件: {}", lx.warnings.len(), lx.warnings.join(" / "));
    }
    if !out.is_empty() {
        let (ifc, _) = crate::export::export_civil(&lx, "LandXML");
        write(Path::new(out), ifc)?;
        msg += &format!("。IFC に変換 → {out}");
    }
    Ok(msg)
}

/// 図面一式の書き出し(`io.drawings`)。意匠・設備の知識は io に持たせず、アプリが domain の実装を渡す
pub trait SheetSet: Send + Sync {
    /// 書いたファイルの数と、図面の「番号 名前」の一覧
    fn write_all(
        &self,
        doc: &Document,
        geom: &Geom,
        scale: f64,
        dir: &Path,
        formats: &[&str],
    ) -> Result<(usize, Vec<String>), String>;
}

struct Io {
    sheets: Option<Arc<dyn SheetSet>>,
    /// アプリが開き直すと(新規・ファイルを開く)形状の置き場が入れ替わるので、呼ぶたびに最新を取る
    geom: Arc<Mutex<Geom>>,
}

impl Io {
    fn run(&self, command: &str, doc: &Document, args: &Value, job: Option<&JobCtx>) -> Result<Value, String> {
        let geom = self.geom.lock().expect("lock").clone();
        let step = |v: f32| job.map_or(Ok(()), |j| j.progress(v).map_err(|e| e.to_string()));
        step(0.05)?;
        let msg = match command {
            "io.ifc" => {
                let p = out_path(args, "daidalos.ifc");
                if p.to_string_lossy().to_lowercase().ends_with(".ifczip") {
                    ifczip(doc, &geom, &p.to_string_lossy(), args)?
                } else {
                    write_ifc_with(doc, &geom, &p, &ifc_opts(args))?
                }
            }
            "io.gltf" => write_glb(doc, &geom, &out_path(args, "daidalos.glb"))?,
            "io.dxf" => {
                let num = |k: &str, d: f64| args.get(k).and_then(Value::as_f64).unwrap_or(d);
                write_dxf_with(
                    doc,
                    &geom,
                    num("elevation", 0.0),
                    num("scale", 200.0),
                    &out_path(args, "daidalos.dxf"),
                    &layer_map(arg_str(args, "layers")),
                )?
            }
            "io.drawings" => {
                let dir = match arg_str(args, "dir") {
                    "" => export_dir().join("drawings"),
                    d => PathBuf::from(d),
                };
                let scale = args.get("scale").and_then(Value::as_f64).unwrap_or(100.0);
                let fmts = match arg_str(args, "formats") {
                    "" => "svg,dxf,pdf",
                    f => f,
                };
                let formats: Vec<&str> = fmts.split(',').map(str::trim).collect();
                let Some(sheets) = &self.sheets else {
                    return Err("図面一式の実装が組み込まれていません".into());
                };
                let (n, names) = sheets.write_all(doc, &geom, scale, &dir, &formats)?;
                format!(
                    "図面一式 {} 枚({}・縮尺 1:{scale:.0})を {} に書き出しました(ファイル {n} 個): {}",
                    names.len(),
                    fmts,
                    dir.display(),
                    names.join(" / ")
                )
            }
            "io.ifc.import" => {
                let p = arg_str(args, "path");
                if p.is_empty() {
                    return Err("path に読み込む IFC ファイルを指定してください".into());
                }
                let out = match arg_str(args, "out") {
                    "" => export_dir().join(Path::new(p).with_extension("dai").file_name().unwrap_or_default()),
                    o => PathBuf::from(o),
                };
                import_ifc(Path::new(p), &out)?
            }
            "io.landxml" => import_landxml(Path::new(arg_str(args, "path")), arg_str(args, "out"))?,
            "io.dxf.import" | "io.dwg.import" => {
                let p = arg_str(args, "path");
                if p.is_empty() {
                    return Err("path に読み込むファイルを指定してください".into());
                }
                import_cad(Path::new(p), command == "io.dwg.import", arg_str(args, "out"))?
            }
            "io.dwg" => {
                let num = |k: &str, d: f64| args.get(k).and_then(Value::as_f64).unwrap_or(d);
                write_dwg_plan(
                    doc,
                    &geom,
                    num("elevation", 0.0),
                    num("scale", 200.0),
                    &out_path(args, "daidalos.dwg"),
                )?
            }
            "io.rvt" => inspect_rvt(Path::new(arg_str(args, "path")), arg_str(args, "out"))?,
            c => return Err(format!("{c} は未実装です")),
        };
        step(1.0)?;
        Ok(json!(msg))
    }
}

impl Handler for Io {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> Result<Value, CommandError> {
        if !COMMANDS.contains(&command) {
            return Err(CommandError::NotImplemented(command.into()));
        }
        if command.starts_with("io.cad") {
            return crate::cad_cmd::call(command, cx);
        }
        if command.starts_with("io.link") || command == "io.coords" || command == "io.issues.store" {
            return crate::link_cmd::call(command, cx);
        }
        self.run(command, cx.doc(), cx.args(), None)
            .map_err(CommandError::Failed)
    }
}

impl NativePlugin for Io {
    fn job(&self, command: &str, snapshot: &Snapshot, args: &Value, cx: &JobCtx) -> Result<Output, JobError> {
        match self.run(command, snapshot, args, Some(cx)) {
            Ok(msg) => {
                cx.log(msg.as_str().unwrap_or_default());
                Ok(Output::None)
            }
            Err(e) if e == JobError::Cancelled.to_string() => Err(JobError::Cancelled),
            Err(e) => Err(JobError::Failed(e)),
        }
    }
}

/// `core.io` の実装を返す。アプリの組み込みローダから 1 行で呼ぶ(`geom` は形状のメッシュ置き場と断面の取得に使う)
pub fn register(geom: &Geom) -> Arc<dyn NativePlugin> {
    register_shared(Arc::new(Mutex::new(geom.clone())))
}

/// アプリが形状の置き場を差し替えても追従する版。`geom` を差し替えるたびに中身を入れ替える
pub fn register_shared(geom: Arc<Mutex<Geom>>) -> Arc<dyn NativePlugin> {
    Arc::new(Io { geom, sheets: None })
}

/// `io.drawings` の実装つき(アプリが domain の `SheetSet` を渡す)
pub fn register_with_sheets(geom: Arc<Mutex<Geom>>, sheets: Arc<dyn SheetSet>) -> Arc<dyn NativePlugin> {
    Arc::new(Io {
        geom,
        sheets: Some(sheets),
    })
}

/// `.ifczip`: IFC を書いて zip(deflate)に 1 ファイルとして収める
fn ifczip(doc: &Document, geom: &Geom, path: &str, args: &Value) -> Result<String, String> {
    use std::io::Write;
    let tmp = format!("{path}.tmp.ifc");
    let msg = write_ifc_with(doc, geom, Path::new(&tmp), &ifc_opts(args))?;
    let body = std::fs::read(&tmp).map_err(|e| format!("{tmp}: {e}"))?;
    let _ = std::fs::remove_file(&tmp);
    let stem = Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("model");
    let mut z = zip::ZipWriter::new(std::fs::File::create(path).map_err(|e| format!("{path}: {e}"))?);
    z.start_file(format!("{stem}.ifc"), zip::write::SimpleFileOptions::default())
        .map_err(|e| e.to_string())?;
    z.write_all(&body).map_err(|e| e.to_string())?;
    z.finish().map_err(|e| e.to_string())?;
    Ok(format!("{msg}(ifczip に圧縮: {path})"))
}
