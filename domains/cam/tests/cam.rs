//! ブラケットから工程を作り、NC を出し、シミュレーションで削り残しがないことを確かめる。

use daidalos_cam::*;
use daidalos_core::Document;

fn make() -> (Document, CamJob) {
    let mut doc = Document::new();
    daidalos_mech::register(&mut doc);
    let part = daidalos_mech::template("bracket").unwrap();
    let b = daidalos_mech::build(&part);
    let mut tx = doc.begin("部品");
    let id = tx.spawn();
    tx.set(id, part).unwrap();
    tx.commit(daidalos_core::Op::new("部品", daidalos_core::Source::Api));
    let (lo, hi) = b.bbox;
    let (smin, smax) = (
        [lo[0] - 4.0, lo[1] - 4.0, lo[2]],
        [hi[0] + 4.0, hi[1] + 4.0, hi[2] + 2.0],
    );
    let op = |name: &str, tool, kind| Op {
        name: name.into(),
        tool,
        kind,
    };
    let job = CamJob {
        name: "BRK-1024".into(),
        part: id,
        stock_min: smin,
        stock_max: smax,
        g54: [smin[0], smin[1], smax[2]],
        machine: "FANUC 0i-MF".into(),
        fixture: "バイス".into(),
        tools: default_tools(),
        ops: vec![
            op(
                "Op10",
                1,
                OpKind::Face {
                    strategy: "zigzag".into(),
                    z: 12.0,
                    stepover: 0.7,
                    step_down: 2.0,
                },
            ),
            op(
                "Op20",
                2,
                OpKind::Pocket {
                    source: "ポケットスケッチ".into(),
                    islands: vec!["ボススケッチ".into()],
                    floor: 6.0,
                    strategy: "zigzag".into(),
                    stepover: 0.6,
                    step_down: 3.0,
                },
            ),
            op(
                "Op30",
                3,
                OpKind::Drill {
                    cycle: "G81".into(),
                    peck: 3.0,
                    depth: 1.5,
                },
            ),
            op(
                "Op40",
                4,
                OpKind::Drill {
                    cycle: "G83".into(),
                    peck: 3.0,
                    depth: 0.0,
                },
            ),
            op(
                "Op50",
                2,
                OpKind::Contour {
                    source: OUTLINE.into(),
                    side: "outside".into(),
                    bottom: 0.0,
                    comp: true,
                    step_down: 6.0,
                },
            ),
        ],
    };
    (doc, job)
}

#[test]
fn 工程から_nc_が出て文法が通りシミュレーションで削り残しがない() {
    let (doc, job) = make();
    let pl = plan_of(&doc, job).unwrap();
    assert_eq!(pl.paths[2].drills.len(), 4);
    let nc = pl.nc(&Post::fanuc_0i_mf());
    let st = check(&nc).unwrap();
    assert_eq!(st.tools, 5, "T2 は輪郭で再び使う\n{nc}");
    assert_eq!(st.cycles, 2, "センタードリルとドリルのサイクル(モーダル)");
    assert!(nc.contains("G41 D2") && nc.contains("G40") && nc.contains("G83") && nc.contains("M06"));
    let s = pl.sim().summary();
    assert_eq!((s.left_cells, s.over_cells), (0, 0), "{s:?}");
    // 工程を 1 つ外すと削り残しが出る
    let (doc, mut job) = make();
    job.ops.remove(1);
    let s = plan_of(&doc, job).unwrap().sim().summary();
    assert!(s.left_cells > 100, "{s:?}");
}

#[test]
fn 渦巻きのポケットと輪郭の内側() {
    let (doc, mut job) = make();
    job.ops = vec![Op {
        name: "Op10".into(),
        tool: 2,
        kind: OpKind::Pocket {
            source: "ポケットスケッチ".into(),
            islands: vec!["ボススケッチ".into()],
            floor: 6.0,
            strategy: "spiral".into(),
            stepover: 0.6,
            step_down: 3.0,
        },
    }];
    assert!(plan_of(&doc, job.clone()).is_err(), "島があると渦巻きは断る");
    if let OpKind::Pocket { islands, .. } = &mut job.ops[0].kind {
        islands.clear();
    }
    let pl = plan_of(&doc, job).unwrap();
    assert!(pl.paths[0].moves.len() > 20, "渦巻きは何周も回る");
}
