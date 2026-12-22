//! Plugin rules: the rule types a plugin declares (`runtime.rules`), kept in the design
//! ([`solidcraft_doc::plugin_rules`]), listed with `plugin.rules` and edited with
//! `plugin.manage_rule`, as Sheet Metal Rules are with `sheet.rules` and `sheet.manage_rules`.
//!
//! An entry's field marked `x-solidcraft-rule` holds the name of a rule of its type, or nothing
//! (or "") for the active one; the run gets the rule resolved, `{name, values}`, numbers worked out
//! as other number fields are. A feature a plugin made runs again when a rule its input picks
//! resolves to other values ([`rules_changed`]).

use craft_plugin::rules::{ACTIVE, RULE, RuleType, check_values, valid_rule_name};
use serde_json::{Map, Value, json};
use solidcraft_doc::Document;
use solidcraft_doc::plugin_rules::{MAX_RULES, PluginRule, RuleSet};

use super::CommandSpec;
use crate::schema::plugin::{
    ManagePluginRuleParams, ManagePluginRuleResult, PluginRuleListed, PluginRuleTypeListed, PluginRulesParams, PluginRulesResult,
};
use crate::{
    Result, Session, checked,
    params::bad,
    plugin,
    schema::{TypedContract, output_schema_for},
};

pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec::new("plugin.rules", "Plugin Rules", checked!("plugin.rules", list))
        .icon("sheet_rules")
        .contract(&TypedContract::<PluginRulesParams>::new())
        .output(output_schema_for::<PluginRulesResult>)
        .noundo()
        .doc_only()
        .params(
            "plugin: installed plugin id, type?: one of its rule types (default every one) → types: [{type, title, active, rules: \
             [{name, expressions (as kept: a number's value is its expression), values (worked out: numbers in mm or degrees, \
             defaults filled in), default?: true for the plugin's default rule, listed when the design has no rule of the type}]}]",
        ),
    CommandSpec::new("plugin.manage_rule", "Manage Plugin Rule", checked!("plugin.manage_rule", manage))
        .icon("sheet_rules")
        .contract(&TypedContract::<ManagePluginRuleParams>::new())
        .output(output_schema_for::<ManagePluginRuleResult>)
        .params(
            "plugin, type, name (new or existing); values?: {field: value} (a number as a number or an expression of the design's \
             parameters; checked against the rule type's schema), from?: a rule (or one of the plugin's starter rules) a new rule \
             starts from (default the type's default rule), rename?, delete?: bool, active?: bool → {rule, active}. The features \
             plugins made whose input picks the rule run again in the same undo step. The active rule's numbers are read-only \
             parameters <plugin>_<type>_<field>",
        ),
];

/// The rule type `kind` the installed `plugin` declares.
pub(crate) fn rule_type(s: &Session, plugin: &str, kind: &str, cmd: &str) -> Result<RuleType> {
    let manifest = plugin::installed_manifest(s, plugin)?;
    let rules = manifest.runtime.map(|r| r.rules).unwrap_or_default();
    rules.get(kind).cloned().ok_or_else(|| bad(cmd, format!("plugin `{plugin}` declares no rule type `{kind}`")))
}

/// The fields of `schema` that are numbers: kept as expressions, with their units.
fn numbers(schema: &Value) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    for (key, property) in schema.get("properties").and_then(Value::as_object).into_iter().flatten() {
        if property.get("type").and_then(Value::as_str) == Some("number") {
            let unit = match ["unit", "x-unit", "units"].iter().find_map(|k| property.get(*k).and_then(Value::as_str)).unwrap_or("") {
                "mm" => "mm",
                "deg" | "°" => "deg",
                _ => "",
            };
            out.insert(key.clone(), unit.to_string());
        }
    }
    out
}

/// The schema's defaults, then `values` over them.
fn with_defaults(schema: &Value, values: &Map<String, Value>) -> Map<String, Value> {
    let mut out: Map<String, Value> = schema
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(key, property)| property.get("default").map(|d| (key.clone(), d.clone())))
        .collect();
    out.extend(values.iter().map(|(k, v)| (k.clone(), v.clone())));
    out
}

/// The rule `name` of `plugin`'s type `kind` in `doc` (none: the active one), else the plugin's
/// default rule: its name and its values worked out, defaults filled in.
pub(crate) fn resolve(doc: &Document, plugin: &str, kind: &str, rule_type: &RuleType, name: Option<&str>) -> Result<(String, Value)> {
    let cmd = "plugin.rules";
    let name = name.filter(|n| *n != ACTIVE);
    let (rule, values) = match doc.rule_set(plugin, kind).and_then(|set| set.rule(name)) {
        Some(rule) => (rule.name.clone(), rule.values.clone()),
        None if name.is_none_or(|n| n == rule_type.default_rule.name) => (rule_type.default_rule.name.clone(), rule_type.default_rule.values.clone()),
        None => return Err(bad(cmd, format!("there is no {kind} rule `{}`", name.unwrap_or_default()))),
    };
    let values = plugin::with_values(doc, &rule_type.schema, &Value::Object(with_defaults(&rule_type.schema, &values)), "")?;
    Ok((rule, values))
}

/// `params` with each rule picker of `schema` (a top-level string field marked `x-solidcraft-rule`)
/// replaced by the rule it picks, `{name, values}`; `None` when the entry has none.
pub(crate) fn resolve_pickers(doc: &Document, manifest: &craft_plugin::Manifest, schema: &Value, params: &Value) -> Result<Option<Value>> {
    let types = manifest.runtime.as_ref().map(|r| &r.rules);
    let pickers: Vec<(&String, &str)> = schema
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(key, property)| property.get(RULE).and_then(Value::as_str).map(|kind| (key, kind)))
        .collect();
    if pickers.is_empty() {
        return Ok(None);
    }
    let mut out = params.as_object().cloned().unwrap_or_default();
    for (key, kind) in pickers {
        let Some(rule_type) = types.and_then(|t| t.get(kind)) else { continue };
        let picked = out.get(key).and_then(Value::as_str).map(str::to_string);
        let (name, values) = resolve(doc, &manifest.id, kind, rule_type, picked.as_deref())?;
        out.insert(key.clone(), json!({"name": name, "values": values}));
    }
    Ok(Some(Value::Object(out)))
}

/// The rules a feature's input picks: (rule type, picked name; `None` the active one).
pub(crate) fn picks(manifest: &craft_plugin::Manifest, entry: &str, params: &Value) -> Vec<(String, Option<String>)> {
    let Some(declared) = manifest.runtime.as_ref().and_then(|r| r.entries.iter().find(|e| e.name == entry)) else { return Vec::new() };
    declared
        .input_schema
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(key, property)| {
            let kind = property.get(RULE).and_then(Value::as_str)?;
            let picked = params.get(key).and_then(Value::as_str).filter(|n| *n != ACTIVE).map(str::to_string);
            Some((kind.to_string(), picked))
        })
        .collect()
}

/// Whether a rule `run` picks resolves to other values now than in `before`: its values, its
/// numbers' parameters, or (for the active rule) which rule is active changed. Only asked when the
/// design's rules or parameters changed.
pub(crate) fn rules_changed(s: &Session, before: &Document, run: &solidcraft_doc::PluginRun) -> bool {
    let Ok(manifest) = plugin::installed_manifest(s, &run.plugin) else { return false };
    let types = manifest.runtime.as_ref().map(|r| r.rules.clone()).unwrap_or_default();
    picks(&manifest, &run.entry, &run.params).into_iter().any(|(kind, name)| {
        let Some(rule_type) = types.get(&kind) else { return false };
        let now = resolve(&s.doc, &run.plugin, &kind, rule_type, name.as_deref()).ok();
        let then = resolve(before, &run.plugin, &kind, rule_type, name.as_deref()).ok();
        now.map(|(n, v)| (n, v.to_string())) != then.map(|(n, v)| (n, v.to_string()))
    })
}

fn list(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "plugin.rules";
    let p: PluginRulesParams = serde_json::from_value(p.clone()).map_err(|e| bad(cmd, e.to_string()))?;
    let manifest = plugin::installed_manifest(s, &p.plugin)?;
    let declared = manifest.runtime.map(|r| r.rules).unwrap_or_default();
    if let Some(kind) = &p.kind
        && !declared.contains_key(kind)
    {
        return Err(bad(cmd, format!("plugin `{}` declares no rule type `{kind}`", p.plugin)));
    }
    let mut types = Vec::new();
    for (kind, rule_type) in declared.iter().filter(|(k, _)| p.kind.as_ref().is_none_or(|want| want == *k)) {
        let set = s.doc.rule_set(&p.plugin, kind);
        let kept: Vec<PluginRule> = set.map(|set| set.rules.clone()).unwrap_or_default();
        let default = kept.is_empty();
        let rules: Vec<PluginRule> = if default {
            vec![PluginRule { name: rule_type.default_rule.name.clone(), values: rule_type.default_rule.values.clone() }]
        } else {
            kept
        };
        let mut listed = Vec::new();
        for rule in rules {
            let (_, values) = resolve(&s.doc, &p.plugin, kind, rule_type, if default { None } else { Some(&rule.name) })?;
            listed.push(PluginRuleListed { name: rule.name, expressions: Value::Object(rule.values), values, default });
        }
        let active = set.and_then(RuleSet::active_name).unwrap_or(&rule_type.default_rule.name).to_string();
        types.push(PluginRuleTypeListed { kind: kind.clone(), title: rule_type.title.clone(), active, rules: listed });
    }
    serde_json::to_value(PluginRulesResult { types }).map_err(|e| bad(cmd, e.to_string()))
}

fn manage(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "plugin.manage_rule";
    let p: ManagePluginRuleParams = serde_json::from_value(p.clone()).map_err(|e| bad(cmd, e.to_string()))?;
    let rule_type = rule_type(s, &p.plugin, &p.kind, cmd)?;
    let name = p.name.trim().to_string();
    if !valid_rule_name(&name) {
        return Err(bad(cmd, "a rule's name is 1 to 80 printable characters"));
    }
    let mut set = s.doc.rule_set(&p.plugin, &p.kind).cloned().unwrap_or_default();
    set.numbers = numbers(&rule_type.schema);
    let at = set.rules.iter().position(|r| r.name == name);
    if p.delete {
        let at = at.ok_or_else(|| bad(cmd, format!("there is no {} rule `{name}`", p.kind)))?;
        set.rules.remove(at);
        if set.active.as_deref() == Some(name.as_str()) {
            set.active = None;
        }
        return store(s, &p.plugin, &p.kind, set, None, &rule_type, cmd);
    }
    let mut rule = match at {
        Some(at) => set.rules[at].clone(),
        None => {
            if set.rules.len() >= MAX_RULES {
                return Err(bad(cmd, format!("a design keeps at most {MAX_RULES} rules of one type")));
            }
            let from = p.from.as_deref();
            let start = from
                .and_then(|f| set.rules.iter().find(|r| r.name == f).cloned())
                .or_else(|| {
                    from.and_then(|f| rule_type.starter_rules.iter().find(|r| r.name == f))
                        .map(|r| PluginRule { name: r.name.clone(), values: r.values.clone() })
                })
                .or_else(|| from.is_none().then(|| PluginRule { name: String::new(), values: rule_type.default_rule.values.clone() }));
            let start = start.ok_or_else(|| bad(cmd, format!("there is no {} rule `{}` to start from", p.kind, from.unwrap_or_default())))?;
            PluginRule { name: name.clone(), values: with_defaults(&rule_type.schema, &start.values) }
        }
    };
    if let Some(values) = &p.values {
        rule.values.extend(values.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    // A number is kept as its expression: a plain number as its text.
    for (field, value) in rule.values.iter_mut() {
        if set.numbers.contains_key(field)
            && let Value::Number(n) = value
        {
            let text = n.to_string();
            *value = Value::String(text);
        }
    }
    // Checked as the plugin will get it: every field declared and fitting, numbers worked out.
    let worked = plugin::with_values(&s.doc, &rule_type.schema, &Value::Object(rule.values.clone()), "")?;
    check_values(&rule_type.schema, worked.as_object().unwrap_or(&Map::new()), &format!("{}.{name}", p.kind)).map_err(|e| bad(cmd, e.to_string()))?;
    if let Some(new) = &p.rename {
        let new = new.trim().to_string();
        if !valid_rule_name(&new) {
            return Err(bad(cmd, "a rule's name is 1 to 80 printable characters"));
        }
        if new != name && set.rules.iter().any(|r| r.name == new) {
            return Err(bad(cmd, format!("there is already a {} rule `{new}`", p.kind)));
        }
        if set.active.as_deref() == Some(name.as_str()) {
            set.active = Some(new.clone());
        }
        rule.name = new;
    }
    let kept = rule.name.clone();
    match at {
        Some(at) => set.rules[at] = rule,
        None => set.rules.push(rule),
    }
    if p.active {
        set.active = Some(kept.clone());
    }
    store(s, &p.plugin, &p.kind, set, Some(kept), &rule_type, cmd)
}

fn store(s: &mut Session, plugin: &str, kind: &str, set: RuleSet, rule: Option<String>, rule_type: &RuleType, cmd: &str) -> Result<Value> {
    let active = set.active_name().unwrap_or(&rule_type.default_rule.name).to_string();
    let doc = s.doc_mut();
    let kinds = doc.plugin_rules.entry(plugin.to_string()).or_default();
    if set.rules.is_empty() {
        kinds.remove(kind);
        if kinds.is_empty() {
            doc.plugin_rules.remove(plugin);
        }
    } else {
        kinds.insert(kind.to_string(), set);
    }
    s.refresh();
    serde_json::to_value(ManagePluginRuleResult { rule, active, param_warnings: Vec::new() }).map_err(|e| bad(cmd, e.to_string()))
}
