//! Manage <rule type>: the rules of a plugin's rule type (`runtime.rules`) as a table, as the
//! Configurations card shows configurations. A row per rule: the active mark, its name (edited in
//! place), then a column per field of the rule type's schema, in the plugin dialog's order, each cell edited as
//! the plugin's dialog edits the field (a number as an expression of the design's parameters, in
//! its unit; a choice as a dropdown; a boolean as a check box). A field the schema shows only under
//! a condition is greyed out in the rows where the condition doesn't hold.
//!
//! Edits wait for OK, which runs `plugin.manage_rule` for each rule deleted, changed, renamed, made
//! or copied and for the active rule, as one undo step with the re-runs it causes. Cancel drops
//! them. The card is resized by its edges, as Configurations is, and keeps its own size.
//!
//! It opens from a "Manage <title>…" row of the plugin's menus, and from "Edit rules…" in a rule
//! picker's dropdown, on the row of the rule the picker shows.

use serde_json::{Map, Value, json};
use solidcraft_engine::doc::Document;
use solidcraft_engine::doc::expr::Kind as ValueKind;

use crate::dialogs::{Dialog, Kind};
use crate::plugin_menu::{Field as SchemaField, Input, Kind as SchemaKind, Problem};
use crate::ui_kit::BackingTooltipExt as _;
use crate::{SolveApp, ui_kit};

/// The command the manager runs.
pub const COMMAND: &str = "plugin.manage_rule";

/// Where the card's dragged width and body height are kept, apart from the Configurations card's.
pub(crate) const SIZE: crate::card_resize::CardSize =
    crate::card_resize::CardSize { width: "sc_plugin_rules_width", height: "sc_plugin_rules_height", handle: "plugin_rules" };

/// The manager of one rule type of one plugin.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginRules {
    pub plugin: String,
    /// The rule type's key in `runtime.rules`.
    pub kind: String,
    /// The rule type's title, as the plugin gives it.
    pub title: String,
    /// The table's field columns: the schema fields a cell can edit, in the plugin dialog's order.
    pub(crate) columns: Vec<String>,
    pub(crate) rows: Vec<Row>,
    /// The row marked active.
    pub active: Option<usize>,
    /// The id of the row that was active when the card opened.
    opened_active: Option<u64>,
    /// The design's rules deleted here, by their names when the card opened.
    pub deleted: Vec<String>,
    /// The row a rule picker opened the card on, or the last one added: marked, and scrolled to
    /// while `reveal` is set.
    pub selected: Option<usize>,
    reveal: bool,
    /// Why the last Delete was refused.
    pub notes: Vec<String>,
    /// The list field whose items are being edited, by its row's id and its key.
    pub(crate) list_open: Option<(u64, String)>,
}

/// One rule as the table shows it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    /// Stays with the row when rows are added or deleted above it.
    id: u64,
    /// Whether the design keeps the rule: otherwise it is the plugin's default rule, listed while
    /// the design keeps none, or a rule made here.
    kept: bool,
    /// The rule's name and values when the card opened; `None` for a rule made here.
    origin: Option<(String, Map<String, Value>)>,
    pub(crate) name: String,
    /// The rule type's schema as the plugin's dialog has it; a number field's input is its
    /// expression ([`Input::Typed`]).
    pub(crate) fields: Vec<(SchemaField, Input)>,
}

fn next_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn rule_type<'a>(app: &'a SolveApp, plugin: &str, kind: &str) -> Option<&'a craft_plugin::rules::RuleType> {
    app.plugin_menu.listed.iter().find(|p| p.id == plugin)?.rules.get(kind)
}

/// Open the manager of `plugin`'s rule type `kind`, marking the row of the rule named `rule`.
pub fn open(app: &mut SolveApp, plugin: &str, kind: &str, rule: Option<&str>) {
    let Some(rule_type) = rule_type(app, plugin, kind).cloned() else { return };
    let doc = &app.session.doc;
    let set = doc.rule_set(plugin, kind).filter(|set| !set.rules.is_empty());
    // The design's rules, else the plugin's default rule, as `plugin.rules` lists them.
    let listed: Vec<(String, &Map<String, Value>)> = match set {
        Some(set) => set.rules.iter().map(|r| (r.name.clone(), &r.values)).collect(),
        None => vec![(rule_type.default_rule.name.clone(), &rule_type.default_rule.values)],
    };
    let rows: Vec<Row> = listed
        .into_iter()
        .map(|(name, values)| {
            let fields = load(doc, &rule_type, values);
            let sent = values_of(doc, &fields).unwrap_or_default();
            Row { id: next_id(), kept: set.is_some(), origin: Some((name.clone(), sent)), name, fields }
        })
        .collect();
    let current = set.and_then(|s| s.active_name()).unwrap_or(rule_type.default_rule.name.as_str());
    let active = rows.iter().position(|r| r.name == current).or((!rows.is_empty()).then_some(0));
    let selected = rule.filter(|n| !n.is_empty()).and_then(|n| rows.iter().position(|r| r.name == n));
    let columns = rows
        .first()
        .map(|r| &r.fields)
        .map_or_else(Vec::new, |fields| fields.iter().filter(|(field, _)| cell_kind(field)).map(|(field, _)| field.key.clone()).collect());
    let form = PluginRules {
        plugin: plugin.to_owned(),
        kind: kind.to_owned(),
        title: rule_type.title.clone(),
        columns,
        opened_active: active.and_then(|i| rows.get(i)).map(|r| r.id),
        rows,
        active,
        deleted: Vec::new(),
        selected,
        reveal: selected.is_some(),
        notes: Vec::new(),
        list_open: None,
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

/// Whether a field has a column: a value a cell edits, not a pick in the view or a list.
fn cell_kind(field: &SchemaField) -> bool {
    matches!(
        field.kind,
        SchemaKind::Number { .. }
            | SchemaKind::Integer { .. }
            | SchemaKind::Boolean
            | SchemaKind::Choice { .. }
            | SchemaKind::Text { .. }
            | SchemaKind::List { .. }
    )
}

/// The fields of the rule type, filled from `values` over the schema's defaults; a number is its
/// expression.
fn load(doc: &Document, rule_type: &craft_plugin::rules::RuleType, values: &Map<String, Value>) -> Vec<(SchemaField, Input)> {
    let schema = &rule_type.schema;
    let Some(mut fields) = crate::plugin_menu::form(schema) else { return Vec::new() };
    crate::plugin_menu::declared_order(schema, &rule_type.schema_property_order, &mut fields);
    for (field, input) in &mut fields {
        let value = values.get(&field.key).or_else(|| schema.pointer(&format!("/properties/{}/default", field.key)));
        if matches!(field.kind, SchemaKind::Number { .. } | SchemaKind::Integer { .. }) {
            let text = match value {
                Some(Value::String(e)) => e.clone(),
                Some(Value::Number(n)) => n.to_string(),
                _ => String::new(),
            };
            // A plain number is shown with its unit, as `plugin.manage_rule` reads it.
            *input = Input::Typed(match value_kind(field) {
                ValueKind::Length if !text.is_empty() => crate::length_input::stored(doc, &text),
                ValueKind::Angle if text.trim().parse::<f64>().is_ok() => format!("{} deg", text.trim()),
                _ => text,
            });
        } else if let Some(stored) = value.and_then(|v| crate::plugin_menu::stored_input(field, v)) {
            *input = stored;
        }
    }
    crate::plugin_menu::refresh_conditions(&mut fields);
    fields
}

fn unit(field: &SchemaField) -> Option<&str> {
    match &field.kind {
        SchemaKind::Number { unit, .. } | SchemaKind::Integer { unit, .. } => unit.as_deref().map(str::trim).filter(|u| !u.is_empty()),
        _ => None,
    }
}

/// What a number field's expression is read as, as `plugin.manage_rule` reads it.
fn value_kind(field: &SchemaField) -> ValueKind {
    match unit(field) {
        Some("mm") => ValueKind::Length,
        Some("deg" | "°") => ValueKind::Angle,
        _ => ValueKind::Unitless,
    }
}

/// The unit a number column is headed with and its cells read bare numbers in: a length in the
/// design's unit.
fn unit_hint(doc: &Document, field: &SchemaField) -> String {
    match value_kind(field) {
        ValueKind::Length => crate::length_input::unit(doc).to_owned(),
        ValueKind::Angle => "°".to_owned(),
        _ => unit(field).unwrap_or_default().to_owned(),
    }
}

/// A number field's value: its expression worked out (a length in mm, an angle in degrees).
fn evaluate(doc: &Document, field: &SchemaField, text: &str) -> Result<f64, String> {
    match value_kind(field) {
        ValueKind::Length => crate::length_input::eval(doc, text, ValueKind::Length),
        ValueKind::Angle => doc.eval(text, ValueKind::Angle).map(f64::to_degrees),
        kind => doc.eval(text, kind),
    }
    .map_err(|e| e.to_string())
}

/// The expression a number cell sends: a bare length is frozen in the design's unit.
fn expression(doc: &Document, field: &SchemaField, text: &str) -> String {
    match value_kind(field) {
        ValueKind::Length => crate::length_input::expression(doc, text, ValueKind::Length),
        _ => text.trim().to_owned(),
    }
}

/// Why a number cell's expression can't be sent: it doesn't work out, or it is outside the
/// schema's limits.
fn number_problem(doc: &Document, field: &SchemaField, text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return field.required.then(|| tr!("ui.plugin_rule_empty").to_owned());
    }
    let v = match evaluate(doc, field, text) {
        Ok(v) => v,
        Err(why) => return Some(why),
    };
    let shown = |n: f64| format!("{n} {}", unit(field).unwrap_or_default());
    let (min, max, exclusive_min, exclusive_max) = match &field.kind {
        SchemaKind::Number { min, max, exclusive_min, exclusive_max, .. } => (*min, *max, *exclusive_min, *exclusive_max),
        SchemaKind::Integer { min, max, .. } => (min.map(|n| n as f64), max.map(|n| n as f64), false, false),
        _ => (None, None, false, false),
    };
    match (min, max) {
        (Some(min), _) if exclusive_min && v <= min => Some(tr!("ui.plugin_rule_above", value = shown(min).trim())),
        (Some(min), _) if v < min => Some(tr!("ui.plugin_rule_at_least", value = shown(min).trim())),
        (_, Some(max)) if exclusive_max && v >= max => Some(tr!("ui.plugin_rule_below", value = shown(max).trim())),
        (_, Some(max)) if v > max => Some(tr!("ui.plugin_rule_at_most", value = shown(max).trim())),
        _ => None,
    }
}

/// Why a cell's value can't be sent; `None` for a cell the row's conditions hide.
fn cell_problem(doc: &Document, field: &SchemaField, input: &Input) -> Option<String> {
    if !field.visible {
        return None;
    }
    if let Input::Typed(text) = input {
        return number_problem(doc, field, text);
    }
    crate::plugin_menu::params(&[(field.clone(), input.clone())]).err().map(|problem| match problem {
        Problem::Missing(label) => tr!("ui.plugin_dialog_missing", field = &label),
        Problem::Invalid(label) => tr!("ui.plugin_dialog_invalid", field = &label),
    })
}

/// The values a row sends: a number's expression, the other fields as the plugin's dialog sends
/// them. Fields its conditions hide keep what the rule has.
fn values_of(doc: &Document, fields: &[(SchemaField, Input)]) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    for pair in fields {
        let (field, input) = pair;
        if let Some(why) = cell_problem(doc, field, input) {
            return Err(format!("{}: {why}", field.label));
        }
        if let Input::Typed(text) = input {
            if field.visible && !text.trim().is_empty() {
                out.insert(field.key.clone(), json!(expression(doc, field, text)));
            }
            continue;
        }
        if let Ok(Value::Object(map)) = crate::plugin_menu::params(std::slice::from_ref(pair)) {
            out.extend(map);
        }
    }
    Ok(out)
}

/// Why row `index`'s name can't be kept: it is empty or too long, or another row has it.
fn name_problem(k: &PluginRules, index: usize) -> Option<String> {
    let name = k.rows.get(index)?.name.trim();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Some(tr!("ui.plugin_rule_name_invalid").to_owned());
    }
    k.rows.iter().enumerate().any(|(i, r)| i != index && r.name.trim() == name).then(|| tr!("ui.plugin_rule_name_taken", name = name))
}

/// `base`, or `base 2`, `base 3`… : the first no row is named.
fn fresh_name(rows: &[Row], base: &str) -> String {
    let base = base.trim();
    std::iter::once(base.to_owned())
        .chain((2..).map(|n| format!("{base} {n}")))
        .find(|name| !rows.iter().any(|r| r.name.trim() == name))
        .unwrap_or_default()
}

/// The features that could not run again if the design's rule `name` were deleted: what
/// `plugin.manage_rule` says of them, asked of a copy of the design.
fn deleting_breaks(app: &SolveApp, k: &PluginRules, name: &str) -> Vec<String> {
    let mut scratch = app.session.scratch();
    match scratch.execute(COMMAND, &json!({"plugin": k.plugin, "type": k.kind, "name": name, "delete": true})) {
        Ok(reply) => warnings(&reply),
        Err(e) => vec![e.to_string()],
    }
}

fn warnings(reply: &Value) -> Vec<String> {
    reply.get("param_warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// What a row's actions asked for this frame.
enum Act {
    Activate(usize),
    Copy(usize),
    Delete(usize),
    Add,
}

/// The table, with its New rule line and why the last Delete was refused.
pub fn table_rows(app: &SolveApp, ui: &mut egui::Ui, k: &mut PluginRules) {
    let Some(rule_type) = rule_type(app, &k.plugin, &k.kind) else {
        ui_kit::text(ui, &tr!("ui.plugin_rules_gone"), ui_kit::Text::Error("plugin_rules_gone"));
        return;
    };
    let doc = &app.session.doc;
    for row in &mut k.rows {
        crate::plugin_menu::refresh_conditions(&mut row.fields);
    }
    let t = solidcraft_theme::Tokens::get();
    let gap = ui.spacing().item_spacing.x;
    // Headings: the active mark, Name, each field's title with its unit, then the row actions.
    let first = k.rows.first().map(|r| r.fields.as_slice()).unwrap_or_default();
    let titles: Vec<String> = k
        .columns
        .iter()
        .map(|key| {
            let Some((field, _)) = first.iter().find(|(f, _)| &f.key == key) else { return key.clone() };
            match unit_hint(doc, field) {
                unit if unit.is_empty() => field.label.clone(),
                unit => format!("{} ({unit})", field.label),
            }
        })
        .collect();
    let mut labels = vec![tr!("ui.plugin_rule_active_column").to_owned(), tr!("ui.plugin_rule_name").to_owned()];
    labels.extend(titles);
    labels.push(solidcraft_ui_text::tr_label("Actions").to_owned());
    let widths_key = egui::Id::new(("sc_plugin_rules_columns", &k.plugin, &k.kind));
    let dragged: Vec<Option<f32>> = ui.ctx().data_mut(|m| m.get_persisted(widths_key)).unwrap_or_default();
    let copy_label = tr!("ui.plugin_rule_copy");
    let last = labels.len() - 1;
    // The row actions' width as drawn last frame: the column keeps that much room, so no field
    // column runs under it.
    let actions_key = egui::Id::new(("sc_plugin_rules_actions", &k.plugin, &k.kind));
    let drawn_actions: f32 = ui.ctx().data(|m| m.get_temp(actions_key)).unwrap_or(0.0);
    let actions_width = (ui_kit::ContentWidth::button(ui, copy_label) + gap + t.control_height).max(drawn_actions) + t.space_12;
    // The longest name in full, with the editor's insets, up to a card's width.
    let name_width = k
        .rows
        .iter()
        .map(|r| ui_kit::ContentWidth::label(ui, &r.name) + 2.0 * t.form_inset + t.space_8)
        .fold(t.form_label_width, f32::max)
        .min(t.form_card_width);
    let columns: Vec<_> = labels
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let manual = dragged.get(index).copied().flatten();
            match index {
                0 => ui_kit::Column::new(label, 0.0).min_content_width(ui_kit::row_height() + t.space_12).manual_width(manual).frozen(),
                // The name keeps its width: a wider card widens the field columns.
                1 => ui_kit::Column::new(label, 0.0).min_content_width(name_width + t.space_24).manual_width(manual).frozen(),
                // The row actions stay in view while the fields scroll sideways.
                i if i == last => ui_kit::Column::new(label, 0.0).icon_only().min_content_width(actions_width).frozen_right(),
                // Room for a short heading in full; a longer one elides and shows in full on hover.
                // The field columns share the rest of the card's width.
                _ => ui_kit::Column::new(label, 1.0)
                    .flex()
                    .min_content_width(
                        (ui_kit::ContentWidth::label(ui, label) + t.space_24).clamp(ui_kit::row_height() * 3.0, t.form_label_width * 1.2),
                    )
                    .manual_width(manual),
            }
        })
        .collect();
    let mut act = None;
    let mut actions_drawn = 0.0_f32;
    let problems: Vec<Option<String>> = (0..k.rows.len()).map(|i| name_problem(k, i)).collect();
    let PluginRules { columns: keys, rows, active, selected, reveal, list_open, .. } = &mut *k;
    ui_kit::table_custom(ui, "plugin_rules_table", &columns, &tr!("ui.plugin_rules_empty"), |ui, table| {
        table.headers_resizable(ui, widths_key, |_, _| false);
        for (index, row) in rows.iter_mut().enumerate() {
            let shown = *selected == Some(index);
            let response = table.row(ui, &row.id.to_string(), shown, |cells| {
                cells.cell(|ui| {
                    let mut on = *active == Some(index);
                    let mark = ui_kit::checkbox(ui, "", &mut on).backing_on_hover_text(tr!("ui.plugin_rule_active_tip"));
                    crate::scenario::publish_handle(&format!("plugin_rules:active:{index}"), mark.rect.center());
                    if mark.changed() && on {
                        act = Some(Act::Activate(index));
                    }
                });
                cells.cell(|ui| {
                    let id = ui.make_persistent_id(("plugin_rules_name", row.id));
                    let why = problems.get(index).cloned().flatten();
                    let edit = ui_kit::cell_editor(ui, id, &mut row.name, "", why.is_some());
                    crate::scenario::publish_handle(&format!("plugin_rules:name:{index}"), edit.rect.center());
                    if let Some(why) = why {
                        let _ = edit.backing_on_hover_text(why);
                    }
                });
                for key in keys.iter() {
                    cells.cell(|ui| {
                        // The part of the cell in view, beside the frozen columns.
                        crate::scenario::publish_rect(&format!("plugin_rules:shown:{index}:{key}"), ui.max_rect().intersect(ui.clip_rect()));
                        let Some((field, input)) = row.fields.iter_mut().find(|(f, _)| &f.key == key) else { return };
                        let handle = format!("plugin_rules:cell:{index}:{key}");
                        // A field its condition hides in this row is greyed out, not editable.
                        let live = field.visible && field.enabled;
                        let why = cell_problem(doc, field, input);
                        ui.add_enabled_ui(live, |ui| {
                            let (edited, opened) = cell(ui, doc, (row.id, &handle), field, input, why.as_deref());
                            field.edited |= edited;
                            if opened {
                                *list_open = Some((row.id, key.clone()));
                            }
                        });
                    });
                }
                cells.cell(|ui| {
                    crate::scenario::publish_rect(&format!("plugin_rules:actions:{index}"), ui.max_rect());
                    let drawn = ui.horizontal(|ui| {
                        let copy = ui_kit::button(ui, copy_label, ui_kit::Button::Small).backing_on_hover_text(tr!("ui.plugin_rule_copy_tip"));
                        crate::scenario::publish_handle(&format!("plugin_rules:copy:{index}"), copy.rect.center());
                        if copy.clicked() {
                            act = Some(Act::Copy(index));
                        }
                        let bin = ui_kit::bin_button(ui, &tr!("ui.plugin_rule_delete"));
                        crate::scenario::publish_handle(&format!("plugin_rules:delete:{index}"), bin.rect.center());
                        if bin.clicked() {
                            act = Some(Act::Delete(index));
                        }
                    });
                    actions_drawn = actions_drawn.max(drawn.response.rect.width());
                });
            });
            if shown && *reveal {
                table.reveal_row(response.rect);
                *reveal = false;
            }
        }
        let add = table.add_prompt(ui, &tr!("ui.plugin_rule_new"), &tr!("ui.plugin_rule_new_tip"));
        crate::scenario::publish_handle("plugin_rules:new", add.rect.center());
        if add.clicked() {
            act = Some(Act::Add);
        }
    });
    if actions_drawn > 0.0 && (actions_drawn - drawn_actions).abs() > 0.5 {
        ui.ctx().data_mut(|m| m.insert_temp(actions_key, actions_drawn));
        ui.ctx().request_repaint();
    }
    match act {
        Some(Act::Activate(index)) => k.active = Some(index),
        Some(Act::Copy(index)) => {
            let Some(from) = k.rows.get(index) else { return };
            let name = fresh_name(&k.rows, &tr!("ui.plugin_rule_copy_name", name = from.name.trim()));
            let row = Row { id: next_id(), kept: false, origin: None, name, fields: from.fields.clone() };
            insert(k, index + 1, row);
        }
        Some(Act::Delete(index)) => delete(app, k, index),
        // A new rule starts from the plugin's default rule, as `plugin.manage_rule` makes it.
        Some(Act::Add) => {
            let fields = load(doc, rule_type, &rule_type.default_rule.values);
            let name = fresh_name(&k.rows, &format!("{} {}", k.title.trim(), k.rows.len() + 1));
            let at = k.rows.len();
            insert(k, at, Row { id: next_id(), kept: false, origin: None, name, fields });
        }
        None => {}
    }
    list_editor(app, ui, k);
    if !k.notes.is_empty() {
        ui_kit::text(ui, &k.notes.join("\n"), ui_kit::Text::Error("plugin_rules_note"));
    }
    // The cells own Enter: it ends an edit, not the card.
    ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
}

/// One field cell: whether it was edited, and whether its list editor was asked for.
fn cell(ui: &mut egui::Ui, doc: &Document, (row, handle): (u64, &str), field: &SchemaField, input: &mut Input, why: Option<&str>) -> (bool, bool) {
    let id = ui.make_persistent_id(("plugin_rules_cell", row, &field.key));
    let mut opened = false;
    let (response, edited) = match (&field.kind, &mut *input) {
        (SchemaKind::Boolean, Input::Boolean(on)) => {
            let response = ui_kit::checkbox(ui, "", on);
            let changed = response.changed();
            (response, changed)
        }
        (SchemaKind::Choice { titles, .. }, Input::Choice(chosen)) => {
            let options: Vec<&str> = titles.iter().map(String::as_str).collect();
            let mut index = chosen.unwrap_or(usize::MAX);
            let response = ui_kit::dropdown(ui, &format!("plugin_rules_choice_{row}_{}", field.key), &mut index, &options);
            let changed = index != chosen.unwrap_or(usize::MAX) && index < options.len();
            if changed {
                *chosen = Some(index);
            }
            (response, changed)
        }
        // A list shows how many items it holds; a click opens the plugin dialog's list editor.
        (SchemaKind::List { .. }, Input::List(items)) => {
            let summary = tr!("ui.plugin_rule_list_count", count = &items.len().to_string());
            let response = ui_kit::button(ui, &summary, ui_kit::Button::Small);
            opened = response.clicked();
            (response, false)
        }
        (_, Input::Typed(text)) => {
            let response = ui_kit::cell_editor(ui, id, text, &unit_hint(doc, field), why.is_some());
            // A bare number gets its unit once the cell is left, as a loaded value shows it.
            if response.lost_focus()
                && why.is_none()
                && let Some(shown) = with_unit(doc, field, text)
            {
                *text = shown;
            }
            let changed = response.changed();
            (response, changed)
        }
        (_, Input::Text(text) | Input::Raw(text)) => {
            let response = ui_kit::cell_editor(ui, id, text, &unit_hint(doc, field), why.is_some());
            let changed = response.changed();
            (response, changed)
        }
        (_, other) => {
            let response = ui.label(format!("{other:?}"));
            (response, false)
        }
    };
    crate::scenario::publish_handle(handle, response.rect.center());
    let response = match why {
        Some(why) => response.backing_on_hover_text(why),
        None => response,
    };
    if let Some(tip) = field.tip.as_deref().filter(|_| why.is_none()) {
        let _ = response.backing_on_hover_text(tip);
    }
    (edited, opened)
}

/// A bare number typed into a number cell, with the unit it is read in: a length in the
/// design's unit, an angle in degrees. `None` for an expression or a unitless number.
pub(crate) fn with_unit(doc: &Document, field: &SchemaField, text: &str) -> Option<String> {
    let bare = text.trim();
    bare.parse::<f64>().ok()?;
    match value_kind(field) {
        ValueKind::Length => Some(format!("{bare} {}", crate::length_input::unit(doc))),
        ValueKind::Angle => Some(format!("{bare} deg")),
        _ => None,
    }
}

/// The items of the list field `k.list_open` names, in the list editor the plugin dialogs use,
/// beside the table until Done.
fn list_editor(app: &SolveApp, ui: &mut egui::Ui, k: &mut PluginRules) {
    let Some((row_id, key)) = k.list_open.clone() else { return };
    let plugin = app.plugin_menu.listed.iter().find(|p| p.id == k.plugin);
    let row = k.rows.iter_mut().find(|r| r.id == row_id);
    let (Some(plugin), Some(row)) = (plugin, row) else {
        k.list_open = None;
        return;
    };
    let Some((field, Input::List(items))) = row.fields.iter_mut().find(|(f, _)| f.key == key) else {
        k.list_open = None;
        return;
    };
    let (mut open, mut done) = (true, false);
    egui::Window::new(format!("{} · {}", field.label, row.name.trim()))
        .id(egui::Id::new(("sc_plugin_rules_list", row_id, &key)))
        .collapsible(false)
        .resizable(true)
        .open(&mut open)
        .show(ui.ctx(), |ui| {
            let changed = crate::plugin_menu::list_rows(app, ui, plugin, row_id, field, items);
            field.edited |= changed;
            let button = ui_kit::button(ui, tr!("ui.plugin_rule_list_done"), ui_kit::Button::Small);
            crate::scenario::publish_handle("plugin_rules:list_done", button.rect.center());
            done = button.clicked();
        });
    if !open || done {
        k.list_open = None;
    }
}

/// Put `row` at `at`, the rows marked active or selected keeping their marks, and select it.
fn insert(k: &mut PluginRules, at: usize, row: Row) {
    let at = at.min(k.rows.len());
    k.rows.insert(at, row);
    if let Some(active) = k.active.as_mut().filter(|i| **i >= at) {
        *active += 1;
    }
    k.selected = Some(at);
    k.reveal = true;
    k.notes.clear();
}

/// Delete row `index`: a rule made here goes at once; the design's goes on OK, unless a feature
/// names it and could not run again without it, which `plugin.manage_rule` says; the plugin's
/// default rule isn't the design's to delete.
fn delete(app: &SolveApp, k: &mut PluginRules, index: usize) {
    let Some(row) = k.rows.get(index) else { return };
    k.notes.clear();
    match (&row.origin, row.kept) {
        (Some(_), false) => {
            k.notes = vec![tr!("ui.plugin_rule_default_kept").to_owned()];
            return;
        }
        (Some((name, _)), true) => {
            let broken = deleting_breaks(app, k, name);
            if !broken.is_empty() {
                k.notes = broken;
                return;
            }
            k.deleted.push(name.clone());
        }
        (None, _) => {}
    }
    k.rows.remove(index);
    k.active = match k.active {
        Some(i) if i == index => (!k.rows.is_empty()).then_some(0),
        Some(i) if i > index => Some(i - 1),
        other => other,
    };
    k.selected = match k.selected {
        Some(i) if i == index => None,
        Some(i) if i > index => Some(i - 1),
        other => other,
    };
}

/// OK: `plugin.manage_rule` for each rule deleted, then for each row the table changed, made or
/// copied, in the table's order, and for the rule marked active. The plugin's default rule, listed
/// while the design keeps none, is made a rule of the design too when any other is, so it stays
/// listed. Refused while a name or a cell is invalid.
pub fn commands(app: &SolveApp, k: &PluginRules) -> Result<Vec<(String, Value)>, String> {
    let doc = &app.session.doc;
    if let Some(why) = (0..k.rows.len()).find_map(|i| name_problem(k, i)) {
        return Err(why);
    }
    let call = |p: Value| {
        let mut p = p;
        p["plugin"] = json!(k.plugin);
        p["type"] = json!(k.kind);
        (COMMAND.to_owned(), p)
    };
    let mut out: Vec<(String, Value)> = k.deleted.iter().map(|name| call(json!({"name": name, "delete": true}))).collect();
    let mut listed_default = None;
    for (index, row) in k.rows.iter().enumerate() {
        let values = values_of(doc, &row.fields).map_err(|why| format!("{}: {why}", row.name.trim()))?;
        let name = row.name.trim();
        let active = k.active == Some(index);
        let marked = active && k.opened_active != Some(row.id);
        let mut p = json!({"name": name});
        match &row.origin {
            Some((was, loaded)) if row.kept => {
                p["name"] = json!(was);
                if *loaded != values {
                    p["values"] = Value::Object(values);
                }
                if was != name {
                    p["rename"] = json!(name);
                }
                if marked {
                    p["active"] = json!(true);
                }
                if p.as_object().is_some_and(|o| o.len() > 1) {
                    out.push(call(p));
                }
            }
            Some((was, loaded)) => {
                p["values"] = Value::Object(values.clone());
                if active {
                    p["active"] = json!(true);
                }
                let changed = *loaded != values || was != name || marked;
                listed_default = Some((out.len(), changed, call(p)));
            }
            None => {
                p["values"] = Value::Object(values);
                if active {
                    p["active"] = json!(true);
                }
                out.push(call(p));
            }
        }
    }
    if let Some((at, changed, made)) = listed_default
        && (changed || out.len() > k.deleted.len())
    {
        out.insert(at, made);
    }
    Ok(out)
}

/// Run OK's commands as one undo step, with the re-runs of the features that use the rules; what
/// a feature that could not run again says goes to the status line.
pub fn run(app: &mut SolveApp, k: &PluginRules) -> Result<(), String> {
    let cmds = commands(app, k)?;
    if cmds.is_empty() {
        return Ok(());
    }
    let mut computed = app.session.scratch().compute_commands(&cmds, None).map_err(|e| e.to_string())?;
    computed.coalesce_undo(&tr!("ui.plugin_rules_manage", title = k.title.trim()));
    let replies = app.session.accept_commands(computed).map_err(|e| e.to_string())?;
    let mut notes = Vec::new();
    for (id, reply) in replies {
        notes.extend(warnings(&reply));
        app.command_completed(&id, Ok(reply))?;
    }
    if !notes.is_empty() {
        app.set_status(notes.join(" "), true);
    }
    Ok(())
}

#[cfg(test)]
#[path = "dialogs_plugin_rules_tests.rs"]
mod tests;
