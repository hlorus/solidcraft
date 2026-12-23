//! Plugin rules: named, design-wide settings a plugin's features share, of the rule types the
//! plugin declares (`runtime.rules` in its manifest), as Sheet Metal Rules are for sheet
//! features. A design keeps, per plugin and rule type, its rules and the one that is active.
//!
//! A rule is a map from field to value. A number field's value is an expression of the design's
//! parameters, as a feature input's is; the active rule's numbers are read-only parameters too
//! ([`param_name`]), so the design's own expressions can read them. The design doesn't need the
//! plugin to keep or show its rules: what a field is comes from the plugin, and the design keeps
//! which fields are numbers and their units, as the plugin said when a rule was last written.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::Document;
use crate::expr::ParamDef;

/// A design's plugin rules: by plugin id, then by rule type.
pub type PluginRules = BTreeMap<String, BTreeMap<String, RuleSet>>;

/// The rules of one type in a design.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RuleSet {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<PluginRule>,
    /// The active rule's name; `None`: the first rule is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    /// The number fields and their units (`mm`, `deg`, or empty for a plain number), as the
    /// plugin declared them when a rule was last written.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub numbers: BTreeMap<String, String>,
}

/// One named rule: its values by field. A number field's value is an expression (a string).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginRule {
    pub name: String,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub values: Map<String, Value>,
}

/// The most rules of one type a design keeps.
pub const MAX_RULES: usize = 1000;

impl RuleSet {
    /// The rule named `name`, else (no name) the active one, else the first.
    pub fn rule(&self, name: Option<&str>) -> Option<&PluginRule> {
        match name {
            Some(name) => self.rules.iter().find(|r| r.name == name),
            None => self.active.as_deref().and_then(|a| self.rules.iter().find(|r| r.name == a)).or_else(|| self.rules.first()),
        }
    }

    /// The active rule's name, as [`RuleSet::rule`] finds it.
    pub fn active_name(&self) -> Option<&str> {
        self.rule(None).map(|r| r.name.as_str())
    }

    /// Every number field's expression of every rule: (rule, field, expression).
    pub fn exprs(&self) -> impl Iterator<Item = (&str, &str, &str)> + '_ {
        self.rules.iter().flat_map(move |r| {
            self.numbers.keys().filter_map(move |field| r.values.get(field).and_then(Value::as_str).map(|e| (r.name.as_str(), field.as_str(), e)))
        })
    }

    /// [`RuleSet::exprs`], to rewrite: (field, expression).
    pub fn exprs_mut(&mut self) -> impl Iterator<Item = (&str, &mut String)> + '_ {
        let numbers = &self.numbers;
        self.rules.iter_mut().flat_map(move |r| {
            r.values.iter_mut().filter(|(field, _)| numbers.contains_key(field.as_str())).filter_map(|(field, value)| match value {
                Value::String(e) => Some((field.as_str(), e)),
                _ => None,
            })
        })
    }
}

/// The read-only parameter the active rule's number `field` is, for `plugin`'s rule type `kind`:
/// `<plugin>_<kind>_<field>`, with anything but letters and digits as `_`
/// (`bearings_seats_clearance`), and `_` in front when it would start with a digit.
pub fn param_name(plugin: &str, kind: &str, field: &str) -> String {
    let name: String = format!("{plugin}_{kind}_{field}").chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    if name.starts_with(|c: char| c.is_ascii_digit()) { format!("_{name}") } else { name }
}

impl Document {
    /// The rules of `plugin`'s rule type `kind`, if the design has any.
    pub fn rule_set(&self, plugin: &str, kind: &str) -> Option<&RuleSet> {
        self.plugin_rules.get(plugin).and_then(|kinds| kinds.get(kind))
    }

    /// The parameters the active rules' numbers are, in the order the design keeps them.
    pub fn rule_param_defs(&self) -> Vec<ParamDef> {
        self.rule_params().into_iter().map(|(def, ..)| def).collect()
    }

    /// The parameters the active rules' numbers are, each with what it comes from:
    /// (parameter, plugin, rule type, rule, field).
    pub fn rule_params(&self) -> Vec<(ParamDef, &str, &str, &str, &str)> {
        let mut out = Vec::new();
        for (plugin, kinds) in &self.plugin_rules {
            for (kind, set) in kinds {
                let Some(rule) = set.rule(None) else { continue };
                for (field, unit) in &set.numbers {
                    let expr = match rule.values.get(field) {
                        Some(Value::String(e)) => e.clone(),
                        Some(Value::Number(n)) => n.to_string(),
                        _ => continue,
                    };
                    let def = ParamDef { name: param_name(plugin, kind, field), expr, unit: unit.clone() };
                    out.push((def, plugin.as_str(), kind.as_str(), rule.name.as_str(), field.as_str()));
                }
            }
        }
        out
    }

    /// Whether `name` is the parameter an active rule's number is.
    pub fn is_rule_param(&self, name: &str) -> bool {
        self.rule_param_defs().iter().any(|p| p.name == name)
    }

    /// Every rule number's expression: (plugin, rule type, rule, field, expression).
    pub fn rule_exprs(&self) -> Vec<(&str, &str, &str, &str, &str)> {
        let mut out = Vec::new();
        for (plugin, kinds) in &self.plugin_rules {
            for (kind, set) in kinds {
                out.extend(set.exprs().map(|(rule, field, e)| (plugin.as_str(), kind.as_str(), rule, field, e)));
            }
        }
        out
    }

    /// [`Document::rule_exprs`], to rewrite: (field, expression).
    pub fn rule_exprs_mut(&mut self) -> impl Iterator<Item = (&str, &mut String)> + '_ {
        self.plugin_rules.values_mut().flat_map(|kinds| kinds.values_mut()).flat_map(RuleSet::exprs_mut)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn seats() -> RuleSet {
        RuleSet {
            rules: vec![
                PluginRule { name: "Tight".into(), values: json!({"clearance": "0.005 mm", "style": "plain"}).as_object().unwrap().clone() },
                PluginRule { name: "Loose".into(), values: json!({"clearance": "gap * 2", "style": "chamfered"}).as_object().unwrap().clone() },
            ],
            active: Some("Loose".into()),
            numbers: BTreeMap::from([("clearance".into(), "mm".into())]),
        }
    }

    /// The active rule's numbers are parameters named after the plugin, the type and the field;
    /// a rule type without rules adds none.
    #[test]
    fn the_active_rules_numbers_are_parameters() {
        let mut doc = Document::new("rules");
        doc.plugin_rules.entry("ball-bearings".into()).or_default().insert("seats".into(), seats());
        doc.plugin_rules.entry("ball-bearings".into()).or_default().insert("fits".into(), RuleSet::default());
        let defs = doc.rule_param_defs();
        assert_eq!(defs.len(), 1);
        assert_eq!((defs[0].name.as_str(), defs[0].expr.as_str(), defs[0].unit.as_str()), ("ball_bearings_seats_clearance", "gap * 2", "mm"));
        assert!(doc.is_rule_param("ball_bearings_seats_clearance"));
        assert_eq!(param_name("3d-tools", "seats", "clearance"), "_3d_tools_seats_clearance");
        let set = doc.rule_set("ball-bearings", "seats").unwrap();
        assert_eq!(set.active_name(), Some("Loose"));
        assert_eq!(set.rule(Some("Tight")).unwrap().values["style"], "plain");
        assert_eq!(doc.rule_exprs().len(), 2, "every rule's numbers, not only the active one's");
        for (_, e) in doc.rule_exprs_mut() {
            *e = e.replace("gap", "spacing");
        }
        assert_eq!(doc.rule_param_defs()[0].expr, "spacing * 2");
        assert_eq!(doc.rule_set("ball-bearings", "seats").unwrap().rules[1].values["style"], "chamfered", "only numbers are expressions");
    }

    /// Rules are saved with the design and read back as they were; a parameter one reads is
    /// renamed in it, and the design's own expressions read the active rule's numbers.
    #[test]
    fn rules_round_trip_and_follow_a_renamed_parameter() {
        let mut doc = Document::new("rules");
        doc.add_user_param("gap", "0.01 mm", Some("mm"), None).unwrap();
        doc.plugin_rules.entry("ball-bearings".into()).or_default().insert("seats".into(), seats());
        doc.add_user_param("twice", "ball_bearings_seats_clearance * 2", Some("mm"), None).unwrap();
        let value = |d: &Document, n: &str| d.param_values().0.get(n).map(|v| v.v);
        assert!(value(&doc, "twice").is_some_and(|v| (v - 0.04).abs() < 1e-12), "{:?}", doc.param_values());
        let opened = Document::from_json(&doc.to_json()).unwrap();
        assert_eq!(opened.plugin_rules, doc.plugin_rules);
        assert_eq!(value(&opened, "twice"), value(&doc, "twice"));
        assert!(opened.name_taken("ball_bearings_seats_clearance"), "a rule's parameter name is taken");
        let mut renamed = opened.clone();
        renamed.rename_param("gap", "spacing").unwrap();
        assert_eq!(renamed.rule_set("ball-bearings", "seats").unwrap().rules[1].values["clearance"], "spacing * 2");
        assert_eq!(value(&renamed, "twice"), value(&doc, "twice"));
    }
}
