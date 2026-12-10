//! 作成ウィザード・Layout Tools の裏のコマンド: PI の追加と削除、PVI の追加、地盤線からの縦断、アセンブリ(標準断面)の値、LandXML の読み込み。

use daidalos_command::{CommandError, Exec};
use serde_json::{Value, json};

use crate::cmd::{R, fail, num, text};
use crate::{Alignment, Corridor, Ip, Profile, Pvi, Tin, align, tin::Surface};

/// 平面図をクリックして PI(交点)を足す。線形がなければ新しく作る。足した点より前の終点には、半径・緩和曲線長を入れて曲線にする
pub(crate) fn align_pi(cx: &mut Exec) -> R {
    let (Some(x), Some(y)) = (num(cx, "x"), num(cx, "y")) else {
        return fail("x と y が要ります(平面図をクリック)");
    };
    let (radius, spiral) = (num(cx, "radius").unwrap_or(100.0), num(cx, "spiral").unwrap_or(0.0));
    let (id, mut a) = match crate::alignment(cx.doc()) {
        Some((id, a)) if text(cx, "new").is_none() => (Some(id), a),
        _ => (
            None,
            Alignment {
                ips: vec![],
                sta0: 0.0,
                pitch: 20.0,
            },
        ),
    };
    let n = a.ips.len();
    if n >= 2 && a.ips[n - 1].radius == 0.0 {
        (a.ips[n - 1].radius, a.ips[n - 1].spiral) = (radius, spiral);
    }
    a.ips.push(Ip {
        x,
        y,
        radius: 0.0,
        spiral: 0.0,
    });
    // 曲線が入らない配置(隣の PI が近すぎる・半径が大きすぎる)なら、前の PI を曲線なしにしてやり直す
    if a.ips.len() >= 3 && align::build(&a).is_err() {
        let k = a.ips.len() - 2;
        (a.ips[k].radius, a.ips[k].spiral) = (0.0, 0.0);
    }
    let msg = match align::build(&a) {
        Ok(b) => format!(
            "PI{} を ({x:.2}, {y:.2}) に追加。延長 {:.2} m",
            a.ips.len() - 1,
            b.length
        ),
        Err(e) if a.ips.len() < 2 => format!("始点 ({x:.2}, {y:.2}) を置いた({e})"),
        Err(e) => return fail(e),
    };
    let id = match id {
        Some(id) => {
            cx.set(id, a)?;
            id
        }
        None => {
            let name = text(cx, "name").unwrap_or_else(|| "本線".into());
            let id = cx.create(None, &name, "線形", None)?;
            cx.set(id, a)?;
            id
        }
    };
    Ok(json!({"message": msg, "id": id.0}))
}

/// IP を消す(始点・終点を含む。2 点より減らすときは線形ごと残す)
pub(crate) fn align_del(cx: &mut Exec) -> R {
    let Some((id, mut a)) = crate::alignment(cx.doc()) else {
        return fail("線形がありません");
    };
    let i = num(cx, "index").unwrap_or(a.ips.len() as f64 - 1.0).max(0.0) as usize;
    if i >= a.ips.len() {
        return fail(format!("IP{i} はありません"));
    }
    a.ips.remove(i);
    if let Some(l) = a.ips.last_mut() {
        (l.radius, l.spiral) = (0.0, 0.0);
    }
    cx.set(id, a)?;
    Ok(json!({"message": format!("IP{i} を削除")}))
}

/// PVI を足す(同じ測点にあれば置き換える)。測点順に並べ直す
pub(crate) fn profile_pvi(cx: &mut Exec) -> R {
    // 平面図をクリックしたとき(x, y): 線形上の最も近い測点と、その地盤高(0.1 m 丸め)+ dz を計画高にする
    let (sta, z) = match (num(cx, "sta"), num(cx, "z"), num(cx, "x"), num(cx, "y")) {
        (Some(s), Some(z), _, _) => (s, z),
        (_, _, Some(x), Some(y)) => {
            let Some((s, _)) = crate::station_at(cx.doc(), [x, y]) else {
                return fail("線形がありません(先に PI をクリックして線形を作ってください)");
            };
            let sta0 = crate::alignment(cx.doc()).map_or(0.0, |a| a.1.sta0);
            let (p, _) = crate::align::build(&crate::alignment(cx.doc()).expect("確認済み").1)
                .map_err(CommandError::Failed)?
                .at(s);
            let gz = crate::ground(cx.doc())
                .and_then(|g| Surface::new(&g.1).z(p[0], p[1]))
                .ok_or_else(|| CommandError::Failed("地盤の外です(先にサーフェスを作ってください)".into()))?;
            (sta0 + s, (gz * 10.0).round() / 10.0 + num(cx, "dz").unwrap_or(0.0))
        }
        _ => return fail("sta(測点)と z(計画高)、または x と y(平面図をクリック)が要ります"),
    };
    let v = Pvi {
        sta,
        z,
        curve: num(cx, "curve").unwrap_or(0.0),
    };
    let (id, mut p) = match crate::latest::<Profile>(cx.doc()) {
        Some((id, p)) => (Some(id), p),
        None => (None, Profile { pvis: vec![] }),
    };
    p.pvis.retain(|q| (q.sta - sta).abs() > 1e-6);
    p.pvis.push(v);
    p.pvis.sort_by(|a, b| a.sta.total_cmp(&b.sta));
    let n = p.pvis.len();
    let msg = format!("PVI を測点 {sta:.1}・計画高 {z:.2} に置いた(計 {n} 点)");
    match id {
        Some(id) => cx.set(id, p)?,
        None => {
            let id = cx.create(None, "縦断", "線形", None)?;
            cx.set(id, p)?;
        }
    }
    Ok(json!({"message": msg}))
}

/// 地盤線を線形に沿って取り、縦断の最初の案にする(`step` m ごとに PVI、曲線なし。計画高は丸めて 0.1 m)
pub(crate) fn profile_ground(cx: &mut Exec) -> R {
    let Some((_, g)) = crate::ground(cx.doc()) else {
        return fail("先に地形(civil.tin)を作ってください");
    };
    let Some((_, a)) = crate::alignment(cx.doc()) else {
        return fail("先に平面線形を作ってください");
    };
    let b = align::build(&a).map_err(CommandError::Failed)?;
    let g = Surface::new(&g);
    let step = num(cx, "step").unwrap_or(100.0).max(5.0);
    let n = (b.length / step).ceil().max(1.0) as usize;
    let pvis: Vec<Pvi> = (0..=n)
        .filter_map(|i| {
            let s = b.length * i as f64 / n as f64;
            let p = b.at(s).0;
            g.z(p[0], p[1]).map(|z| Pvi {
                sta: b.sta0 + s,
                z: (z * 10.0).round() / 10.0,
                curve: 0.0,
            })
        })
        .collect();
    if pvis.len() < 2 {
        return fail("線形が地形の外にあります");
    }
    let msg = format!("地盤線から縦断を作成(PVI {} 点)", pvis.len());
    let id = cx.create(None, "縦断", "線形", None)?;
    cx.set(id, Profile { pvis })?;
    Ok(json!({"message": msg, "id": id.0}))
}

/// アセンブリ(標準断面)の値を 1 つ書き換える。コリドーがなければ既定値で作る
pub(crate) fn assembly(cx: &mut Exec) -> R {
    let (Some(name), Some(v)) = (text(cx, "name"), num(cx, "value")) else {
        return fail("name(lane・shoulder・crossfall・cut_slope・fill_slope・ditch・c)と value が要ります");
    };
    let (id, mut c) = match crate::corridor(cx.doc()) {
        Some((i, c)) => (Some(i), c),
        None => (None, Corridor::default()),
    };
    match name.as_str() {
        "lane" => c.lane = v,
        "shoulder" => c.shoulder = v,
        "crossfall" => c.crossfall = v,
        "cut_slope" => c.cut_slope = v,
        "fill_slope" => c.fill_slope = v,
        "ditch" => c.ditch = v,
        "c" => c.c = v,
        "l" => c.l = v,
        _ => return fail(format!("{name} は決められた値の名前ではありません")),
    }
    if c.lane <= 0.0 || c.cut_slope <= 0.0 || c.fill_slope <= 0.0 || c.c <= 0.0 {
        return fail("車道幅・法面勾配・土量変化率は正の数にしてください");
    }
    match id {
        Some(id) => cx.set(id, c)?,
        None => {
            let id = cx.create(None, "コリドー", "線形", None)?;
            cx.set(id, c)?;
        }
    }
    Ok(json!({"message": format!("アセンブリ {name} = {v}")}))
}

/// LandXML を読み込む: 全サーフェスを TIN に、先頭の線形(と縦断)を IP 列にする
pub(crate) fn landxml_import(cx: &mut Exec) -> R {
    let Some(path) = text(cx, "path") else {
        return fail("path(LandXML のファイル)が要ります");
    };
    let s = std::fs::read_to_string(&path).map_err(|e| CommandError::Failed(format!("{path}: {e}")))?;
    let lx = daidalos_io::landxml::parse(&s).map_err(|e| CommandError::Failed(e.to_string()))?;
    let (mut ns, mut na) = (0, 0);
    // 取り込む要素の選択(ダイアログのチェック)。省略は全部、surfaces の "-" は地形なし
    let want_s = text(cx, "surfaces");
    let flag = |cx: &Exec, k: &str| cx.args().get(k).and_then(Value::as_bool).unwrap_or(true);
    let (want_a, want_p) = (flag(cx, "alignments"), flag(cx, "profiles"));
    for t in &lx.surfaces {
        let n = if t.name.is_empty() { "地形" } else { &t.name };
        if want_s.as_deref().is_some_and(|w| !w.split(',').any(|x| x.trim() == n)) {
            continue;
        }
        let tin = if t.triangles.is_empty() {
            crate::tin::delaunay(&t.points)
        } else {
            Tin {
                points: t.points.clone(),
                triangles: t.triangles.clone(),
            }
        };
        let name = if t.name.is_empty() { "地形" } else { &t.name };
        let id = cx.create(None, name, "地形", None)?;
        cx.set(id, tin)?;
        ns += 1;
    }
    if let Some(l) = lx.alignments.first().filter(|_| want_a) {
        let a = Alignment {
            ips: ips_of(&l.segments),
            sta0: l.sta_start,
            pitch: 20.0,
        };
        align::build(&a).map_err(CommandError::Failed)?;
        let id = cx.create(None, if l.name.is_empty() { "本線" } else { &l.name }, "線形", None)?;
        cx.set(id, a)?;
        na += 1;
        if let Some(p) = l.profiles.first().filter(|_| want_p) {
            let id = cx.create(None, "縦断", "線形", None)?;
            let pvis = p
                .pvis
                .iter()
                .map(|v| Pvi {
                    sta: v.station,
                    z: v.elevation,
                    curve: v.curve,
                })
                .collect();
            cx.set(id, Profile { pvis })?;
        }
    }
    let w = if lx.warnings.is_empty() {
        String::new()
    } else {
        format!("(注意 {} 件: {})", lx.warnings.len(), lx.warnings.join(" / "))
    };
    Ok(json!({"message": format!("LandXML を読み込み: サーフェス {ns}・線形 {na}{w}")}))
}

/// LandXML の線要素列(直線・クロソイド・円弧)を IP 列にする。曲線のかたまり(クロソイド + 円弧 + クロソイド)は、前後の接線の交点を IP にする
fn ips_of(segs: &[daidalos_io::landxml::Seg]) -> Vec<Ip> {
    use daidalos_io::landxml::Seg;
    let plain = |p: [f64; 2]| Ip {
        x: p[0],
        y: p[1],
        radius: 0.0,
        spiral: 0.0,
    };
    let Some(first) = segs.first() else { return vec![] };
    let mut out = vec![plain(first.start())];
    let mut i = 0;
    while i < segs.len() {
        if matches!(segs[i], Seg::Line { .. }) {
            // 直線の終わりが次の曲線の入口(= 次の IP は曲線の後で決まる)
            i += 1;
            continue;
        }
        let j = (i..segs.len())
            .find(|&j| matches!(segs[j], Seg::Line { .. }))
            .unwrap_or(segs.len());
        let block = &segs[i..j];
        let (mut radius, mut spiral) = (0.0, 0.0);
        for s in block {
            match s {
                Seg::Arc { radius: r, .. } => radius = *r,
                Seg::Spiral { length, .. } if spiral == 0.0 => spiral = *length,
                _ => {}
            }
        }
        let th0 = block[0].start_direction();
        let th1 = end_direction(&block[block.len() - 1]);
        let ip = crate::landxml::cross(block[0].start(), th0, block[block.len() - 1].end(), th1);
        out.push(Ip {
            x: ip[0],
            y: ip[1],
            radius,
            spiral,
        });
        i = j;
    }
    out.push(plain(segs[segs.len() - 1].end()));
    out
}

fn end_direction(s: &daidalos_io::landxml::Seg) -> f64 {
    use daidalos_io::landxml::Seg;
    match s {
        Seg::Line { start, end } => (end[1] - start[1]).atan2(end[0] - start[0]),
        Seg::Arc { end, center, ccw, .. } => {
            let a = (end[1] - center[1]).atan2(end[0] - center[0]);
            a + if *ccw { 1.0 } else { -1.0 } * std::f64::consts::FRAC_PI_2
        }
        Seg::Spiral { end, pi, .. } => (end[1] - pi[1]).atan2(end[0] - pi[0]),
    }
}

/// サンプルライン: 横断図を出す測点(`at` m。近い測点にそろう)。`step` = 1 / -1 なら今の測点の前後へ
pub(crate) fn sample(cx: &mut Exec) -> R {
    let Some((id, mut c)) = crate::corridor(cx.doc()) else {
        return fail("先にコリドーを作ってください");
    };
    let Some(r) = crate::road(cx.doc()) else {
        return fail("地形・線形・縦断・コリドーがそろっていません");
    };
    let st = r.align.stations();
    let k = match num(cx, "step") {
        Some(d) => {
            let k = st.iter().position(|s| (s - c.cross_at).abs() < 1e-6).unwrap_or(0) as f64;
            (k + d).clamp(0.0, st.len() as f64 - 1.0) as usize
        }
        None => {
            let at = num(cx, "at").unwrap_or(0.0);
            (0..st.len())
                .min_by(|&a, &b| (st[a] - at).abs().total_cmp(&(st[b] - at).abs()))
                .unwrap_or(0)
        }
    };
    c.cross_at = st[k];
    cx.set(id, c)?;
    Ok(json!({"message": format!("サンプルライン {}", r.align.label(st[k]))}))
}
