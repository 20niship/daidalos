use std::sync::mpsc::channel;

use daidalos_core::components::Name;
use daidalos_core::{ChangeSet, Document, ElementId, Op, Source};
use daidalos_job::{Event, JobError, Jobs, Output, Status};

fn doc_with_one() -> (Document, ElementId) {
    let mut doc = Document::new();
    let mut tx = doc.begin("要素");
    let e = tx.spawn();
    tx.commit(Op::new("t", Source::Api));
    (doc, e)
}

fn rename(doc: &Document, e: ElementId, name: &str) -> ChangeSet {
    let mut cs = ChangeSet::new("名前を変える");
    cs.set(doc, e, &Name(name.into())).unwrap();
    cs
}

#[test]
fn cancel_stops_job() {
    let jobs = Jobs::new(2);
    let ev = jobs.subscribe();
    let (go_tx, go) = channel::<()>();
    let id = jobs.spawn("長い解析", "dd.cfd", move |cx| {
        cx.log("開始");
        go.recv().unwrap();
        for i in 0..1000 {
            cx.progress(i as f32 / 1000.0)?;
        }
        Ok(Output::None)
    });
    assert!(jobs.cancel(id));
    go_tx.send(()).unwrap();
    assert_eq!(jobs.wait(id), Some(Status::Cancelled));
    assert!(!jobs.cancel(999));
    let evs: Vec<Event> = ev.try_iter().collect();
    assert!(matches!(&evs[0], Event::Started { name, plugin, .. } if name == "長い解析" && plugin == "dd.cfd"));
    assert!(
        evs.iter()
            .any(|e| matches!(e, Event::Log(l) if l.message == "開始" && l.job == Some(id) && l.plugin == "dd.cfd"))
    );
    assert!(matches!(
        evs.last(),
        Some(Event::Finished {
            status: Status::Cancelled,
            ..
        })
    ));
}

#[test]
fn progress_failure_and_panic() {
    let mut jobs = Jobs::new(1);
    let a = jobs.spawn("a", "p", |cx| {
        cx.progress(0.25)?;
        Ok(Output::Series {
            name: "残差".into(),
            points: vec![(0.0, 1.0), (1.0, 0.1)],
        })
    });
    let b = jobs.spawn("b", "p", |_| Err(JobError::Failed("発散しました".into())));
    #[allow(unreachable_code)]
    let c = jobs.spawn("c", "p", |_| -> Result<Output, JobError> { panic!("バグ") });
    assert_eq!(jobs.wait(a), Some(Status::Done));
    assert_eq!(jobs.info(a).unwrap().progress, 1.0);
    assert_eq!(jobs.wait(b), Some(Status::Failed("発散しました".into())));
    assert_eq!(jobs.wait(c), Some(Status::Failed("panic しました".into())));
    let mut doc = Document::new();
    // 結果を受け取れるのは成功したものだけ
    let out = jobs.poll(&mut doc).unwrap();
    assert!(matches!(&out[..], [(id, Output::Series { .. })] if *id == a));
}

#[test]
fn changeset_waits_for_confirmation() {
    let (mut doc, e) = doc_with_one();
    let mut jobs = Jobs::new(2);
    let cs = rename(&doc, e, "最適化後");
    let field = jobs.spawn("場", "dd.env", |_| {
        Ok(Output::Field {
            name: "日影時間".into(),
            values: vec![1.0, 2.0],
        })
    });
    let id = jobs.spawn("最適化", "acme.beam-opt", move |_| Ok(Output::ChangeSet(cs)));
    jobs.wait(id);
    jobs.wait(field);
    let out = jobs.poll(&mut doc).unwrap();
    assert_eq!(out.len(), 1);
    assert!(matches!(&out[0], (f, Output::Field { .. }) if *f == field));
    assert_eq!(doc.get::<Name>(e), None);
    let p: Vec<_> = jobs.pending().collect();
    assert_eq!((p.len(), p[0].plugin.as_str()), (1, "acme.beam-opt"));
    // 捨てれば適用されない
    assert!(jobs.discard(id));
    assert!(!jobs.confirm(&mut doc, id, |_, _| true).unwrap());
    // 確認して適用すると 1 つの Undo になる
    let cs = rename(&doc, e, "確認後");
    let id = jobs.spawn("最適化", "acme.beam-opt", move |_| Ok(Output::ChangeSet(cs)));
    jobs.wait(id);
    jobs.poll(&mut doc).unwrap();
    let undo = doc.undo_len();
    assert!(jobs.confirm(&mut doc, id, |_, _| true).unwrap());
    assert_eq!(doc.get::<Name>(e), Some(&Name("確認後".into())));
    assert_eq!(doc.undo_len(), undo + 1);
    assert_eq!(doc.oplog().last().unwrap().op.source, Source::Plugin);
}

#[test]
fn auto_apply() {
    let (mut doc, e) = doc_with_one();
    let mut jobs = Jobs::new(1);
    jobs.set_auto_apply(true);
    let cs = rename(&doc, e, "自動");
    let id = jobs.spawn("最適化", "acme.beam-opt", move |_| Ok(Output::ChangeSet(cs)));
    jobs.wait(id);
    jobs.poll(&mut doc).unwrap();
    assert_eq!(doc.get::<Name>(e), Some(&Name("自動".into())));
    assert_eq!(jobs.pending().count(), 0);
}
