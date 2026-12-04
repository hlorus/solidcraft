//! Plugin features (RFC 0002, phase 3; #20885): an installed plugin's entry run as a timeline
//! folder that remembers the entry and its input, and runs again when that input changes.
//!
//! `plugin.feature` runs the entry as `plugin.run` does and puts what it made into a new folder
//! ([`solidcraft_doc::PluginFeature`]). After any other edit, [`rerun_changed`] runs the entry of
//! every plugin feature whose input names a parameter that edit changed, in the same undo step:
//! it removes the folder's features, joints and components, runs the entry with the timeline
//! marker at the folder's place, and puts what the run made into the folder. A run that fails
//! leaves the output as it was and keeps the reason on the plugin feature.
//!
//! Prototype: the rebuild itself never runs plugin code; only edits do.

use std::collections::BTreeSet;

use serde_json::Value;
use solidcraft_doc::{Document, PluginFeature};

use super::CommandSpec;
use crate::schema::plugin::{FeatureParams, FeatureResult};
use crate::{
    Result, Session, checked,
    params::bad,
    plugin,
    schema::{TypedContract, output_schema_for},
};

pub static COMMANDS: &[CommandSpec] = &[CommandSpec::new("plugin.feature", "Plugin Feature", checked!("plugin.feature", feature))
    .icon("play")
    .contract(&TypedContract::<FeatureParams>::new())
    .output(output_schema_for::<FeatureResult>)
    .params(
        "plugin: installed plugin id, entry, params?: the entry's input (strings in it may name design parameters), approval?: \
         the reviewed package hash (default: the installed one), name?: the folder's name, replace?: folder id of a plugin \
         feature to make again with this input → {folder, features, joints?, components?, inputs?, result}: runs the entry as \
         plugin.run does and keeps what it made in a timeline folder that runs the entry again whenever a parameter its input \
         names changes, in that edit's undo step",
    )];

/// The ids of what a design holds that a run can make.
#[derive(Default)]
struct Items {
    features: BTreeSet<u64>,
    joints: BTreeSet<u64>,
    components: BTreeSet<u64>,
}

fn items(doc: &Document) -> Items {
    Items {
        features: doc.features.iter().map(|f| f.id).collect(),
        joints: doc.assembly.joints.iter().map(|j| j.id).collect(),
        components: doc.components.iter().map(|c| c.id).collect(),
    }
}

/// What a run made: (features in timeline order, joints, components).
fn made(before: &Items, doc: &Document) -> (Vec<u64>, Vec<u64>, Vec<u64>) {
    let features = doc.features.iter().map(|f| f.id).filter(|id| !before.features.contains(id)).collect();
    let joints = doc.assembly.joints.iter().map(|j| j.id).filter(|id| !before.joints.contains(id)).collect();
    let components = doc.components.iter().map(|c| c.id).filter(|id| !before.components.contains(id)).collect();
    (features, joints, components)
}

/// The marker as the feature it stands before (`Some(None)`: after the last one, `None`: no
/// marker), so it can be put back after features before it were removed or added.
fn marker_anchor(doc: &Document) -> Option<Option<u64>> {
    doc.marker.map(|m| doc.features.get(m).map(|f| f.id))
}

fn restore_marker(doc: &mut Document, anchor: Option<Option<u64>>) {
    doc.marker = match anchor {
        None => None,
        Some(Some(id)) => doc.features.iter().position(|f| f.id == id),
        Some(None) => Some(doc.features.len()),
    };
}

/// Run the entry with the marker at `slot` (`None`: where it is); then the marker goes back.
fn run_at(s: &mut Session, f: &PluginFeature, slot: Option<usize>) -> Result<(String, String, Value, Items)> {
    let anchor = marker_anchor(&s.doc);
    let before = items(&s.doc);
    if let Some(slot) = slot {
        s.doc_mut().marker = Some(slot.min(s.doc.features.len()));
    }
    let run = plugin::run_installed(s, &f.plugin, &f.entry, &f.params, Some(&f.approval).filter(|a| !a.is_empty()).map(String::as_str));
    restore_marker(s.doc_mut(), anchor);
    let (approval, version, run) = run?;
    Ok((approval, version, run.result, before))
}

/// Remove what the plugin feature in `folder` made; returns where its features began.
fn clear(s: &mut Session, folder: u64) -> Result<Option<usize>> {
    let group = s.doc.timeline_groups.iter().find(|g| g.id == folder).cloned().ok_or_else(|| bad("plugin.feature", "no such folder"))?;
    let components: BTreeSet<u64> = s.doc.plugin_feature(folder).map(|f| f.components.iter().copied().collect()).unwrap_or_default();
    let slot = group.features.iter().filter_map(|id| s.doc.features.iter().position(|f| f.id == *id)).min();
    let anchor = marker_anchor(&s.doc);
    super::joints::delete_joints(s.doc_mut(), &group.joints);
    let live: BTreeSet<u64> = s.doc.components.iter().map(|c| c.id).collect();
    let components: BTreeSet<u64> = components.intersection(&live).copied().collect();
    if !components.is_empty() {
        s.doc_mut().remove_component_trees(&components)?;
    }
    for id in group.features.iter().rev() {
        if s.doc.features.iter().any(|f| f.id == *id) {
            s.doc_mut().delete_feature(*id)?;
        }
    }
    // the folder stays, empty, until the run fills it again
    if let Some(g) = s.doc_mut().timeline_groups.iter_mut().find(|g| g.id == folder) {
        g.features.clear();
        g.joints.clear();
    }
    let anchor = anchor.map(|a| a.filter(|id| s.doc.features.iter().any(|f| f.id == *id)));
    restore_marker(s.doc_mut(), anchor);
    Ok(slot)
}

/// Fill `folder` with what a run made and record it on its plugin feature.
fn fill(s: &mut Session, folder: u64, f: PluginFeature, made: (Vec<u64>, Vec<u64>, Vec<u64>)) {
    let (features, joints, components) = made;
    let doc = s.doc_mut();
    for g in doc.timeline_groups.iter_mut() {
        g.features.retain(|id| !features.contains(id));
        g.joints.retain(|id| !joints.contains(id));
    }
    if let Some(g) = doc.timeline_groups.iter_mut().find(|g| g.id == folder) {
        g.features = features;
        g.joints = joints;
    }
    let record = PluginFeature { components, ..f };
    match doc.plugin_features.iter_mut().find(|p| p.folder == folder) {
        Some(p) => *p = record,
        None => doc.plugin_features.push(record),
    }
}

/// Make the plugin feature in `folder` again from `f`: on failure the design is as before, and
/// the error is returned.
fn remake(s: &mut Session, folder: u64, f: PluginFeature) -> Result<Value> {
    let saved = s.doc.clone();
    let attempt = (|| {
        let slot = clear(s, folder)?;
        let (approval, version, result, before) = run_at(s, &f, slot)?;
        let made = made(&before, &s.doc);
        fill(s, folder, PluginFeature { approval, version, error: None, ..f.clone() }, made);
        Ok(result)
    })();
    if attempt.is_err() {
        s.doc = saved;
    }
    attempt
}

/// Run again every plugin feature whose input names a parameter that changed since `before`,
/// in timeline order (a later one sees what an earlier one changed). A failed run keeps the
/// feature's output and records why.
pub(crate) fn rerun_changed(s: &mut Session, before: &Document) -> Result<()> {
    if s.doc.plugin_features.iter().any(|f| s.doc.timeline_groups.iter().all(|g| g.id != f.folder)) {
        s.doc_mut().drop_orphan_plugin_features();
    }
    let position = |doc: &Document, folder: u64| {
        let group = doc.timeline_groups.iter().find(|g| g.id == folder);
        group.and_then(|g| g.features.iter().filter_map(|id| doc.features.iter().position(|f| f.id == *id)).min()).unwrap_or(usize::MAX)
    };
    let mut folders: Vec<u64> = s.doc.plugin_features.iter().map(|f| f.folder).collect();
    folders.sort_by_key(|folder| position(&s.doc, *folder));
    for folder in folders {
        let changed = s.doc.changed_params(before);
        let Some(f) = s.doc.plugin_feature(folder).cloned() else { continue };
        if !f.inputs().iter().any(|name| changed.contains(name)) {
            continue;
        }
        if let Err(e) = remake(s, folder, f) {
            if let Some(p) = s.doc_mut().plugin_features.iter_mut().find(|p| p.folder == folder) {
                p.error = Some(e.to_string());
            }
        }
    }
    Ok(())
}

fn feature(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "plugin.feature";
    let p: FeatureParams = serde_json::from_value(p.clone()).map_err(|e| bad(cmd, e.to_string()))?;
    let record = PluginFeature {
        folder: 0,
        plugin: p.plugin.clone(),
        entry: p.entry.clone(),
        params: p.params.clone(),
        approval: p.approval.clone().unwrap_or_default(),
        version: String::new(),
        components: Vec::new(),
        error: None,
    };
    let (folder, result) = match p.replace {
        Some(folder) => {
            let old = s.doc.plugin_feature(folder).cloned().ok_or_else(|| bad(cmd, format!("folder {folder} is not a plugin feature")))?;
            let result = remake(s, folder, PluginFeature { folder, components: old.components, ..record })?;
            (folder, result)
        }
        None => {
            let (approval, version, result, before) = run_at(s, &record, None)?;
            let made = made(&before, &s.doc);
            if made.0.is_empty() {
                return Err(bad(cmd, "the entry made no features: a plugin feature is the timeline folder holding them"));
            }
            let name = p.name.clone().unwrap_or_else(|| format!("{} {}", p.plugin, p.entry));
            let folder = super::edit::new_folder(s, &name, made.0.clone(), made.1.clone(), None, cmd)?;
            fill(s, folder, PluginFeature { folder, approval, version, ..record }, made);
            (folder, result)
        }
    };
    let f = s.doc.plugin_feature(folder).cloned().ok_or_else(|| bad(cmd, "the plugin feature was not kept"))?;
    let group = s.doc.timeline_groups.iter().find(|g| g.id == folder).cloned().unwrap_or_default();
    let params: BTreeSet<String> = s.doc.param_values().0.into_keys().collect();
    let out = FeatureResult {
        folder,
        features: group.features,
        joints: group.joints,
        components: f.components.clone(),
        inputs: f.inputs().into_iter().filter(|n| params.contains(n)).collect(),
        result,
        param_warnings: vec![],
    };
    serde_json::to_value(out).map_err(|e| bad(cmd, e.to_string()))
}
