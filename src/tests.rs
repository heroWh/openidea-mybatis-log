use super::*;
use openidea_plugin::mock::MockHost;
use serde_json::Value;

fn inactive() -> (MockHost, MyBatis) {
    let host = MockHost::install().with_capabilities(&[
        "run.output",
        "editor.read",
        "project.read",
        "clipboard",
        "storage",
    ]);
    host.on_own_command("show", |_| Ok(None));
    let mut plugin = MyBatis::default();
    plugin
        .activate(&host.context("discovery.mybatis-log"))
        .unwrap();
    (host, plugin)
}
fn setup() -> (MockHost, MyBatis) {
    let (host, mut plugin) = inactive();
    plugin
        .run_command("toggle", &host.invocation(), None)
        .unwrap();
    (host, plugin)
}
fn chunk(run: &str, stream: &str, text: &str) -> Event {
    Event::Other {
        kind: "run-output".into(),
        data: json!({"runId":run,"stream":stream,"text":text,"configId":null}).to_string(),
    }
}
fn send(p: &mut MyBatis, h: &MockHost, m: Value) {
    p.handle(VIEW, ViewEvent::Message(m.to_string()), &h.invocation())
        .unwrap();
}
fn last(h: &MockHost) -> Value {
    serde_json::from_str(&h.view_messages().last().unwrap().1).unwrap()
}
#[test]
fn run_debug_and_stderr_are_independent() {
    let (h, mut p) = setup();
    let i = h.invocation();
    p.handle_events(
        &[
            chunk("run-1", "stdout", "==> Preparing: SELECT ?\n==> Param"),
            chunk("debug-1", "stdout", "==> Preparing: UPDATE t SET k=?\n"),
            chunk("run-1", "stderr", "==> Parameters: 99(Long)\n"),
            chunk("debug-1", "stdout", "==> Parameters: O'Neil(String)\n"),
            chunk("run-1", "stdout", "eters: 42(Integer)\n"),
        ],
        &i,
    );
    assert_eq!(last(&h)["rows"][0]["sql"], "UPDATE t SET k='O''Neil';");
    assert_eq!(last(&h)["rows"][1]["sql"], "SELECT 42;");
    let output = h.output();
    assert!(output.values().next().unwrap().contains("SELECT 42;"));
    send(&mut p, &h, json!({"op":"copy","ids":[1,2],"pretty":false}));
    assert_eq!(
        h.clipboard().unwrap(),
        "UPDATE t SET k='O''Neil';\nSELECT 42;"
    );
    h.set_project_root(Some("/different"));
    send(&mut p, &h, json!({"op":"ready"}));
    assert_eq!(last(&h)["rows"], json!([]));
    h.set_project_root(Some("/project"));
    send(&mut p, &h, json!({"op":"ready"}));
    assert_eq!(last(&h)["rows"].as_array().unwrap().len(), 2);
}
#[test]
fn pause_and_clear_drop_incomplete_pairs() {
    let (h, mut p) = setup();
    let i = h.invocation();
    let prepare = chunk("run-3", "stdout", "Preparing: SELECT ?\n");
    let param = chunk("run-3", "stdout", "Parameters: 2(Integer)\n");
    p.handle_events(std::slice::from_ref(&prepare), &i);
    send(&mut p, &h, json!({"op":"pause","value":true}));
    p.handle_events(&[prepare.clone(), param.clone()], &i);
    send(&mut p, &h, json!({"op":"pause","value":false}));
    p.handle_events(&[param.clone(), prepare.clone()], &i);
    assert!(p.session(&i).rows.is_empty());
    p.handle_events(&[param.clone(), prepare], &i);
    assert_eq!(p.session(&i).rows.len(), 1);
    send(&mut p, &h, json!({"op":"clear"}));
    p.handle_events(&[param], &i);
    assert!(p.session(&i).rows.is_empty());
    assert!(h.output().values().all(|s| s.is_empty()));
}
#[test]
fn import_editor_and_web() {
    let (h, mut p) = inactive();
    let text = "==> Preparing: SELECT ?\n==> Parameters: 中文(String)";
    h.open_editor("x.log", "text", text, &[(0, 0, 1, 26)]);
    p.run_command("selection", &h.invocation(), None).unwrap();
    assert_eq!(h.revealed_views(), vec!["sql"]);
    assert_eq!(last(&h)["rows"][0]["sql"], "SELECT '中文';");
    assert_eq!(h.editor_text(), text);
    send(&mut p, &h, json!({"op":"import","text":text}));
    assert_eq!(last(&h)["imported"], true);
    assert_eq!(last(&h)["rows"].as_array().unwrap().len(), 2);
    send(
        &mut p,
        &h,
        json!({"op":"import","text":"Preparing: SELECT ?\nParameters: "}),
    );
    assert_eq!(last(&h)["error"], true);
}
#[test]
fn ring_and_partial_failure() {
    let (h, mut p) = setup();
    let text =
        "Preparing: SELECT 1\nParameters:\n".repeat(305) + "Preparing: SELECT ?\nParameters:\n";
    p.handle_events(&[chunk("run-1", "stdout", &text)], &h.invocation());
    assert_eq!(last(&h)["rows"].as_array().unwrap().len(), ROW_LIMIT);
    assert_eq!(last(&h)["first"], 6);
    assert_eq!(last(&h)["skipped"], 1);
}
#[test]
fn toggle_defaults_off_and_remembers_only_the_project_switch() {
    let (host, mut p) = inactive();
    let ctx = host.invocation();
    let event = chunk("run-1", "stdout", "==> Executing: select 42\n");
    p.handle_events(std::slice::from_ref(&event), &ctx);
    assert!(p.session(&ctx).paused && p.session(&ctx).rows.is_empty());
    p.run_command("toggle", &ctx, None).unwrap();
    assert_eq!(host.revealed_views(), vec!["sql"]);
    p.handle_events(std::slice::from_ref(&event), &ctx);
    assert_eq!(p.session(&ctx).rows.len(), 1);
    let mut reactivated = MyBatis::default();
    assert!(!reactivated.session(&ctx).paused);
    assert!(reactivated.session(&ctx).rows.is_empty());
    host.set_project_root(Some("/other"));
    assert!(reactivated.session(&ctx).paused);
    host.set_project_root(Some("/project"));
    reactivated.run_command("toggle", &ctx, None).unwrap();
    assert!(reactivated.session(&ctx).paused);
    reactivated.handle_events(&[event], &ctx);
    assert!(reactivated.session(&ctx).rows.is_empty());
    reactivated.run_command("show", &ctx, None).unwrap();
    assert!(!reactivated.session(&ctx).paused);
}
#[test]
fn timestamped_spring_log_preserves_preparing_header() {
    let (h, mut p) = setup();
    let ctx = h.invocation();
    let line = "03-14 09:30:00.439 DEBUG 4096 [          main] c.demo.BookMapper.findByGenre(BaseJdbcLogger.java:137): ==>";
    let sql = "SELECT id, title, price FROM books WHERE genre = ? ORDER BY title";
    let text = format!(
        "{line}  Preparing: {sql}\n{} Parameters: history(String)\n",
        line.replace(".439", ".445")
    );
    p.handle_events(&[chunk("debug-2", "stdout", &text)], &ctx);
    let row = &last(&h)["rows"][0];
    assert_eq!(row["header"], line);
    assert_eq!(row["sql"], sql.replace("?", "'history'") + ";");
    assert!(
        h.output()
            .values()
            .next()
            .unwrap()
            .starts_with(&format!("-- 1 -- {line}\nSELECT"))
    );
}
