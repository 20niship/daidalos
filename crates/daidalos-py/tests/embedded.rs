//! アプリ内コンソール(A)の経路: 組み込みの CPython が専用スレッドでコードを実行し、
//! ドキュメントの操作は UI スレッド(ここではテスト本体)が `pump` で処理する。
//! pyarrow の入った仮想環境(`python/.venv`)がなければ飛ばす。

use std::time::{Duration, Instant};

use daidalos_command::Context;
use daidalos_contrib::Host;
use daidalos_py::{Console, State};

fn run_until_done(c: &mut Console, doc: &mut daidalos_core::Document, host: &mut Host, code: &str) -> Vec<String> {
    run_with_selection(c, doc, host, code, &mut Vec::new())
}

fn run_with_selection(
    c: &mut Console,
    doc: &mut daidalos_core::Document,
    host: &mut Host,
    code: &str,
    sel: &mut Vec<u64>,
) -> Vec<String> {
    c.run(code);
    let cx = Context::new("dev");
    let mut out = Vec::new();
    let t = Instant::now();
    loop {
        c.pump(doc, host, &cx, sel);
        out.extend(c.poll().into_iter().map(|l| l.text));
        if matches!(c.state(), State::Ready) && t.elapsed() > Duration::from_millis(50) {
            out.extend(c.poll().into_iter().map(|l| l.text));
            return out;
        }
        if let State::Failed(e) = c.state() {
            panic!("起動に失敗: {e}");
        }
        assert!(t.elapsed() < Duration::from_secs(60), "タイムアウト: {out:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn console_reads_edits_and_undoes_the_document() {
    if daidalos_py::runtime::venv_dir().is_none() {
        eprintln!("python/.venv がないので飛ばす");
        return;
    }
    let (mut doc, _) = daidalos_testkit::factory2_with_rules();
    let mut host = Host::new(vec![]);
    daidalos_py::register(&mut host);
    let mut c = Console::new();
    assert_eq!(c.state(), State::Idle);

    let out = run_until_done(
        &mut c,
        &mut doc,
        &mut host,
        "print(len(doc.query('Beam')))\nprint(doc.query('Beam').span.max())",
    );
    assert_eq!(out, ["76", "10.0"]);

    let undo0 = doc.undo_len();
    let code = "b = next(iter(doc.query('Beam')))\nwith doc.transaction('セルから') as tx:\n    tx.set(b, section='H-200×100')\nprint(doc.undo_len)";
    let out = run_until_done(&mut c, &mut doc, &mut host, code);
    assert_eq!(out, [(undo0 + 1).to_string()]);
    assert!(doc.undo());

    // 例外はトレースバックとして流れ、コンソールは続けて使える
    let out = run_until_done(&mut c, &mut doc, &mut host, "1 / 0");
    assert!(out.iter().any(|l| l.contains("ZeroDivisionError")), "{out:?}");
    let out = run_until_done(&mut c, &mut doc, &mut host, "6 * 7");
    assert_eq!(out, ["42"]);

    // @dd.command で登録したコマンドがホストのレジストリに並び、UI スレッドから実行できる
    let code = "@dd.command('user.hello', 'こんにちは', workspace='factory', group='テスト')\ndef hello(ctx, n: int = 2):\n    return len(ctx.query('Beam')) * n\n";
    run_until_done(&mut c, &mut doc, &mut host, code);
    let cmd = host.registry().get("user.hello").expect("登録された");
    assert_eq!(cmd.tier, daidalos_command::Tier::Python);
    let r = host.execute(
        &mut doc,
        &Context::new("factory"),
        "user.hello",
        serde_json::json!({"n": 3}),
        daidalos_command::Source::Ui,
    );
    assert_eq!(r.unwrap(), daidalos_contrib::Dispatch::Done(serde_json::json!(228)));

    // CPython はプロセスに 1 つ(コンソールも 1 つ)なので、モックのサンプルも同じ流れで試す
    host.remove_plugin("py.user");
    mock_samples_run_in_console(&mut c, &mut doc, &mut host);
}

/// モックのサンプル 4 本(`crates/daidalos-shell/samples/`)がアプリ内コンソールで動く。2 は 1 つの Undo、3 のコマンドはリボンから呼べる、4 は選択に効く
fn mock_samples_run_in_console(c: &mut Console, doc: &mut daidalos_core::Document, host: &mut Host) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/daidalos-shell/samples");
    let sample = |n: &str| std::fs::read_to_string(dir.join(n)).expect("サンプルがある");
    let (c, doc, host) = (c, doc, host);
    let out = run_until_done(c, doc, host, &sample("01_query.py"));
    assert_eq!(out[0], "76 本の梁", "{out:?}");
    assert!(out.iter().any(|l| l.contains("検定比 0.6 以上: 12 本")), "{out:?}");

    let undo0 = doc.undo_len();
    let out = run_until_done(c, doc, host, &sample("02_transaction.py"));
    assert!(out[0].starts_with("24 件の変更"), "{out:?}");
    assert_eq!(doc.undo_len(), undo0 + 1, "1 つの Undo");

    run_until_done(c, doc, host, &sample("03_command.py"));
    let cmd = host.registry().get("py.demo.downsize").expect("登録された");
    assert!(cmd.in_workspace("factory") && !cmd.in_workspace("struct"));
    assert!(
        host.menus().iter().any(|(_, m)| m.at == "ribbon/factory/Python"),
        "リボンに並ぶ"
    );

    let beams: Vec<u64> = doc
        .query::<(&daidalos_core::ElementId, &daidalos_core::components::Kind)>()
        .iter()
        .filter(|(_, k)| **k == daidalos_core::components::Kind::Beam)
        .map(|(i, _)| i.0)
        .take(2)
        .collect();
    let mut sel = beams.clone();
    let out = run_with_selection(c, doc, host, &sample("04_selection.py"), &mut sel);
    assert!(out[0].starts_with("2 要素を選択中。うち梁 2 本"), "{out:?}");
}
