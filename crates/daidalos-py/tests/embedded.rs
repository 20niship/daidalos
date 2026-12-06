//! アプリ内コンソール(A)の経路: 組み込みの CPython が専用スレッドでコードを実行し、
//! ドキュメントの操作は UI スレッド(ここではテスト本体)が `pump` で処理する。
//! pyarrow の入った仮想環境(`python/.venv`)がなければ飛ばす。

use std::time::{Duration, Instant};

use daidalos_command::Context;
use daidalos_contrib::Host;
use daidalos_py::{Console, State};

fn run_until_done(c: &mut Console, doc: &mut daidalos_core::Document, host: &mut Host, code: &str) -> Vec<String> {
    c.run(code);
    let cx = Context::new("dev");
    let mut sel = Vec::new();
    let mut out = Vec::new();
    let t = Instant::now();
    loop {
        c.pump(doc, host, &cx, &mut sel);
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
}
