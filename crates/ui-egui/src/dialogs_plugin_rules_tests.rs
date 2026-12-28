//! The rules manager of a plugin's rule type, on a neutral plugin: "Bearings", whose rule type
//! "Bearing seats" has a clearance length and a fit choice, and whose entry `seat` (each run adds
//! a box) picks one with a rule picker.
use super::*;
use crate::scenario::Harness;
use std::sync::Arc;

/// The bearings plugin, installed in `h`'s session and listed. Each `seat` run adds a 1 mm box,
/// whatever its rule: the manager is about which features run again, not what they make.
fn bearings(h: &mut Harness) {
    let src = h.dir.join("bearings-src");
    std::fs::create_dir_all(&src).unwrap();
    let (name, version) = solidcraft_engine::plugin::API.rsplit_once('@').unwrap();
    let wat = include_str!("plugin_menu_fixture.wat").replace("PLUGIN_PACKAGE", name).replace("PLUGIN_VERSION", version);
    let args = r#"{"length":1,"width":1,"height":1}"#;
    let (params, data) = ("      local.get 2\n      local.get 3\n", "    (data (;0;) (i32.const 512) \"solid.box\")\n");
    assert!(wat.contains(params) && wat.contains(data));
    let wat = wat.replacen(params, &format!("      i32.const 1024\n      i32.const {}\n", args.len()), 1).replacen(
        data,
        &format!("{data}    (data (i32.const 1024) \"{}\")\n", args.replace('"', "\\22")),
        1,
    );
    let manifest = json!({"id":"bearings","name":"Bearings","version":"0.1.0","capabilities":["commands@0.1"],"runtime":{
        "module":"plugin.wasm","commands":["solid.box"],"limits":{"fuel":10_000_000,"memory_mib":2,"deadline_ms":5000},
        "entries":[{"name":"seat","effect":"edit","input_schema":{"type":"object","properties":{
            "rule":{"type":"string","title":"Rule","x-solidcraft-rule":"seats"}}},"slots":[{"kind":"menu","name":"Seat"}]}],
        "rules":{"seats":{"title":"Bearing seats","schema":{"type":"object","properties":{
            "clearance":{"type":"number","title":"Clearance","unit":"mm","minimum":0,"default":0.02},
            "fit":{"type":"string","title":"Fit","enum":["sliding","press"],"default":"sliding"}}},
            "default_rule":{"name":"Normal"}}}}});
    let wasm = wat::parse_str(&wat).unwrap();
    let zip = src.join("bearings.zip");
    std::fs::write(&zip, solidcraft_io::safe_zip::write(&[("plugin.json", manifest.to_string().as_bytes()), ("plugin.wasm", &wasm)]).unwrap())
        .unwrap();
    h.app.session.plugin_state.plugins_dir = Some(h.dir.join("plugins"));
    h.app.session.execute("plugin.install", &json!({"path": zip, "replace": true, "approve": {}})).unwrap();
    crate::plugin_menu::refresh(&mut h.app);
}

/// A `seat` feature named `name`, picking the rule `rule` (empty: the active one).
fn seat(h: &mut Harness, name: &str, rule: &str) -> u64 {
    let params = if rule.is_empty() { json!({}) } else { json!({"rule": rule}) };
    let made = h.app.run("plugin.feature", json!({"plugin": "bearings", "entry": "seat", "params": params, "name": name})).unwrap();
    made["feature"].as_u64().unwrap()
}

fn form(h: &mut Harness) -> &mut PluginRules {
    match h.app.dialog.as_mut().map(|d| &mut d.kind) {
        Some(Kind::PluginRules(k)) => &mut **k,
        other => panic!("the rules manager is open: {other:?}"),
    }
}

/// Type `value` into the manager's field `key`: a number's expression, or a choice's value.
fn set(h: &mut Harness, key: &str, value: &str) {
    let (field, input) = form(h).fields.iter_mut().find(|(field, _)| field.key == key).unwrap_or_else(|| panic!("no field {key}"));
    match (&field.kind, input) {
        (_, Input::Typed(text)) => *text = value.to_owned(),
        (SchemaKind::Choice { values, .. }, Input::Choice(chosen)) => *chosen = values.iter().position(|v| v == value),
        other => panic!("{key}: {other:?}"),
    }
}

/// Open the manager on the rule `rule` (none: the active one), shown and loaded.
fn manage(h: &mut Harness, rule: Option<&str>) {
    open(&mut h.app, "bearings", "seats", rule);
    h.frames(4);
}

/// Choose "New rule…" named `name`.
fn new_rule(h: &mut Harness, name: &str) {
    let new = rules(&h.app, "bearings", "seats").len();
    form(h).pick = new;
    h.frames(2);
    form(h).name = name.to_owned();
}

/// How far the design's ids moved while `act` ran: each feature that ran again moves them.
fn moved(h: &mut Harness, act: impl FnOnce(&mut Harness)) -> u64 {
    let before = h.app.session.doc.next_id;
    act(h);
    h.app.session.doc.next_id - before
}

fn ok(h: &mut Harness) {
    h.step(&json!({"widget": "OK"})).unwrap();
    h.frames(4);
    assert!(h.app.dialog.is_none(), "OK closes the manager");
}

/// Undo takes the step back, rules and features both, and redo makes it again.
fn undoes(h: &mut Harness, before: &Arc<solidcraft_engine::doc::Document>) {
    let after = h.app.session.doc.clone();
    h.app.run("edit.undo", json!({})).unwrap();
    assert_eq!(h.app.session.doc.plugin_rules, before.plugin_rules);
    assert_eq!(h.app.session.doc.features, before.features);
    h.app.run("edit.redo", json!({})).unwrap();
    assert_eq!(h.app.session.doc.plugin_rules, after.plugin_rules);
    assert_eq!(h.app.session.doc.features, after.features);
}

fn clearance(h: &Harness, rule: &str) -> Option<String> {
    let set = h.app.session.doc.rule_set("bearings", "seats")?;
    set.rule(Some(rule))?.values.get("clearance")?.as_str().map(str::to_owned)
}

/// The manager makes, edits, activates and deletes rules through `plugin.manage_rule`: the
/// features that use a rule run again with each change, only those, a deletion that leaves a
/// feature without its rule says so in the dialog, and undo takes back each step.
#[test]
fn the_plugin_rules_manager_edits_rules_and_the_features_that_use_them_follow() {
    let mut h = Harness::new();
    h.app.home.open = false;
    bearings(&mut h);
    let a = seat(&mut h, "Seat A", "");
    let b = seat(&mut h, "Seat B", "");

    // The design has no rule yet: the manager shows the plugin's default rule, its values filled in.
    manage(&mut h, None);
    assert_eq!(form(&mut h).title, "Bearing seats");
    assert_eq!(form(&mut h).pick, 0);
    let fields: Vec<(String, Input)> = form(&mut h).fields.iter().map(|(f, i)| (f.key.clone(), i.clone())).collect();
    assert_eq!(fields, [("clearance".to_owned(), Input::Typed("0.02 mm".into())), ("fit".to_owned(), Input::Choice(Some(0)))]);

    // 1. A new rule, made active: both features, which pick the active rule, run again.
    new_rule(&mut h, "Snug");
    form(&mut h).active = true;
    set(&mut h, "clearance", "0.01 mm");
    set(&mut h, "fit", "press");
    let shown = form(&mut h).clone();
    let commands = commands(&h.app, &shown).unwrap();
    assert_eq!(
        commands,
        [(
            COMMAND.to_owned(),
            json!({"plugin":"bearings","type":"seats","name":"Snug","active":true,"values":{"clearance":"0.01 mm","fit":"press"}})
        )]
    );
    let before = h.app.session.doc.clone();
    let both = moved(&mut h, ok);
    assert!(both > 0, "the features ran again");
    let set_now = h.app.session.doc.rule_set("bearings", "seats").unwrap().clone();
    assert_eq!(set_now.active_name(), Some("Snug"));
    assert_eq!(clearance(&h, "Snug").as_deref(), Some("0.01 mm"));
    for id in [a, b] {
        assert_eq!(h.app.session.doc.plugin_run(id).unwrap().error, None);
    }
    undoes(&mut h, &before);

    // 2. A value edited: both run again, with it.
    manage(&mut h, None);
    assert_eq!(form(&mut h).pick, 0, "the manager opens on the active rule");
    assert!(form(&mut h).active);
    set(&mut h, "clearance", "0.03 mm");
    let before = h.app.session.doc.clone();
    assert_eq!(moved(&mut h, ok), both, "both features ran again");
    assert_eq!(clearance(&h, "Snug").as_deref(), Some("0.03 mm"));
    let parameter = h.app.session.doc.param_values().0.get("bearings_seats_clearance").map(|v| v.v);
    assert!(parameter.is_some_and(|v| (v - 0.03).abs() < 1e-9), "the features read 0.03 mm: {parameter:?}");
    undoes(&mut h, &before);

    // 3. A second rule, not active, that only Seat A picks: only Seat A follows it.
    manage(&mut h, None);
    new_rule(&mut h, "Loose");
    form(&mut h).active = false;
    set(&mut h, "clearance", "0.08 mm");
    assert_eq!(moved(&mut h, ok), 0, "a rule nothing picks runs nothing");
    assert_eq!(h.app.session.doc.rule_set("bearings", "seats").unwrap().active_name(), Some("Snug"));
    let one = moved(&mut h, |h| {
        h.app.run("plugin.feature", json!({"plugin": "bearings", "entry": "seat", "params": {"rule": "Loose"}, "replace": a})).unwrap();
    });
    assert!(one > 0 && one < both, "one feature is less than two: {one} of {both}");
    manage(&mut h, Some("Loose"));
    assert_eq!(form(&mut h).pick, 1);
    assert!(!form(&mut h).active);
    set(&mut h, "clearance", "0.09 mm");
    let before = h.app.session.doc.clone();
    assert_eq!(moved(&mut h, ok), one, "only Seat A ran again");
    undoes(&mut h, &before);
    manage(&mut h, Some("Snug"));
    set(&mut h, "clearance", "0.04 mm");
    assert_eq!(moved(&mut h, ok), one, "only Seat B, which picks the active rule");

    // 4. Deleting the rule Seat A names: Seat A can't run again, keeps its output, and the
    // dialog says why.
    manage(&mut h, Some("Loose"));
    let before = h.app.session.doc.clone();
    h.step(&json!({"widget": "Delete rule"})).unwrap();
    h.frames(4);
    let names: Vec<String> = h.app.session.doc.rule_set("bearings", "seats").unwrap().rules.iter().map(|r| r.name.clone()).collect();
    assert_eq!(names, ["Snug"]);
    let notes = form(&mut h).notes.clone();
    assert!(notes.iter().any(|n| n.contains("Seat A") && n.contains("Loose")), "{notes:?}");
    assert!(h.app.session.doc.plugin_run(a).unwrap().error.is_some());
    assert_eq!(h.app.session.doc.plugin_run(b).unwrap().error, None);
    assert_eq!(form(&mut h).pick, 0, "the manager shows the first rule again");
    h.app.dialog = None;
    undoes(&mut h, &before);
    h.app.run("edit.undo", json!({})).unwrap();
    assert_eq!(h.app.session.doc.plugin_run(a).unwrap().error, None, "undo brings back the rule and Seat A's run");
}

/// A plugin without ribbon groups ends its Plugins-menu section with "Manage Bearing seats…",
/// which opens the manager; a value the schema refuses keeps OK from running.
#[test]
fn a_plugins_menu_section_ends_with_its_rule_types_manager() {
    let mut h = Harness::new();
    h.app.home.open = false;
    bearings(&mut h);
    let rows = crate::plugin_menu::rows(&h.app);
    let section = rows.iter().find(|row| row.id == "plugin:0").expect("the plugin's submenu");
    let last = section.children.last().unwrap();
    assert_eq!((last.id.as_str(), last.label.as_str()), ("plugin_rules:0:seats", "Manage Bearing seats…"));
    crate::plugin_menu::choose(&mut h.app, &last.id);
    h.frames(4);
    assert_eq!(form(&mut h).kind, "seats");
    assert!(!form(&mut h).fields.is_empty(), "the rule type's fields are drawn");
    assert!(h.widget("Delete rule").is_none(), "the plugin's default rule is not the design's to delete");
    set(&mut h, "clearance", "-1 mm");
    let before = h.app.session.doc.clone();
    h.step(&json!({"widget": "OK"})).unwrap();
    h.frames(4);
    assert_eq!(h.app.session.doc.plugin_rules, before.plugin_rules, "a negative clearance is refused");
}

/// "Edit rules…" at the bottom of a rule picker opens the manager on the rule the picker shows;
/// closed again, the picker lists the rules as they are then.
#[test]
fn a_rule_pickers_edit_rules_opens_the_manager_on_its_rule() {
    let mut h = Harness::new();
    h.app.home.open = false;
    bearings(&mut h);
    for name in ["Snug", "Loose"] {
        h.app.run(COMMAND, json!({"plugin": "bearings", "type": "seats", "name": name})).unwrap();
    }
    let a = seat(&mut h, "Seat A", "Loose");
    crate::plugin_menu::edit_plugin_feature(&mut h.app, a).unwrap();
    h.app.plugin_menu.dialogs.last_mut().unwrap().preview = false;
    h.frames(4);
    h.step(&json!({"widget": "Loose"})).unwrap();
    h.frames(2);
    h.step(&json!({"widget": "Edit rules…"})).unwrap();
    h.frames(4);
    assert_eq!(form(&mut h).pick, 1, "the manager shows Loose");
    assert!(!form(&mut h).fields.is_empty());
    let picked = h.app.plugin_menu.dialog().unwrap().fields.as_ref().unwrap()[0].1.clone();
    assert_eq!(picked, Input::Text("Loose".into()), "the picker keeps its rule");
    new_rule(&mut h, "Press");
    ok(&mut h);
    h.step(&json!({"widget": "Loose"})).unwrap();
    h.frames(2);
    assert!(h.widget("Press").is_some(), "the picker lists the new rule");
}
