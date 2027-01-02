//! The rules table of a plugin's rule type, on a neutral plugin: "Fasteners", whose rule type
//! "Fasteners" has a clearance and a head gap (mm), a countersink check and a countersink angle
//! (degrees, shown only while countersink is ticked), and whose entry `fasten` (each run adds a
//! box) picks one with a rule picker.
use super::*;
use crate::scenario::Harness;
use std::sync::Arc;

/// The fasteners plugin, installed in `h`'s session and listed. Each `fasten` run adds a 1 mm box,
/// whatever its rule: the table is about which features run again, not what they make.
fn fasteners(h: &mut Harness) {
    let src = h.dir.join("fasteners-src");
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
    let manifest = json!({"id":"fasteners","name":"Fasteners","version":"0.1.0","capabilities":["commands@0.1"],"runtime":{
        "module":"plugin.wasm","commands":["solid.box"],"limits":{"fuel":10_000_000,"memory_mib":2,"deadline_ms":5000},
        "entries":[{"name":"fasten","effect":"edit","input_schema":{"type":"object","properties":{
            "rule":{"type":"string","title":"Rule","x-solidcraft-rule":"fasteners"}}},"slots":[{"kind":"menu","name":"Fasten"}]}],
        // Bolts lists before Fasteners, which ends the plugin's menu section.
        "rules":{"bolts":{"title":"Bolts","schema":{"type":"object","properties":bolt_fields()},"default_rule":{"name":"Metric"}},
            "fasteners":{"title":"Fasteners","schema":{"type":"object","properties":{
            "clearance":{"type":"number","title":"Clearance","unit":"mm","minimum":0,"default":0.2},
            "head_gap":{"type":"number","title":"Head gap","unit":"mm","minimum":0,"default":0.5},
            "countersink":{"type":"boolean","title":"Countersink","default":false},
            "countersink_angle":{"type":"number","title":"Countersink angle","unit":"deg","minimum":60,"maximum":120,"default":90,
                "x-solidcraft-visible-when":{"field":"countersink","eq":true}}}},
            "default_rule":{"name":"Standard"}},
        // A rule that holds a table: size bands, each a tolerance up to a nominal size.
        "tolerances":{"title":"Tolerances","schema":{"type":"object","properties":{
            "bands":{"type":"array","title":"Size bands","items":{"type":"object","properties":{
                "up_to":{"type":"number","title":"Up to","unit":"mm","minimum":0,"default":10},
                "value":{"type":"number","title":"Tolerance","unit":"mm","minimum":0,"default":0.1}}},
                "default":[{"up_to":10,"value":0.1},{"up_to":50,"value":0.2},{"up_to":200,"value":0.3}]}}},
            "default_rule":{"name":"ISO"}}}}});
    let wasm = wat::parse_str(&wat).unwrap();
    let zip = src.join("fasteners.zip");
    std::fs::write(&zip, solidcraft_io::safe_zip::write(&[("plugin.json", manifest.to_string().as_bytes()), ("plugin.wasm", &wasm)]).unwrap())
        .unwrap();
    h.app.session.plugin_state.plugins_dir = Some(h.dir.join("plugins"));
    h.app.session.execute("plugin.install", &json!({"path": zip, "replace": true, "approve": {}})).unwrap();
    crate::plugin_menu::refresh(&mut h.app);
}

/// The rule type "Bolts": more fields than a card of the default width shows at once, with long
/// titles.
fn bolt_fields() -> Value {
    let titles = [
        "Shank diameter Ø",
        "Head diameter Ø",
        "Head height",
        "Chamfer width",
        "Thread length",
        "Washer outer diameter Ø",
        "Washer thickness",
        "Nut width across flats",
    ];
    let fields: serde_json::Map<String, Value> = titles
        .iter()
        .enumerate()
        .map(|(i, title)| (format!("f{i}"), json!({"type":"number","title":title,"unit":"mm","minimum":0,"default":1 + i})))
        .collect();
    Value::Object(fields)
}

/// The design's rules Standard, Tight (countersunk) and Loose, Standard active.
fn three_rules(h: &mut Harness) {
    for (name, values) in [
        ("Standard", json!({})),
        ("Tight", json!({"clearance": "0.1 mm", "countersink": true, "countersink_angle": "82 deg"})),
        ("Loose", json!({"clearance": "0.4 mm"})),
    ] {
        h.app.run(COMMAND, json!({"plugin": "fasteners", "type": "fasteners", "name": name, "values": values})).unwrap();
    }
    h.app.run(COMMAND, json!({"plugin": "fasteners", "type": "fasteners", "name": "Standard", "active": true})).unwrap();
}

/// A `fasten` feature named `name`, picking the rule `rule` (empty: the active one).
fn fasten(h: &mut Harness, name: &str, rule: &str) -> u64 {
    let params = if rule.is_empty() { json!({}) } else { json!({"rule": rule}) };
    let made = h.app.run("plugin.feature", json!({"plugin": "fasteners", "entry": "fasten", "params": params, "name": name})).unwrap();
    made["feature"].as_u64().unwrap()
}

fn form(h: &mut Harness) -> &mut PluginRules {
    match h.app.dialog.as_mut().map(|d| &mut d.kind) {
        Some(Kind::PluginRules(k)) => &mut **k,
        other => panic!("the rules table is open: {other:?}"),
    }
}

/// Open the table, marking the rule `rule`.
fn manage(h: &mut Harness, rule: Option<&str>) {
    open(&mut h.app, "fasteners", "fasteners", rule);
    h.frames(4);
}

fn row(h: &mut Harness, name: &str) -> usize {
    form(h).rows.iter().position(|r| r.name == name).unwrap_or_else(|| panic!("no row {name}"))
}

fn names(h: &mut Harness) -> Vec<String> {
    form(h).rows.iter().map(|r| r.name.clone()).collect()
}

/// Type `value` into the cell of rule `rule`'s field `key`: a number's expression, a choice's
/// value or a check box's `true`/`false`.
fn set(h: &mut Harness, rule: &str, key: &str, value: &str) {
    let at = row(h, rule);
    let (field, input) = form(h).rows[at].fields.iter_mut().find(|(field, _)| field.key == key).unwrap_or_else(|| panic!("no field {key}"));
    match (&field.kind, input) {
        (_, Input::Typed(text)) => *text = value.to_owned(),
        (SchemaKind::Boolean, Input::Boolean(on)) => *on = value == "true",
        (SchemaKind::Choice { values, .. }, Input::Choice(chosen)) => *chosen = values.iter().position(|v| v == value),
        other => panic!("{key}: {other:?}"),
    }
    h.frames(2);
}

/// Whether the cell of rule `rule`'s field `key` can be edited in its row.
fn live(h: &mut Harness, rule: &str, key: &str) -> bool {
    let at = row(h, rule);
    let (field, _) = form(h).rows[at].fields.iter().find(|(field, _)| field.key == key).unwrap();
    field.visible && field.enabled
}

fn click(h: &mut Harness, handle: &str) {
    assert!(crate::scenario::handle_at(handle).is_some(), "{handle} is drawn");
    h.step(&json!({"click": {"handle": handle}})).unwrap();
    h.frames(3);
}

/// How far the design's ids moved while `act` ran: each feature that ran again moves them.
fn moved(h: &mut Harness, act: impl FnOnce(&mut Harness)) -> u64 {
    let before = h.app.session.doc.next_id;
    act(h);
    h.app.session.doc.next_id - before
}

fn ok(h: &mut Harness) {
    let shown = form(h).clone();
    let sent = commands(&h.app, &shown);
    let buttons = h.widgets("OK");
    h.step(&json!({"widget": "OK"})).unwrap();
    h.frames(4);
    let error = h.app.dialog.as_ref().and_then(|d| d.error.clone());
    assert!(h.app.dialog.is_none(), "OK closes the table: OK at {buttons:?}, commands {sent:?}, error {error:?}");
}

/// One undo takes the whole OK back, rules and features both, and redo makes it again.
fn undoes(h: &mut Harness, before: &Arc<solidcraft_engine::doc::Document>) {
    let after = h.app.session.doc.clone();
    h.app.run("edit.undo", json!({})).unwrap();
    assert_eq!(h.app.session.doc.plugin_rules, before.plugin_rules, "one undo step");
    assert_eq!(h.app.session.doc.features, before.features);
    h.app.run("edit.redo", json!({})).unwrap();
    assert_eq!(h.app.session.doc.plugin_rules, after.plugin_rules);
    assert_eq!(h.app.session.doc.features, after.features);
}

fn rules_now(h: &Harness) -> Vec<String> {
    h.app.session.doc.rule_set("fasteners", "fasteners").map(|set| set.rules.iter().map(|r| r.name.clone()).collect()).unwrap_or_default()
}

fn value(h: &Harness, rule: &str, key: &str) -> Option<Value> {
    h.app.session.doc.rule_set("fasteners", "fasteners")?.rule(Some(rule))?.values.get(key).cloned()
}

/// A row per rule, a column per schema field in the plugin dialog's order headed by its title and unit; the
/// countersink angle is greyed out in the rows that have no countersink, and the active rule is
/// marked.
#[test]
fn the_rules_table_has_a_row_per_rule_and_a_column_per_field() {
    let mut h = Harness::new();
    h.app.home.open = false;
    fasteners(&mut h);
    three_rules(&mut h);
    manage(&mut h, None);
    assert_eq!(form(&mut h).title, "Fasteners");
    assert_eq!(names(&mut h), ["Standard", "Tight", "Loose"]);
    // The order the plugin's dialog shows a rule's fields in: required first, then by key.
    assert_eq!(form(&mut h).columns, ["clearance", "countersink", "countersink_angle", "head_gap"]);
    for heading in ["Active", "Name", "Clearance (mm)", "Head gap (mm)", "Countersink", "Countersink angle (°)"] {
        assert!(crate::scenario::rect_of(&format!("dialog:column:plugin_rules_table:{heading}")).is_some(), "{heading} heads a column");
    }
    for (index, rule) in ["Standard", "Tight", "Loose"].into_iter().enumerate() {
        assert!(crate::scenario::handle_at(&format!("plugin_rules:cell:{index}:clearance")).is_some(), "{rule}'s clearance cell");
    }
    let at = row(&mut h, "Tight");
    assert_eq!(form(&mut h).rows[at].fields.iter().find(|(f, _)| f.key == "clearance").unwrap().1, Input::Typed("0.1 mm".into()));
    assert!(live(&mut h, "Tight", "countersink_angle"), "Tight is countersunk");
    assert!(!live(&mut h, "Standard", "countersink_angle"), "greyed out where there is no countersink");
    assert!(!live(&mut h, "Loose", "countersink_angle"));
    assert!(live(&mut h, "Standard", "clearance"));

    // Ticking the countersink makes the angle editable in that row only.
    set(&mut h, "Loose", "countersink", "true");
    assert!(live(&mut h, "Loose", "countersink_angle"));
    assert!(!live(&mut h, "Standard", "countersink_angle"));

    // The active rule is marked; clicking another row's mark moves it there.
    assert_eq!(form(&mut h).active, Some(0));
    click(&mut h, "plugin_rules:active:2");
    assert_eq!(form(&mut h).active, Some(2), "Loose is marked active");
    ok(&mut h);
    assert_eq!(h.app.session.doc.rule_set("fasteners", "fasteners").unwrap().active_name(), Some("Loose"));
    assert_eq!(value(&h, "Loose", "countersink"), Some(json!(true)));
}

/// New rule, Copy, a rename, an edited cell and a deletion wait for OK, which makes them all as
/// one undo step, with the re-run of the feature that uses an edited rule.
#[test]
fn new_copy_rename_edit_and_delete_are_one_undo_step() {
    let mut h = Harness::new();
    h.app.home.open = false;
    fasteners(&mut h);
    three_rules(&mut h);
    let a = fasten(&mut h, "Fastener A", "");
    manage(&mut h, None);
    let before = h.app.session.doc.clone();

    click(&mut h, "plugin_rules:new");
    assert_eq!(names(&mut h), ["Standard", "Tight", "Loose", "Fasteners 4"]);
    assert_eq!(form(&mut h).selected, Some(3), "the new rule's row is marked");
    let new = form(&mut h).rows[3].fields.iter().find(|(f, _)| f.key == "clearance").unwrap().1.clone();
    assert_eq!(new, Input::Typed("0.2 mm".into()), "a new rule starts from the plugin's default rule");

    click(&mut h, "plugin_rules:copy:1");
    assert_eq!(names(&mut h), ["Standard", "Tight", "Tight copy", "Loose", "Fasteners 4"]);
    assert!(live(&mut h, "Tight copy", "countersink_angle"), "a copy has its rule's values");

    form(&mut h).rows[0].name = "Normal".into();
    set(&mut h, "Normal", "clearance", "0.25 mm");
    click(&mut h, "plugin_rules:delete:3");
    assert_eq!(names(&mut h), ["Normal", "Tight", "Tight copy", "Fasteners 4"]);
    assert_eq!(form(&mut h).deleted, ["Loose"]);
    assert_eq!(rules_now(&h), ["Standard", "Tight", "Loose"], "nothing changes before OK");

    let reran = moved(&mut h, ok);
    assert!(reran > 0, "Fastener A, which uses the active rule, ran again");
    assert_eq!(rules_now(&h), ["Normal", "Tight", "Tight copy", "Fasteners 4"]);
    assert_eq!(value(&h, "Normal", "clearance"), Some(json!("0.25 mm")));
    assert_eq!(value(&h, "Tight copy", "countersink_angle"), Some(json!("82 deg")));
    assert_eq!(h.app.session.doc.rule_set("fasteners", "fasteners").unwrap().active_name(), Some("Normal"), "the renamed rule stays active");
    assert_eq!(h.app.session.doc.plugin_run(a).unwrap().error, None);
    undoes(&mut h, &before);
}

/// Cancel drops every edit.
#[test]
fn cancel_discards_the_tables_edits() {
    let mut h = Harness::new();
    h.app.home.open = false;
    fasteners(&mut h);
    three_rules(&mut h);
    manage(&mut h, None);
    let before = h.app.session.doc.clone();
    click(&mut h, "plugin_rules:new");
    set(&mut h, "Tight", "clearance", "0.3 mm");
    click(&mut h, "plugin_rules:delete:2");
    click(&mut h, "plugin_rules:active:1");
    h.step(&json!({"widget": "Cancel"})).unwrap();
    h.frames(4);
    assert!(h.app.dialog.is_none());
    assert_eq!(h.app.session.doc.plugin_rules, before.plugin_rules);
    assert_eq!(h.app.session.doc.features, before.features);
}

/// An expression that doesn't work out, a value out of the schema's range and a name another row
/// has are refused in their cells, and OK has nothing to run while one is.
#[test]
fn an_invalid_cell_says_why_and_keeps_ok_from_running() {
    let mut h = Harness::new();
    h.app.home.open = false;
    fasteners(&mut h);
    three_rules(&mut h);
    manage(&mut h, None);
    let doc = h.app.session.doc.clone();
    let problem = |h: &mut Harness, rule: &str, key: &str| {
        let at = row(h, rule);
        let (field, input) = form(h).rows[at].fields.iter().find(|(f, _)| f.key == key).unwrap().clone();
        cell_problem(&doc, &field, &input)
    };
    set(&mut h, "Standard", "clearance", "-1 mm");
    assert!(problem(&mut h, "Standard", "clearance").is_some_and(|why| why.contains('0')), "below the minimum");
    set(&mut h, "Standard", "clearance", "0.2 mm +");
    assert!(problem(&mut h, "Standard", "clearance").is_some(), "not an expression");
    set(&mut h, "Tight", "countersink_angle", "130 deg");
    assert!(problem(&mut h, "Tight", "countersink_angle").is_some_and(|why| why.contains("120")), "above the maximum");
    // Out of range where it is hidden is not a problem: the row doesn't send it.
    set(&mut h, "Loose", "countersink_angle", "130 deg");
    assert_eq!(problem(&mut h, "Loose", "countersink_angle"), None);
    let shown = form(&mut h).clone();
    assert!(commands(&h.app, &shown).is_err(), "OK is off");

    set(&mut h, "Standard", "clearance", "0.2 mm");
    set(&mut h, "Tight", "countersink_angle", "82 deg");
    let shown = form(&mut h).clone();
    assert!(commands(&h.app, &shown).is_ok());
    form(&mut h).rows[2].name = "Tight".into();
    h.frames(2);
    assert!(name_problem(form(&mut h), 2).is_some_and(|why| why.contains("Tight")), "two rules named Tight");
    let shown = form(&mut h).clone();
    assert!(commands(&h.app, &shown).is_err());
    assert_eq!(h.app.session.doc.plugin_rules, doc.plugin_rules);
}

/// The table makes, edits, activates and deletes rules through `plugin.manage_rule`: the features
/// that use a rule run again with each change, only those, and a rule a feature names can't be
/// deleted, with what the command says of it.
#[test]
fn the_features_that_use_a_rule_follow_it_and_a_rule_in_use_is_not_deleted() {
    let mut h = Harness::new();
    h.app.home.open = false;
    fasteners(&mut h);
    let a = fasten(&mut h, "Fastener A", "");
    let b = fasten(&mut h, "Fastener B", "");

    // The design has no rule yet: the table lists the plugin's default rule, its values filled in.
    manage(&mut h, None);
    assert_eq!(names(&mut h), ["Standard"]);
    let shown = form(&mut h).clone();
    assert!(commands(&h.app, &shown).unwrap().is_empty(), "nothing to do");

    // 1. A new rule made active: both features, which pick the active rule, run again; the
    // default rule the table listed stays a rule of the design.
    click(&mut h, "plugin_rules:new");
    form(&mut h).rows[1].name = "Snug".into();
    set(&mut h, "Snug", "clearance", "0.05 mm");
    click(&mut h, "plugin_rules:active:1");
    let before = h.app.session.doc.clone();
    let both = moved(&mut h, ok);
    assert!(both > 0, "the features ran again");
    assert_eq!(rules_now(&h), ["Standard", "Snug"]);
    assert_eq!(h.app.session.doc.rule_set("fasteners", "fasteners").unwrap().active_name(), Some("Snug"));
    for id in [a, b] {
        assert_eq!(h.app.session.doc.plugin_run(id).unwrap().error, None);
    }
    undoes(&mut h, &before);

    // 2. A rule only Fastener A names: editing it runs only Fastener A again.
    h.app.run(COMMAND, json!({"plugin": "fasteners", "type": "fasteners", "name": "Press", "values": {"clearance": "0.01 mm"}})).unwrap();
    let one = moved(&mut h, |h| {
        h.app.run("plugin.feature", json!({"plugin": "fasteners", "entry": "fasten", "params": {"rule": "Press"}, "replace": a})).unwrap();
    });
    assert!(one > 0 && one < both, "one feature is less than two: {one} of {both}");
    manage(&mut h, None);
    set(&mut h, "Press", "head_gap", "0.6 mm");
    assert_eq!(moved(&mut h, ok), one, "only Fastener A ran again");
    let parameter = h.app.session.doc.param_values().0.get("fasteners_fasteners_clearance").map(|v| v.v);
    assert!(parameter.is_some_and(|v| (v - 0.05).abs() < 1e-9), "the active rule's numbers are parameters: {parameter:?}");

    // 3. Deleting Press, which Fastener A names, is refused with what the command says. (A
    // feature naming the plugin's default rule would take the plugin's values without it.)
    manage(&mut h, None);
    let at = row(&mut h, "Press");
    click(&mut h, &format!("plugin_rules:delete:{at}"));
    assert_eq!(names(&mut h), ["Standard", "Snug", "Press"], "the row stays");
    assert!(form(&mut h).deleted.is_empty());
    let notes = form(&mut h).notes.clone();
    assert!(notes.iter().any(|n| n.contains("Fastener A") && n.contains("Press")), "{notes:?}");
    // Snug, which only the active rule's users follow, can go: they take Standard then.
    let at = row(&mut h, "Snug");
    click(&mut h, &format!("plugin_rules:delete:{at}"));
    assert_eq!(names(&mut h), ["Standard", "Press"]);
    assert_eq!(form(&mut h).active, Some(0), "the active mark moves to a rule that stays");
    ok(&mut h);
    assert_eq!(rules_now(&h), ["Standard", "Press"]);
    assert_eq!(h.app.session.doc.plugin_run(b).unwrap().error, None);
}

/// A plugin without ribbon groups ends its Plugins-menu section with "Manage Fasteners…", which
/// opens the table; the plugin's default rule, listed while the design keeps none, can't be
/// deleted.
#[test]
fn a_plugins_menu_section_ends_with_its_rule_types_manager() {
    let mut h = Harness::new();
    h.app.home.open = false;
    fasteners(&mut h);
    let rows = crate::plugin_menu::rows(&h.app);
    let section = rows.iter().find(|row| row.id == "plugin:0").expect("the plugin's submenu");
    // The fixture's manifest is written with its keys sorted: its rule types come in that order.
    let managers: Vec<_> = section.children.iter().rev().take(3).rev().map(|i| (i.id.as_str(), i.label.as_str())).collect();
    assert_eq!(
        managers,
        [
            ("plugin_rules:0:bolts", "Manage Bolts…"),
            ("plugin_rules:0:fasteners", "Manage Fasteners…"),
            ("plugin_rules:0:tolerances", "Manage Tolerances…")
        ]
    );
    crate::plugin_menu::choose(&mut h.app, "plugin_rules:0:fasteners");
    h.frames(4);
    assert_eq!(form(&mut h).kind, "fasteners");
    click(&mut h, "plugin_rules:delete:0");
    assert_eq!(names(&mut h), ["Standard"]);
    assert!(!form(&mut h).notes.is_empty(), "the default rule is not the design's to delete");
}

/// "Edit rules…" at the bottom of a rule picker opens the table marked on the rule the picker
/// shows; closed again, the picker lists the rules as they are then.
#[test]
fn a_rule_pickers_edit_rules_opens_the_table_on_its_rule() {
    let mut h = Harness::new();
    h.app.home.open = false;
    fasteners(&mut h);
    three_rules(&mut h);
    let a = fasten(&mut h, "Fastener A", "Loose");
    crate::plugin_menu::edit_plugin_feature(&mut h.app, a).unwrap();
    h.app.plugin_menu.dialogs.last_mut().unwrap().preview = false;
    h.frames(4);
    h.step(&json!({"widget": "Loose"})).unwrap();
    h.frames(2);
    h.step(&json!({"widget": "Edit rules…"})).unwrap();
    h.frames(4);
    assert_eq!(form(&mut h).selected, Some(2), "the table marks Loose");
    assert!(crate::scenario::handle_at("plugin_rules:name:2").is_some(), "Loose's row is drawn");
    let picked = h.app.plugin_menu.dialog().unwrap().fields.as_ref().unwrap()[0].1.clone();
    assert_eq!(picked, Input::Text("Loose".into()), "the picker keeps its rule");
    click(&mut h, "plugin_rules:new");
    let at = form(&mut h).rows.len() - 1;
    form(&mut h).rows[at].name = "Press".into();
    ok(&mut h);
    h.step(&json!({"widget": "Loose"})).unwrap();
    h.frames(2);
    assert!(h.widget("Press").is_some(), "the picker lists the new rule");
}

/// With more field columns than the card shows, the fields scroll between the fixed Active and
/// Name columns and the fixed row actions: no field cell shows under the actions. A wider card
/// widens the field columns.
#[test]
fn the_field_columns_scroll_beside_the_actions_and_share_a_wider_card() {
    let mut h = Harness::new();
    h.app.home.open = false;
    fasteners(&mut h);
    let card = |h: &mut Harness, width: f32| {
        h.ctx.data_mut(|data| data.insert_persisted(egui::Id::unique(SIZE.width), width));
        h.frames(4);
    };
    let field_width = |key: &str| crate::scenario::rect_of(&format!("plugin_rules:shown:0:{key}")).map_or(0.0, |r| r.width());
    let heading = |title: &str| crate::scenario::rect_of(&format!("dialog:column:plugin_rules_table:{title} (mm)")).map(|r| r.width());
    open(&mut h.app, "fasteners", "bolts", None);
    h.frames(4);
    assert_eq!(form(&mut h).columns.len(), 8);
    for width in [700.0, 1000.0, 1400.0] {
        card(&mut h, width);
        let content = crate::scenario::count_of("dialog:table:plugin_rules_table:content_width").unwrap_or_default();
        let actions = crate::scenario::rect_of("plugin_rules:actions:0").expect("the row actions are drawn");
        for key in form(&mut h).columns.clone() {
            let Some(shown) = crate::scenario::rect_of(&format!("plugin_rules:shown:0:{key}")) else { continue };
            let under = shown.intersect(actions);
            assert!(
                under.width() <= 0.5 || under.height() <= 0.5,
                "at {width}: {key} shows {shown:?} under the actions {actions:?} (content {content})"
            );
        }
    }
    card(&mut h, 700.0);
    let narrow = (heading("Shank diameter Ø"), field_width("f0"));
    card(&mut h, 1400.0);
    let wide = (heading("Shank diameter Ø"), field_width("f0"));
    assert!(wide.0.zip(narrow.0).is_some_and(|(w, n)| w > n + 1.0), "a wider card widens the field columns: {narrow:?} at 700, {wide:?} at 1400");
    let name = |h: &mut Harness| crate::scenario::rect_of("dialog:column:plugin_rules_table:Name").map(|r| r.width());
    let wide_name = name(&mut h);
    card(&mut h, 700.0);
    assert_eq!(name(&mut h), wide_name, "the name column keeps its width");
}

/// A rule type whose schema opts in to its declared order shows its columns in that order;
/// without the opt-in, the plugin dialog's usual order.
#[test]
fn the_columns_follow_a_rule_types_declared_order_when_it_opts_in() {
    let mut h = Harness::new();
    h.app.home.open = false;
    fasteners(&mut h);
    let washers = |declared: bool| {
        let mut schema = json!({"type":"object","properties":{
            "zeta":{"type":"number","default":1},"alpha":{"type":"boolean","default":false},"mid":{"type":"number","default":2}}});
        if declared {
            schema["x-solidcraft-field-order"] = json!("declared");
        }
        // What the manifest loader records of `{"zeta", "alpha", "mid"}` as written.
        serde_json::from_value::<craft_plugin::rules::RuleType>(json!({"title":"Washers","schema":schema,
            "schema_property_order":{"":["zeta","alpha","mid"]},"default_rule":{"name":"Plain"}}))
        .unwrap()
    };
    for (declared, columns) in [(true, ["zeta", "alpha", "mid"]), (false, ["alpha", "mid", "zeta"])] {
        let plugin = h.app.plugin_menu.listed.iter_mut().find(|p| p.id == "fasteners").unwrap();
        plugin.rules.insert("washers".into(), washers(declared));
        open(&mut h.app, "fasteners", "washers", None);
        assert_eq!(form(&mut h).columns, columns, "declared: {declared}");
        crate::dialogs::cancel(&mut h.app);
    }
}

/// The Name column fits a copied rule's longer name.
#[test]
fn the_name_column_fits_the_longest_name() {
    let mut h = Harness::new();
    h.app.home.open = false;
    fasteners(&mut h);
    three_rules(&mut h);
    manage(&mut h, None);
    let name = || crate::scenario::rect_of("dialog:column:plugin_rules_table:Name").map_or(0.0, |r| r.width());
    let before = name();
    click(&mut h, "plugin_rules:copy:0");
    assert_eq!(names(&mut h)[1], "Standard copy");
    form(&mut h).rows[1].name = "Standard copy for the long bolts".into();
    h.frames(3);
    let after = name();
    let shown = crate::scenario::handle_at("plugin_rules:name:1").is_some();
    assert!(shown && after > before + 20.0, "the column widens for the longer name: {before} then {after}");
}

/// A bare number typed into a cell shows its unit once the cell is left, as loaded values do.
#[test]
fn a_typed_number_shows_its_unit_when_the_cell_is_left() {
    let mut h = Harness::new();
    h.app.home.open = false;
    fasteners(&mut h);
    three_rules(&mut h);
    manage(&mut h, None);
    set(&mut h, "Standard", "clearance", "");
    click(&mut h, "plugin_rules:cell:0:clearance");
    h.step(&json!({"text": "0.04"})).unwrap();
    h.frames(2);
    assert_eq!(cell_text(&mut h, "Standard", "clearance"), "0.04", "bare while it is typed");
    click(&mut h, "plugin_rules:name:2");
    assert_eq!(cell_text(&mut h, "Standard", "clearance"), "0.04 mm");
    ok(&mut h);
    assert_eq!(value(&h, "Standard", "clearance"), Some(json!("0.04 mm")));
}

fn cell_text(h: &mut Harness, rule: &str, key: &str) -> String {
    let at = row(h, rule);
    match form(h).rows[at].fields.iter().find(|(f, _)| f.key == key).map(|(_, input)| input.clone()) {
        Some(Input::Typed(text)) => text,
        other => panic!("{key}: {other:?}"),
    }
}

/// A list field has a column whose cell says how many items the rule holds and opens the plugin
/// dialogs' list editor; an edited band is saved by OK.
#[test]
fn a_list_field_is_edited_in_the_list_editor_and_saved_by_ok() {
    let mut h = Harness::new();
    h.app.home.open = false;
    fasteners(&mut h);
    open(&mut h.app, "fasteners", "tolerances", None);
    h.frames(4);
    assert_eq!(form(&mut h).columns, ["bands"]);
    assert!(crate::scenario::rect_of("dialog:column:plugin_rules_table:Size bands").is_some(), "the list heads a column");
    assert!(h.widget("3 items").is_some(), "the cell counts the bands");
    click(&mut h, "plugin_rules:cell:0:bands");
    assert!(form(&mut h).list_open.is_some());
    click(&mut h, "plugin_dialog:list:bands:add");
    let bands = |h: &mut Harness| match form(h).rows[0].fields.iter_mut().find(|(f, _)| f.key == "bands") {
        Some((_, Input::List(items))) => items.clone(),
        other => panic!("bands: {other:?}"),
    };
    assert_eq!(bands(&mut h).len(), 4, "Add makes a band");
    // The first band's tolerance, edited in its box.
    if let Some((_, Input::List(items))) = form(&mut h).rows[0].fields.iter_mut().find(|(f, _)| f.key == "bands") {
        let (_, input) = items[0].fields.iter_mut().find(|(f, _)| f.key == "value").unwrap();
        *input = match input {
            Input::Number(_) => Input::Number(0.15),
            Input::Typed(_) => Input::Typed("0.15".into()),
            other => panic!("value: {other:?}"),
        };
    }
    click(&mut h, "plugin_rules:list_done");
    assert!(form(&mut h).list_open.is_none(), "Done closes the list editor");
    assert!(h.widget("4 items").is_some());
    ok(&mut h);
    let saved = h.app.session.doc.rule_set("fasteners", "tolerances").and_then(|set| set.rule(Some("ISO"))?.values.get("bands").cloned());
    let saved = saved.expect("the rule holds its bands");
    let saved = saved.as_array().expect("a list");
    assert_eq!(saved.len(), 4);
    let first = &saved[0]["value"];
    assert!(first.as_f64().or_else(|| first.as_str().and_then(|s| s.split_whitespace().next()?.parse().ok())) == Some(0.15), "{saved:?}");
}
