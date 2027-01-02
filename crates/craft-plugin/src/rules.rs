//! Rule types a plugin declares (`runtime.rules`): named, design-wide settings many of its
//! features share, as Sheet Metal Rules are for sheet features. The plugin says what a rule holds
//! (a schema, as an entry's input) and the rule it starts from; the app keeps a design's rules,
//! one of each type active, and offers the manager, the picker and the saved sets.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Result, invalid, plain, valid_icon_path, valid_id};

/// On an entry's string property: the rule type whose rules the field picks (`x-solidcraft-rule`).
/// The dialog offers the design's rules of that type and "Active rule"; the run gets the picked
/// rule resolved, `{name, values}`.
pub const RULE: &str = "x-solidcraft-rule";
/// What a rule field holds when it picks whichever rule of its type is active.
pub const ACTIVE: &str = "";

/// On a rule type's schema, as on an entry's input schema: `"declared"` shows its fields in the
/// order the manifest declares them.
pub const FIELD_ORDER: &str = "x-solidcraft-field-order";

pub const MAX_RULE_TYPES: usize = 16;
pub const MAX_STARTER_RULES: usize = 64;
/// The longest rule name, in characters.
pub const MAX_RULE_NAME: usize = 80;

/// One rule type: what its rules hold and the rule a design without one uses.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(from = "RuleTypeDeclaration")]
pub struct RuleType {
    /// The manager's and the picker's name for it, e.g. "Bearing seat rules".
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// A package-relative SVG path for its ribbon button and manager.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// `true`: the plugin's ribbon gets a button that opens this type's manager.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ribbon: bool,
    /// What a rule holds: an object schema in the subset entry inputs use, without picks or handles.
    pub schema: Value,
    /// The schema's property names in declaration order, keyed as an entry's
    /// `input_property_order` is. The forms follow it when the schema says
    /// `"x-solidcraft-field-order": "declared"`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub schema_property_order: BTreeMap<String, Vec<String>>,
    /// Its place among the manifest's rule types, from 1 (0: not known). The menus list the
    /// types in this order; `runtime.rules` is a map, sorted by name.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub position: usize,
    /// The rule a design without one of this type uses.
    pub default_rule: NamedRule,
    /// Rules the package ships for users to start from ("Tight", "Normal", "Loose").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub starter_rules: Vec<NamedRule>,
}

/// A rule type as a manifest declares it: its schema read with its properties' declared order.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RuleTypeDeclaration {
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    ribbon: bool,
    #[schemars(with = "Value")]
    schema: crate::schema_order::InputSchema,
    // Present in a host's serialized rule type; plugin authors only declare schema properties.
    #[serde(default)]
    schema_property_order: Option<BTreeMap<String, Vec<String>>>,
    // Present in a host's serialized rule type, as is the schema's order.
    #[serde(default)]
    position: usize,
    default_rule: NamedRule,
    #[serde(default)]
    starter_rules: Vec<NamedRule>,
}

impl From<RuleTypeDeclaration> for RuleType {
    fn from(value: RuleTypeDeclaration) -> Self {
        Self {
            title: value.title,
            description: value.description,
            icon: value.icon,
            ribbon: value.ribbon,
            schema: value.schema.value,
            schema_property_order: value
                .schema_property_order
                .unwrap_or(value.schema.property_order)
                .into_iter()
                .filter(|(_, names)| !names.is_empty())
                .collect(),
            position: value.position,
            default_rule: value.default_rule,
            starter_rules: value.starter_rules,
        }
    }
}

/// A rule as a package writes it: a name and its values. A field it leaves out takes the schema's
/// default.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NamedRule {
    pub name: String,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub values: Map<String, Value>,
}

/// Annotations an entry's form has that make no sense in a design-wide rule: picks in the model,
/// handles in the view, folder grants, hook-filled choices and rule pickers (a rule picking rules).
const REFUSED: &[&str] =
    &["x-solidcraft-selection", crate::layout::HANDLE, "x-solidcraft-grant", crate::input::HOOK_CHOICES_KEY, RULE, "x-solidcraft-preview"];

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Number the rule types of `rules` in the order the manifest `text` declares them under
/// `runtime.rules`, unless they carry their places already (a host's serialized manifest).
pub(crate) fn number_in_declared_order(text: &[u8], rules: &mut BTreeMap<String, RuleType>) {
    if rules.is_empty() || rules.values().any(|rule| rule.position != 0) {
        return;
    }
    #[derive(Deserialize)]
    struct Manifest {
        #[serde(default)]
        runtime: Option<Runtime>,
    }
    #[derive(Deserialize)]
    struct Runtime {
        #[serde(default)]
        rules: Option<Keys>,
    }
    /// An object's keys, in the order they are written.
    struct Keys(Vec<String>);
    impl<'de> Deserialize<'de> for Keys {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
            struct Visit;
            impl<'de> serde::de::Visitor<'de> for Visit {
                type Value = Keys;
                fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    formatter.write_str("an object")
                }
                fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> std::result::Result<Keys, A::Error> {
                    let mut keys = Vec::new();
                    while let Some(key) = map.next_key::<String>()? {
                        map.next_value::<serde::de::IgnoredAny>()?;
                        keys.push(key);
                    }
                    Ok(Keys(keys))
                }
            }
            deserializer.deserialize_map(Visit)
        }
    }
    let Some(Keys(keys)) = serde_json::from_slice::<Manifest>(text).ok().and_then(|m| m.runtime).and_then(|r| r.rules) else { return };
    for (index, key) in keys.iter().enumerate() {
        if let Some(rule) = rules.get_mut(key) {
            rule.position = index + 1;
        }
    }
}

/// Refuse a malformed `runtime.rules` at load.
pub(crate) fn validate(rules: &BTreeMap<String, RuleType>) -> Result<()> {
    if rules.len() > MAX_RULE_TYPES {
        return Err(invalid("runtime.rules", format!("requires at most {MAX_RULE_TYPES} rule types")));
    }
    for (name, rule) in rules {
        let field = format!("runtime.rules.{name}");
        if !valid_id(name) {
            return Err(invalid(
                "runtime.rules",
                format!("rule type {name:?} is not a valid name: use 1 to 64 lowercase letters, digits and dashes"),
            ));
        }
        if !plain(&rule.title, 80) {
            return Err(invalid(format!("{field}.title"), "requires 1..80 printable characters"));
        }
        if rule.description.chars().count() > 240 || rule.description.chars().any(char::is_control) {
            return Err(invalid(format!("{field}.description"), "requires at most 240 printable characters"));
        }
        if rule.icon.as_deref().is_some_and(|icon| !valid_icon_path(icon)) {
            return Err(invalid(format!("{field}.icon"), "must be a relative .svg path inside the package, at most 128 characters"));
        }
        let schema_field = format!("{field}.schema");
        if !rule.schema.is_object() || rule.schema.get("type").and_then(Value::as_str) != Some("object") {
            return Err(invalid(&schema_field, "a rule must be an object schema"));
        }
        if let Some(order) = rule.schema.get(FIELD_ORDER)
            && order.as_str() != Some("declared")
        {
            return Err(invalid(format!("{schema_field}.{FIELD_ORDER}"), "must be \"declared\" when present"));
        }
        refuse_annotations(&rule.schema, &schema_field, 0, &mut 0)?;
        crate::layout::validate(&rule.schema, &schema_field)?;
        crate::validate_list_inputs(&rule.schema, &schema_field)?;
        crate::conditions::validate_conditions(&rule.schema)?;
        check_rule(&rule.schema, &rule.default_rule, &format!("{field}.default_rule"))?;
        if rule.starter_rules.len() > MAX_STARTER_RULES {
            return Err(invalid(format!("{field}.starter_rules"), format!("requires at most {MAX_STARTER_RULES} rules")));
        }
        let mut names = std::collections::BTreeSet::new();
        for (index, starter) in rule.starter_rules.iter().enumerate() {
            let at = format!("{field}.starter_rules.{index}");
            check_rule(&rule.schema, starter, &at)?;
            if !names.insert(starter.name.trim().to_lowercase()) {
                return Err(invalid(format!("{at}.name"), format!("rule {:?} is listed twice", starter.name.trim())));
            }
        }
    }
    Ok(())
}

/// A rule's name: 1 to [`MAX_RULE_NAME`] printable characters.
pub fn valid_rule_name(name: &str) -> bool {
    plain(name, MAX_RULE_NAME)
}

/// `Ok` when every value of `rule` is a declared field of `schema` and fits it.
pub fn check_values(schema: &Value, values: &Map<String, Value>, field: &str) -> Result<()> {
    let properties = schema.get("properties").and_then(Value::as_object);
    for (key, value) in values {
        let Some(property) = properties.and_then(|p| p.get(key)) else {
            return Err(invalid(format!("{field}.{key}"), "is not a field of this rule type"));
        };
        crate::input::check_input_field(key, property, value).map_err(|error| invalid(format!("{field}.{key}"), error.to_string()))?;
    }
    Ok(())
}

fn check_rule(schema: &Value, rule: &NamedRule, field: &str) -> Result<()> {
    if !valid_rule_name(&rule.name) {
        return Err(invalid(format!("{field}.name"), format!("requires 1..{MAX_RULE_NAME} printable characters")));
    }
    check_values(schema, &rule.values, &format!("{field}.values"))
}

fn refuse_annotations(schema: &Value, field: &str, depth: usize, steps: &mut usize) -> Result<()> {
    *steps += 1;
    if depth > 32 || *steps > 16384 {
        return Err(invalid(field, "is nested too deeply or too large"));
    }
    match schema {
        Value::Object(object) => {
            for (key, value) in object {
                if REFUSED.contains(&key.as_str()) {
                    return Err(invalid(
                        format!("{field}.{key}"),
                        "has no place in a rule: picks, handles, folder grants and rule pickers belong to entries",
                    ));
                }
                if key == "format" && value.as_str() == Some("directory") {
                    return Err(invalid(format!("{field}.format"), "a rule holds no folder"));
                }
                refuse_annotations(value, &format!("{field}.{key}"), depth + 1, steps)?;
            }
        }
        Value::Array(items) => {
            for item in items {
                refuse_annotations(item, field, depth + 1, steps)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Refuse an entry's rule pickers that name no declared rule type or sit on anything but a
/// top-level string property.
pub(crate) fn validate_pickers(schema: &Value, field: &str, rules: &BTreeMap<String, RuleType>) -> Result<()> {
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else { return Ok(()) };
    for (key, property) in properties {
        let Some(kind) = property.get(RULE) else { continue };
        let at = format!("{field}.properties.{key}.{RULE}");
        let Some(kind) = kind.as_str() else { return Err(invalid(at, "must name a rule type")) };
        if !rules.contains_key(kind) {
            return Err(invalid(at, format!("unknown rule type `{kind}`; declare it in runtime.rules")));
        }
        if property.get("type").and_then(Value::as_str) != Some("string") || property.get("enum").is_some() || property.get("oneOf").is_some() {
            return Err(invalid(at, "must be on a string property without enum or oneOf"));
        }
    }
    // Deeper down (a list item's field) a picker is refused, not ignored.
    for (key, property) in properties {
        if let Value::Object(object) = property {
            for (name, child) in object.iter().filter(|(name, _)| name.as_str() != RULE) {
                if contains_picker(child, 0) {
                    return Err(invalid(format!("{field}.properties.{key}.{name}"), format!("{RULE} belongs on a top-level property")));
                }
            }
        }
    }
    Ok(())
}

fn contains_picker(schema: &Value, depth: usize) -> bool {
    depth <= 32
        && match schema {
            Value::Object(object) => object.iter().any(|(key, value)| key == RULE || contains_picker(value, depth + 1)),
            Value::Array(items) => items.iter().any(|item| contains_picker(item, depth + 1)),
            _ => false,
        }
}
