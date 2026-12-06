use daidalos_command::{
    Arg, ArgSchema, ArgType, Command, CommandError, Context, Exec, Expr, Handler, Registry, Source, execute,
    normalize_key,
};
use daidalos_core::Document;
use serde_json::{Value, json};

#[test]
fn when_parses_mock_examples() {
    let e = Expr::parse("workspace == struct && selection.any(Beam)").unwrap();
    assert!(e.is_true(&Context::new("struct").select("Beam", 1)));
    assert_eq!(
        e.eval(&Context::new("arch").select("Beam", 1)),
        Err("ワークスペースが struct".into())
    );
    assert_eq!(e.eval(&Context::new("struct")), Err("梁を選択中".into()));
    let e = Expr::parse("!(undo.available || opt.has_result) && selection.count >= 2").unwrap();
    assert!(e.is_true(&Context::new("x").select("Wall", 1).select("Beam", 1)));
    assert_eq!(
        e.eval(&Context::new("x").select("Wall", 2).flag("opt.has_result", true)),
        Err("「元に戻せる変更がある または 最適化の結果がある」ではない".into())
    );
    assert_eq!(
        e.eval(&Context::new("x").select("Wall", 1)),
        Err("selection.count >= 2".into())
    );
    let e = Expr::parse("selection.any(Wall) || selection.any(Column)").unwrap();
    assert_eq!(e.eval(&Context::new("x")), Err("壁を選択中 または 柱を選択中".into()));
    assert!(
        Expr::parse("workspace != 'mech'")
            .unwrap()
            .is_true(&Context::new("arch"))
    );
    // 未定義の変数は偽
    assert!(!Expr::parse("foo.bar").unwrap().is_true(&Context::new("x")));
}

#[test]
fn when_errors() {
    for (src, msg) in [
        ("selection.any(Beam", "「)」がありません"),
        ("a &&", "変数名が必要です"),
        ("a b", "余分なもの"),
        ("foo()", "関数 foo"),
        ("a == ", "比較する値"),
        ("a @ b", "使えない文字"),
        ("a == 'x", "閉じていません"),
    ] {
        let e = Expr::parse(src).unwrap_err().to_string();
        assert!(e.contains(msg), "{src}: {e}");
    }
}

fn schema() -> ArgSchema {
    let arg = |name: &str, ty, required| Arg {
        name: name.into(),
        ty,
        title: String::new(),
        description: String::new(),
        required,
        default: None,
        minimum: None,
        maximum: None,
        choices: vec![],
        format: None,
    };
    let mut ratio = arg("max_ratio", ArgType::Number, false);
    ratio.default = Some(json!(1.0));
    ratio.maximum = Some(1.0);
    let mut grade = arg("grade", ArgType::String, false);
    grade.choices = vec!["SS400".into(), "SN490".into()];
    ArgSchema(vec![ratio, arg("section", ArgType::String, true), grade])
}

#[test]
fn args_schema_for_ui_python_mcp() {
    let s = schema();
    assert_eq!(
        s.validate(&json!({ "section": "H-400" })).unwrap(),
        json!({ "section": "H-400", "max_ratio": 1.0 })
    );
    assert!(s.validate(&Value::Null).unwrap_err().contains("section は必須"));
    assert!(s.validate(&json!({ "section": 1 })).unwrap_err().contains("string"));
    assert!(
        s.validate(&json!({ "section": "a", "max_ratio": 2.0 }))
            .unwrap_err()
            .contains("範囲外")
    );
    assert!(
        s.validate(&json!({ "section": "a", "grade": "SM" }))
            .unwrap_err()
            .contains("SS400 / SN490")
    );
    assert!(
        s.validate(&json!({ "section": "a", "x": 1 }))
            .unwrap_err()
            .contains("x という引数")
    );
    assert_eq!(
        s.json_schema(),
        json!({
            "type": "object",
            "properties": {
                "max_ratio": { "type": "number", "default": 1.0, "maximum": 1.0 },
                "section": { "type": "string" },
                "grade": { "type": "string", "enum": ["SS400", "SN490"] }
            },
            "required": ["section"],
            "additionalProperties": false
        })
    );
    let mut c = Command::new("acme.beam-opt.run", "梁断面最適化", "acme.beam-opt");
    c.args_schema = s;
    assert_eq!(
        c.python_signature(),
        "def acme_beam_opt_run(section: str, max_ratio: float = 1.0, grade: str | None = None) -> None: ..."
    );
    assert_eq!(c.mcp_tool()["name"], "acme.beam-opt.run");
    assert_eq!(c.mcp_tool()["inputSchema"]["required"], json!(["section"]));
}

#[test]
fn keys_are_normalized() {
    assert_eq!(normalize_key("shift+ctrl+r"), "Ctrl Shift R");
    assert_eq!(normalize_key("Ctrl Shift R"), "Ctrl Shift R");
    assert_eq!(normalize_key("esc"), "Esc");
    assert_eq!(normalize_key("cmd+k"), "Meta K");
}

fn cmd(id: &str, title: &str, yomi: &str, ws: &str, when: Option<&str>) -> Command {
    let mut c = Command::new(id, title, "p");
    c.yomi = yomi.into();
    c.workspaces = vec![ws.into()];
    c.when = when.map(|w| Expr::parse(w).unwrap());
    c
}

fn registry() -> Registry {
    let mut r = Registry::new();
    r.add(cmd("arch.wall", "壁", "かべ", "arch", None)).unwrap();
    r.add(cmd("struct.beam", "梁", "はり", "struct", None)).unwrap();
    r.add(cmd(
        "struct.section",
        "断面を変更",
        "だんめんをへんこう",
        "struct",
        Some("selection.any(Beam)"),
    ))
    .unwrap();
    r.add(cmd(
        "arch.sectionview",
        "断面図を作成",
        "だんめんずをさくせい",
        "arch",
        None,
    ))
    .unwrap();
    r.add(cmd(
        "acme.beam-opt.run",
        "梁断面最適化",
        "はりだんめんさいてきか",
        "struct",
        None,
    ))
    .unwrap();
    r.add(cmd("cfd.contour", "断面コンター", "だんめんこんたー", "cfd", None))
        .unwrap();
    r
}

fn ids(r: &Registry, q: &str, cx: &Context) -> Vec<String> {
    r.search(q, cx).into_iter().map(|h| h.id).collect()
}

#[test]
fn search_japanese_romaji_and_ranking() {
    let mut r = registry();
    assert!(matches!(
        r.add(cmd("arch.wall", "x", "", "*", None)),
        Err(CommandError::Duplicate(_))
    ));
    let cx = Context::new("struct");
    // 日本語・読み・ローマ字・カタカナ・ID
    assert_eq!(ids(&r, "壁", &cx), ["arch.wall"]);
    assert_eq!(ids(&r, "kabe", &cx), ["arch.wall"]);
    assert_eq!(ids(&r, "かべ", &cx), ["arch.wall"]);
    assert_eq!(ids(&r, "カベ", &cx), ["arch.wall"]);
    assert_eq!(ids(&r, "wall", &cx), ["arch.wall"]);
    // あいまい一致(飛び飛び)と複数語
    assert!(ids(&r, "bmopt", &cx).contains(&"acme.beam-opt.run".to_string()));
    assert_eq!(ids(&r, "梁 最適", &cx), ["acme.beam-opt.run"]);
    // 前方一致が先。使えない(選択がない)ものは理由付きで最後
    let hits = r.search("danmen", &cx);
    let order: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(
        order,
        ["arch.sectionview", "cfd.contour", "acme.beam-opt.run", "struct.section"]
    );
    assert_eq!(hits[3].disabled.as_deref(), Some("梁を選択中"));
    // 同じくらい合うなら、ワークスペースが合うものが先
    assert_eq!(ids(&r, "danmen", &Context::new("cfd"))[0], "cfd.contour");
    // 選択と合うものは上がる
    let sel = Context::new("struct").select("Beam", 3);
    assert_eq!(ids(&r, "danmen", &sel)[0], "struct.section");
    // 最近使ったものは上がる
    r.note_used("cfd.contour");
    assert_eq!(ids(&r, "danmen", &cx)[0], "cfd.contour");
    assert_eq!(r.search("", &cx).len(), 6);
}

#[test]
fn key_conflicts_and_lookup() {
    let mut r = registry();
    r.bind_key("arch.wall", "Shift W").unwrap();
    r.bind_key("struct.beam", "shift+w").unwrap();
    assert!(r.key_conflicts().is_empty(), "ワークスペースが重ならなければ衝突しない");
    r.bind_key("arch.sectionview", "W+Shift").unwrap();
    let c = r.key_conflicts();
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].commands, ["arch.wall", "arch.sectionview"]);
    assert_eq!(r.lookup_key("Shift W", &Context::new("struct")).len(), 1);
    assert!(r.bind_key("nothing", "F1").is_err());
    assert_eq!(r.remove_plugin("p"), 6);
    assert!(r.is_empty());
}

struct Undoer;

impl Handler for Undoer {
    fn call(&self, command: &str, cx: &mut Exec<'_>) -> Result<Value, CommandError> {
        match command {
            "core.undo" => Ok(json!(cx.undo())),
            "x.spawn" => {
                let id = cx.doc().len();
                // 書き込み権限がないので失敗し、Tx ごと戻る
                cx.set_value(daidalos_core::ElementId(1), "Name", Some(json!("a")))?;
                Ok(json!(id))
            }
            _ => Err(CommandError::NotImplemented(command.into())),
        }
    }
}

#[test]
fn execute_path() {
    let mut doc = Document::new();
    let mut tx = doc.begin("要素");
    tx.spawn();
    tx.commit(daidalos_core::Op::new("t", Source::Api));
    let mut undo = Command::new("core.undo", "元に戻す", "core.edit");
    undo.undo = false;
    undo.when = Some(Expr::parse("undo.available").unwrap());
    let mut cx = Context::new("arch");
    cx.sync(&doc);
    assert_eq!(
        execute(&undo, &Undoer, &mut doc, &cx, Value::Null, Source::Ui).unwrap(),
        json!(true)
    );
    assert!(doc.is_empty());
    cx.sync(&doc);
    let e = execute(&undo, &Undoer, &mut doc, &cx, Value::Null, Source::Ui).unwrap_err();
    assert_eq!(e.to_string(), "core.undo は今は使えません(条件: 元に戻せる変更がある)");
    let w = Command::new("x.spawn", "x", "x");
    assert!(matches!(
        execute(&w, &Undoer, &mut doc, &cx, Value::Null, Source::Cli),
        Err(CommandError::Permission { .. })
    ));
    assert!(doc.oplog().iter().all(|o| o.op.command != "x.spawn"));
}
