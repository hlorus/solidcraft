//! Manage <rule type>: the rules manager of a plugin's rule type (`runtime.rules`). It is the
//! built-in rules UI, as Sheet Metal Rules has it ([`crate::rule_editor`]), pointed at the rule
//! type's schema: pick a rule or "New rule…", its name, its fields drawn as the plugin's dialogs
//! draw them (a number as an expression of the design's parameters, in its unit), Active rule and
//! Delete rule. OK runs `plugin.manage_rule`, so undo and the re-run of the features that use the
//! rule are those of a script's call.
//!
//! It opens from a "Manage <title>…" row of the plugin's menus, and from "Edit rules…" in a rule
//! picker's dropdown, on the rule the picker shows.

use serde_json::{Map, Value, json};
use solidcraft_engine::doc::plugin_rules::PluginRule;

use crate::SolveApp;
use crate::dialogs::tool_body::{ToolBody, render};
use crate::dialogs::{Dialog, Kind};
use crate::plugin_menu::{Field as SchemaField, Input, Kind as SchemaKind, Listed, Problem};
use crate::tool_form::{Content, Field};

/// The command the manager runs.
pub const COMMAND: &str = "plugin.manage_rule";

/// The manager of one rule type of one plugin.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginRules {
    pub plugin: String,
    /// The rule type's key in `runtime.rules`.
    pub kind: String,
    /// The rule type's title, as the plugin gives it.
    pub title: String,
    /// The rule shown: an index into [`rules`], past the end for a new one.
    pub pick: usize,
    pub name: String,
    /// The rule type's schema as the plugin's dialog has it; a number field's input is its
    /// expression ([`Input::Typed`]). Empty when the dialog cannot draw the schema.
    pub(crate) fields: Vec<(SchemaField, Input)>,
    pub active: bool,
    pub loaded: Option<usize>,
    /// What the last Delete rule said: its refusal, or the features that could not run again.
    pub notes: Vec<String>,
}

/// Open the manager of `plugin`'s rule type `kind` on the rule named `rule` (none: the active one).
pub fn open(app: &mut SolveApp, plugin: &str, kind: &str, rule: Option<&str>) {
    let Some(rule_type) = rule_type(app, plugin, kind) else { return };
    let title = rule_type.title.clone();
    let listed = rules(app, plugin, kind);
    let set = app.session.doc.rule_set(plugin, kind);
    let name = rule.filter(|n| !n.is_empty()).or_else(|| set.and_then(|s| s.active_name()));
    let pick = name.and_then(|n| listed.iter().position(|r| r.name == n)).unwrap_or(0);
    let form = PluginRules {
        plugin: plugin.to_owned(),
        kind: kind.to_owned(),
        title,
        pick,
        name: String::new(),
        fields: Vec::new(),
        active: false,
        loaded: None,
        notes: Vec::new(),
    };
    // A plugin dialog picking into the view keeps its picks; any other dialog makes way.
    if let Some(d) = app.dialog.as_ref()
        && !matches!(d.kind, Kind::PluginPick { .. })
    {
        crate::dialogs::cancel(app);
    }
    if let Some(d) = app.dialog.take() {
        crate::plugin_menu::keep_picks(app, &d);
    }
    app.dialog = Some(Dialog::new(Kind::PluginRules(Box::new(form)), Vec::new()));
}

/// The listed plugin `id`.
fn listed<'a>(app: &'a SolveApp, id: &str) -> Option<&'a Listed> {
    app.plugin_menu.listed.iter().find(|p| p.id == id)
}

fn rule_type<'a>(app: &'a SolveApp, plugin: &str, kind: &str) -> Option<&'a craft_plugin::rules::RuleType> {
    listed(app, plugin)?.rules.get(kind)
}

/// The rules the manager lists: the design's, else the plugin's default rule, as `plugin.rules`
/// lists them.
fn rules(app: &SolveApp, plugin: &str, kind: &str) -> Vec<PluginRule> {
    match app.session.doc.rule_set(plugin, kind).filter(|set| !set.rules.is_empty()) {
        Some(set) => set.rules.clone(),
        None => rule_type(app, plugin, kind)
            .map(|t| vec![PluginRule { name: t.default_rule.name.clone(), values: t.default_rule.values.clone() }])
            .unwrap_or_default(),
    }
}

/// Whether the design keeps rules of the type, so the one shown can be deleted.
fn kept(app: &SolveApp, k: &PluginRules) -> bool {
    app.session.doc.rule_set(&k.plugin, &k.kind).is_some_and(|set| !set.rules.is_empty())
}

/// The fields of the rule type, filled from `values` over the schema's defaults.
fn load(app: &SolveApp, schema: &Value, values: &Map<String, Value>) -> Vec<(SchemaField, Input)> {
    let Some(mut fields) = crate::plugin_menu::form(schema) else { return Vec::new() };
    for (field, input) in &mut fields {
        let value = values.get(&field.key).or_else(|| schema.pointer(&format!("/properties/{}/default", field.key)));
        if let SchemaKind::Number { unit, .. } = &field.kind {
            let text = match value {
                Some(Value::String(e)) => e.clone(),
                Some(Value::Number(n)) => n.to_string(),
                _ => String::new(),
            };
            let length = unit.as_deref().is_some_and(|u| u.trim() == "mm");
            *input = Input::Typed(if length && !text.is_empty() { crate::length_input::stored(&app.session.doc, &text) } else { text });
        } else if let Some(stored) = value.and_then(|v| crate::plugin_menu::stored_input(field, v)) {
            *input = stored;
        }
    }
    crate::plugin_menu::refresh_conditions(&mut fields);
    fields
}

/// The hint of a number field: the unit its expression is read in.
fn unit_hint(app: &SolveApp, field: &SchemaField) -> String {
    match &field.kind {
        SchemaKind::Number { unit: Some(unit), .. } if unit.trim() == "mm" => crate::length_input::unit(&app.session.doc).to_owned(),
        SchemaKind::Number { unit: Some(unit), .. } => unit.trim().to_owned(),
        _ => String::new(),
    }
}

/// The rule's fields, with the plugin dialog's sections: a heading, a divider, or a section that
/// folds the fields under it down to the next heading of its level.
fn field_rows(app: &SolveApp, host: &mut impl ToolBody, plugin: &Listed, fields: &mut [(SchemaField, Input)]) -> bool {
    let mut enter = false;
    let mut folded: Option<u64> = None;
    for (field, input) in fields.iter_mut() {
        let level = if field.layout.collapsible { field.layout.section_level } else { 1 };
        if field.layout.section.is_some() && folded.is_none_or(|f| level <= f) {
            folded = None;
        }
        if let Some(title) = field.layout.section.as_deref()
            && folded.is_none()
            && field.visible
        {
            let key = format!("plugin_rules:section:{}", field.key);
            if title.is_empty() {
                render(host, [Field::content(&key, Content::Divider)]);
            } else if field.layout.collapsible {
                if !host.expanded(&key, title, !field.layout.section_folded) {
                    folded = Some(level);
                }
            } else {
                render(host, [Field::content(&key, Content::Heading(title))]);
            }
        }
        if folded.is_some() || !field.visible {
            continue;
        }
        if let (SchemaKind::Number { .. }, Input::Typed(text)) = (&field.kind, &mut *input) {
            let hint = unit_hint(app, field);
            let (id, target) = (format!("plugin_field_{}", field.key), format!("plugin_rules:field:{}", field.key));
            let row = Field::expr(&id, &field.label, text, &hint).target(&target);
            enter |= render(host, [if let Some(tip) = &field.tip { row.with_help(tip) } else { row }]);
        } else {
            let (_, edited) = crate::plugin_menu::form_fields::describe_field(app, host, plugin, field, input, Vec::new());
            field.edited |= edited;
        }
    }
    crate::plugin_menu::refresh_conditions(fields);
    enter
}

/// The manager's rows; true when Enter was pressed in a value.
pub fn rows(app: &mut SolveApp, host: &mut impl ToolBody, k: &mut PluginRules) -> bool {
    let mut enter = false;
    let Some(rule_type) = rule_type(app, &k.plugin, &k.kind).cloned() else {
        render(host, [Field::content("plugin_rules:gone", Content::Error(tr!(app, "ui.plugin_rules_gone")))]);
        return false;
    };
    let rules = rules(app, &k.plugin, &k.kind);
    let PluginRules { plugin, kind, pick, name, fields, active, loaded, .. } = &mut *k;
    crate::rule_editor::rule_editor! {
        host, "plugin_rules", rules, pick, name, active, loaded;
        new_name: format!("{} {}", rule_type.title.trim(), rules.len() + 1),
        load: {
            // A new rule starts from the plugin's default rule, as `plugin.manage_rule` makes it.
            let values = rules.get(*pick).map_or(&rule_type.default_rule.values, |r| &r.values);
            *fields = load(app, &rule_type.schema, values);
            let shown = rules.get(*pick).map(|r| r.name.as_str());
            let set = app.session.doc.rule_set(plugin.as_str(), kind.as_str());
            let current = set.and_then(|s| s.active_name()).unwrap_or(rule_type.default_rule.name.as_str());
            *active = *pick >= rules.len() || shown == Some(current);
        },
        fields: {
            if let Some(listed) = listed(app, plugin.as_str()) {
                enter |= field_rows(app, host, listed, fields);
            }
        }
    }
    let mut delete = false;
    if k.pick < rules.len() && kept(app, k) {
        render(host, [Field::action("plugin_rules_delete", solidcraft_ui_text::tr_label("Delete rule"), true, &mut delete)]);
    }
    if delete {
        let rule = rules.get(k.pick).map(|r| r.name.clone()).unwrap_or_default();
        // The features that name the rule run again: one that can't keeps its output, and says why.
        k.notes = match app.run(COMMAND, json!({"plugin": k.plugin, "type": k.kind, "name": rule, "delete": true})) {
            Ok(reply) => {
                reply.get("param_warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
            }
            Err(e) => vec![e],
        };
        k.pick = 0;
        k.loaded = None;
    }
    for (i, note) in k.notes.iter().enumerate() {
        render(host, [Field::content(&format!("plugin_rules:note:{i}"), Content::Error(note))]);
    }
    enter
}

/// The values the manager sends: a number's expression as typed, the other fields as the plugin's
/// dialog sends them.
fn values(fields: &[(SchemaField, Input)]) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    for pair in fields {
        let (field, input) = pair;
        if let (SchemaKind::Number { .. }, Input::Typed(text)) = (&field.kind, input) {
            if field.visible && !text.trim().is_empty() {
                out.insert(field.key.clone(), json!(text.trim()));
            }
            continue;
        }
        let sent = crate::plugin_menu::params(std::slice::from_ref(pair)).map_err(|problem| match problem {
            Problem::Missing(label) => tr!("ui.plugin_dialog_missing", field = &label),
            Problem::Invalid(label) => tr!("ui.plugin_dialog_invalid", field = &label),
        })?;
        if let Value::Object(map) = sent {
            out.extend(map);
        }
    }
    Ok(out)
}

/// OK: `plugin.manage_rule` with the rule shown (or the new one), its values and Active rule.
pub fn commands(app: &SolveApp, k: &PluginRules) -> Result<Vec<(String, Value)>, String> {
    let rules = rules(app, &k.plugin, &k.kind);
    let mut p = crate::rule_editor::params(rules.get(k.pick).map(|r| r.name.as_str()), &k.name, k.active, std::iter::empty())?;
    p["plugin"] = json!(k.plugin);
    p["type"] = json!(k.kind);
    p["values"] = Value::Object(values(&k.fields)?);
    Ok(vec![(COMMAND.to_owned(), p)])
}

#[cfg(test)]
#[path = "dialogs_plugin_rules_tests.rs"]
mod tests;
