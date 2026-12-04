//! Plugin features (RFC 0002, phase 3; #20885): a timeline folder that a plugin entry made, kept
//! with the entry and the input it ran with, so the engine runs the entry again when that input
//! changes and replaces what the folder holds.
//!
//! The folder is an ordinary [`TimelineGroup`](crate::TimelineGroup): what the entry made (features,
//! the joints it put in the folder) builds like any other feature, with or without the plugin, so
//! a design always opens and rebuilds; a run that can't happen leaves the last output as it is.
//! Components the entry made are listed here, since a folder can't hold them.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{Document, expr};

/// A plugin entry's run that the engine repeats when its input changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginFeature {
    /// The timeline folder holding the run's features and joints.
    pub folder: u64,
    /// The installed plugin's id and the entry that ran.
    pub plugin: String,
    pub entry: String,
    /// The entry's input, as it was given. Strings in it may name design parameters: a change to
    /// one of those runs the entry again.
    #[serde(default)]
    pub params: serde_json::Value,
    /// The package (manifest and component) the entry ran from: a run again needs the same one.
    pub approval: String,
    /// The plugin's version then, for the user's information.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// Components the run made, removed with its output.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<u64>,
    /// Why the last run again failed: the folder keeps the output before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl PluginFeature {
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

impl Document {
    /// The plugin feature a timeline folder is, if it is one.
    pub fn plugin_feature(&self, folder: u64) -> Option<&PluginFeature> {
        self.plugin_features.iter().find(|f| f.folder == folder)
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

    /// Forget plugin features whose folder is gone (deleted, or never saved with the design).
    pub fn drop_orphan_plugin_features(&mut self) {
        let folders: BTreeSet<u64> = self.timeline_groups.iter().map(|g| g.id).collect();
        self.plugin_features.retain(|f| folders.contains(&f.folder));
    }
}
