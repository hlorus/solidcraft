//! Features a plugin made (RFC 0002, phase 3; #20885): a [`FeatureKind::Plugin`] row keeps a
//! plugin's entry and the input it ran with; what the run made follows it in the timeline as
//! ordinary features (listed on the row), and the engine runs the entry again when that input
//! changes, putting the new run's features in their place.
//!
//! The features the run made build like any other, with or without the plugin, so a design
//! always opens and rebuilds; a run that can't happen leaves the last output as it is. The row
//! itself builds nothing.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{Document, Feature, FeatureKind, expr};

/// A plugin entry's run, as its [`FeatureKind::Plugin`] row keeps it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, solidcraft_derive::Walk)]
pub struct PluginRun {
    /// The installed plugin's id and the entry that ran.
    pub plugin: String,
    pub entry: String,
    /// The entry's input, as it was given. Strings in it may name design parameters: a change to
    /// one of those runs the entry again.
    #[serde(default)]
    pub params: serde_json::Value,
    /// The package (manifest and component) the entry ran from: a run again needs the same one.
    #[serde(default)]
    pub approval: String,
    /// The plugin's version then, for the user's information.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// What the run made: the features that follow the row, its joints and components.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joints: Vec<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<u64>,
    /// Why the last run again failed: the features stay those of the run before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl PluginRun {
    /// The names its input's strings refer to (parameters among them).
    pub fn inputs(&self) -> BTreeSet<String> {
        fn walk(v: &serde_json::Value, out: &mut BTreeSet<String>) {
            match v {
                serde_json::Value::String(s) => out.extend(expr::references(s)),
                serde_json::Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
                serde_json::Value::Object(o) => o.values().for_each(|v| walk(v, out)),
                _ => {}
            }
        }
        let mut out = BTreeSet::new();
        walk(&self.params, &mut out);
        out
    }
}

impl Feature {
    /// The run of a feature a plugin made.
    pub fn plugin_run(&self) -> Option<&PluginRun> {
        match &self.kind {
            FeatureKind::Plugin { run } => Some(run),
            _ => None,
        }
    }
}

impl Document {
    /// The features plugins made, in timeline order.
    pub fn plugin_features(&self) -> impl Iterator<Item = &Feature> {
        self.features.iter().filter(|f| matches!(f.kind, FeatureKind::Plugin { .. }))
    }

    /// The run of the feature a plugin made, by its id.
    pub fn plugin_run(&self, id: u64) -> Option<&PluginRun> {
        self.feature(id).and_then(Feature::plugin_run)
    }

    pub fn plugin_run_mut(&mut self, id: u64) -> Option<&mut PluginRun> {
        match self.features.iter_mut().find(|f| f.id == id).map(|f| &mut f.kind) {
            Some(FeatureKind::Plugin { run }) => Some(run),
            _ => None,
        }
    }

    /// The feature a plugin made that `feature` is part of.
    pub fn plugin_owner(&self, feature: u64) -> Option<u64> {
        self.plugin_features().find(|f| f.plugin_run().is_some_and(|r| r.features.contains(&feature))).map(|f| f.id)
    }

    /// The parameters whose value or error differs from `before`'s, and those either has alone.
    pub fn changed_params(&self, before: &Document) -> BTreeSet<String> {
        let (now, now_err) = self.param_values();
        let (then, then_err) = before.param_values();
        let names: BTreeSet<&String> = now.keys().chain(then.keys()).chain(now_err.keys()).chain(then_err.keys()).collect();
        names
            .into_iter()
            .filter(|name| now.get(*name) != then.get(*name) || now_err.get(*name) != then_err.get(*name))
            .cloned()
            .collect()
    }
}
