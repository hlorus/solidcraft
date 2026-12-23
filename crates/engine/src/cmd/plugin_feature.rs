//! Features a plugin made (RFC 0002, phase 3; #20885): an installed plugin's entry run as one
//! feature of the timeline, which runs again when its input changes.
//!
//! `plugin.feature`, and `plugin.run` of an entry declared `feature`, run the entry as `plugin.run`
//! does and put a [`FeatureKind::Plugin`] row before what it made, keeping the entry and its input
//! ([`solidcraft_doc::PluginRun`]). After any other edit, [`rerun_changed`] runs the entry of every
//! feature a plugin made whose input names a parameter that edit changed, in the same undo step:
//! it removes the features, joints and components the last run made, runs the entry with the
//! timeline marker just after the row, and keeps what the run made in their place, with the ids
//! the last run's features had when they are as many of the same kinds, and its components the
//! ids the last run's components had. A run that fails leaves the output as it was and keeps the
//! reason on the row; the edit's reply names it.
//!
//! Prototype: the rebuild itself never runs plugin code; only edits do.

use std::collections::{BTreeMap, BTreeSet};
use std::mem::Discriminant;

use serde_json::Value;
use solidcraft_doc::{Document, FeatureKind, PluginRun};

use super::CommandSpec;
use crate::schema::plugin::{FeatureParams, FeatureResult};
use crate::{
    Result, Session, checked,
    params::bad,
    plugin,
    schema::{TypedContract, output_schema_for},
};

pub static COMMANDS: &[CommandSpec] = &[CommandSpec::new("plugin.feature", "Feature", checked!("plugin.feature", feature))
    .icon("play")
    .contract(&TypedContract::<FeatureParams>::new())
    .output(output_schema_for::<FeatureResult>)
    .params(
        "plugin: installed plugin id, entry, params?: the entry's input (strings in it may name design parameters), approval?: \
         the reviewed package hash (default: the installed one), name?: the feature's name, replace?: id of a feature a plugin \
         made, to make again with this input → {feature, features, joints?, components?, inputs?, result}: runs the entry as \
         plugin.run does and keeps it as one feature of the timeline, followed by what it made, that runs the entry again \
         whenever a parameter its input names changes, in that edit's undo step",
    )];

/// The ids of what a design holds that a run can make.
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
pub(crate) fn marker_anchor(doc: &Document) -> Option<Option<u64>> {
    doc.marker.map(|m| doc.features.get(m).map(|f| f.id))
}

pub(crate) fn restore_marker(doc: &mut Document, anchor: Option<Option<u64>>) {
    doc.marker = match anchor {
        None => None,
        Some(Some(id)) => doc.features.iter().position(|f| f.id == id),
        Some(None) => Some(doc.features.len()),
    };
}

/// Run the entry with the marker at `slot` (`None`: where it is); then the marker goes back.
fn run_at(s: &mut Session, run: &PluginRun, slot: Option<usize>) -> Result<(plugin::InstalledRun, Items)> {
    let anchor = marker_anchor(&s.doc);
    let before = items(&s.doc);
    if let Some(slot) = slot {
        s.doc_mut().marker = Some(slot.min(s.doc.features.len()));
    }
    let approval = Some(run.approval.as_str()).filter(|a| !a.is_empty());
    let result = plugin::run_installed(s, &run.plugin, &run.entry, &run.params, approval);
    restore_marker(s.doc_mut(), anchor);
    Ok((result?, before))
}

/// What a feature's last run made: its features' ids and kinds, in timeline order.
pub(crate) type Previous = Vec<(u64, Discriminant<FeatureKind>)>;

/// Remove what the feature `id` a plugin made, made; returns where its output starts (right
/// after the row) and what it was.
fn clear(s: &mut Session, id: u64) -> Result<(usize, Previous)> {
    let run = s.doc.plugin_run(id).cloned().ok_or_else(|| bad("plugin.feature", format!("feature {id} is not one a plugin made")))?;
    let previous: Previous =
        s.doc.features.iter().filter(|f| run.features.contains(&f.id)).map(|f| (f.id, std::mem::discriminant(&f.kind))).collect();
    let anchor = marker_anchor(&s.doc);
    super::joints::delete_joints(s.doc_mut(), &run.joints);
    let live: BTreeSet<u64> = s.doc.components.iter().map(|c| c.id).collect();
    let components: BTreeSet<u64> = run.components.iter().copied().filter(|c| live.contains(c)).collect();
    if !components.is_empty() {
        s.doc_mut().remove_component_trees(&components)?;
    }
    for (feature, _) in previous.iter().rev() {
        if s.doc.feature(*feature).is_some() {
            s.doc_mut().delete_feature(*feature)?;
        }
    }
    let anchor = anchor.map(|a| a.filter(|f| s.doc.feature(*f).is_some()));
    restore_marker(s.doc_mut(), anchor);
    let row = s.doc.feature_index(id).ok_or_else(|| bad("plugin.feature", "the feature went with its output"))?;
    Ok((row + 1, previous))
}

/// Give a run's features the ids the last run's features had, in order, when there are as many of
/// the same kinds: features made on the output name its faces and edges by those ids
/// (`F12:side`), and find them again. Returns the features' ids now.
pub(crate) fn keep_ids(doc: &mut Document, previous: &Previous, features: Vec<u64>) -> Vec<u64> {
    let kinds: Vec<Discriminant<FeatureKind>> = features.iter().filter_map(|id| doc.feature(*id)).map(|f| std::mem::discriminant(&f.kind)).collect();
    let same = kinds.len() == previous.len() && kinds.iter().zip(previous).all(|(k, (_, old))| k == old);
    if !same || previous.iter().any(|(old, _)| doc.feature(*old).is_some()) {
        return features;
    }
    let ids: BTreeMap<u64, u64> = features.iter().copied().zip(previous.iter().map(|(old, _)| *old)).collect();
    let names = BTreeMap::new();
    let bodies = BTreeMap::new();
    for f in doc.features.iter_mut().filter(|f| ids.contains_key(&f.id)) {
        f.id = ids[&f.id];
        f.kind.remap_refs(&ids, &names);
        for n in f.edge_names.iter_mut().chain(f.face_names.iter_mut()) {
            *n = solidcraft_doc::remap_topology(n, &ids, &bodies);
        }
    }
    features.iter().map(|id| ids[id]).collect()
}

/// Make the feature `id` a plugin made again from `run`: on failure the design is as before, and
/// the error is returned.
fn remake(s: &mut Session, id: u64, run: PluginRun) -> Result<Value> {
    let saved = s.doc.clone();
    let kept = kept_components(&s.doc, &run);
    // the new output goes where the old one was, whatever component is active now, authored in
    // its first placement (as making the component did): what it reads in the design, a face it
    // is made on, is placed the same way
    let active = (s.active_component, s.active_occurrence_path.clone());
    if let Some(home) = home(&s.doc, &run) {
        let path = (home != 0).then(|| s.doc.first_path(home));
        (s.active_component, s.active_occurrence_path) = (home, path);
    }
    let attempt = (|| {
        let (slot, previous) = clear(s, id)?;
        s.remade_components = kept;
        // the entry reads the design without its old output: no body of it is left to take a name
        s.evaluate_in_place();
        let (ran, before) = run_at(s, &run, Some(slot))?;
        let (features, joints, components) = made(&before, &s.doc);
        let features = keep_ids(s.doc_mut(), &previous, features);
        if let Some(r) = s.doc_mut().plugin_run_mut(id) {
            *r = PluginRun { approval: ran.approval, version: ran.version, features, joints, components, error: None, ..run };
        }
        follow_suppression(s);
        Ok(ran.result.result)
    })();
    s.remade_components.clear();
    (s.active_component, s.active_occurrence_path) = active;
    if attempt.is_err() {
        s.doc = saved;
    }
    attempt
}

/// The component the output of `run` was made in: that of its first feature, unless the run made
/// that component itself (it is made again with the rest).
fn home(doc: &Document, run: &PluginRun) -> Option<u64> {
    let component = doc.features.iter().find(|f| run.features.contains(&f.id))?.component;
    let exists = component == 0 || doc.components.iter().any(|c| c.id == component);
    (exists && !run.components.contains(&component)).then_some(component)
}

/// The components `run` made, each with its first placement, in the order they were made.
fn kept_components(doc: &Document, run: &PluginRun) -> Vec<(u64, u64)> {
    let mut kept: Vec<(u64, u64)> = run.components.iter().filter_map(|c| doc.occurrence_of(*c).map(|o| (*c, o.id))).collect();
    kept.sort_unstable();
    kept
}

/// Add a component placed once in `parent`, as `component.create` does. While a feature a plugin
/// made is made again, the component takes the id the next one its last run made had, and its
/// placement that one's, when they are free: what the plugin kept about its output
/// (`storage.set`) names them still, as it names the features, which keep their ids too.
pub(crate) fn add_component(s: &mut Session, name: Option<&str>, parent: u64) -> Result<u64> {
    let reuse = (!s.remade_components.is_empty())
        .then(|| s.remade_components.remove(0))
        .filter(|(c, o)| *o == c + 1 && !s.doc.components.iter().any(|x| x.id == *c) && !s.doc.occurrences.iter().any(|x| x.id == *c || x.id == *o));
    let Some((component, _)) = reuse else { return Ok(s.doc_mut().add_component(name, parent)?) };
    // a removed item's id is free: the counter hands it out once more, then goes on where it was
    let next = s.doc.next_id;
    s.doc_mut().next_id = component;
    let made = s.doc_mut().add_component(name, parent);
    let doc = s.doc_mut();
    doc.next_id = next.max(doc.next_id);
    Ok(made?)
}

/// The features a plugin's run made are suppressed with its row, and not without it.
fn follow_suppression(s: &mut Session) {
    let wanted: BTreeMap<u64, bool> = s
        .doc
        .plugin_features()
        .flat_map(|row| row.plugin_run().map(|r| r.features.iter().map(|f| (*f, row.suppressed)).collect::<Vec<_>>()).unwrap_or_default())
        .collect();
    if s.doc.features.iter().any(|f| wanted.get(&f.id).is_some_and(|w| *w != f.suppressed)) {
        for f in s.doc_mut().features.iter_mut() {
            if let Some(w) = wanted.get(&f.id) {
                f.suppressed = *w;
            }
        }
    }
}

/// After an edit: the features plugins made follow their rows' suppression, and those whose input
/// names a parameter that changed since `before`, or picks a rule that changed, run again, in
/// timeline order (a later one sees what an earlier one changed). A feature another one's run made
/// (a nested `plugin.feature`) is that run's to remake: when it needs to run again, the outermost
/// feature that made it runs instead, once, and what it remakes doesn't run again on its own. A
/// failed run keeps the feature's output and records why; returns what failed, with why.
pub(crate) fn rerun_changed(s: &mut Session, before: &Document) -> Result<Vec<String>> {
    follow_suppression(s);
    let rows: Vec<u64> = s.doc.plugin_features().filter(|f| !f.suppressed).map(|f| f.id).collect();
    let mut done: BTreeSet<u64> = BTreeSet::new();
    let mut failed = Vec::new();
    for id in rows {
        if done.contains(&id) {
            continue;
        }
        let changed = s.doc.changed_params(before);
        let Some(run) = s.doc.plugin_run(id).cloned() else { continue };
        // A rule its input picks can change too: its values, the parameters its numbers read, or
        // which rule is active (asked only when the rules or the parameters changed).
        let rules = (!changed.is_empty() || s.doc.plugin_rules != before.plugin_rules) && super::plugin_rules::rules_changed(s, before, &run);
        if !rules && !run.inputs().iter().any(|name| changed.contains(name)) {
            continue;
        }
        let top = outermost(&s.doc, id);
        if !done.insert(top) {
            continue;
        }
        let Some(run) = s.doc.plugin_run(top).cloned() else { continue };
        if let Err(e) = remake(s, top, run) {
            let name = s.doc.feature(top).map(|f| f.name.clone()).unwrap_or_default();
            failed.push(format!("`{name}` could not run again and keeps its last output: {e}"));
            if let Some(r) = s.doc_mut().plugin_run_mut(top) {
                r.error = Some(e.to_string());
            }
        }
        done.extend(nested(&s.doc, top));
    }
    Ok(failed)
}

/// The outermost feature a plugin made whose run made `id` (through nested runs), else `id`.
fn outermost(doc: &Document, mut id: u64) -> u64 {
    let mut seen = BTreeSet::from([id]);
    while let Some(owner) = doc.plugin_owner(id) {
        if !seen.insert(owner) {
            break;
        }
        id = owner;
    }
    id
}

/// The features plugins made that `id`'s run made, at any depth.
fn nested(doc: &Document, id: u64) -> BTreeSet<u64> {
    let mut out = BTreeSet::new();
    let mut pending = vec![id];
    while let Some(next) = pending.pop() {
        let Some(run) = doc.plugin_run(next) else { continue };
        for f in &run.features {
            if doc.plugin_run(*f).is_some() && out.insert(*f) {
                pending.push(*f);
            }
        }
    }
    out
}

fn feature(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "plugin.feature";
    let p: FeatureParams = serde_json::from_value(p.clone()).map_err(|e| bad(cmd, e.to_string()))?;
    let out = make(s, &p.plugin, &p.entry, &p.params, p.approval, p.name, p.replace)?;
    serde_json::to_value(out).map_err(|e| bad(cmd, e.to_string()))
}

/// Run `entry` of the installed `plugin` as a feature of the timeline (or, with `replace`, make the
/// feature a plugin made with that id again with this input): `plugin.feature`, and `plugin.run`
/// of an entry declared `feature`.
pub(crate) fn make(
    s: &mut Session,
    plugin: &str,
    entry: &str,
    params: &Value,
    approval: Option<String>,
    name: Option<String>,
    replace: Option<u64>,
) -> Result<FeatureResult> {
    let cmd = "plugin.feature";
    let run = PluginRun {
        plugin: plugin.to_string(),
        entry: entry.to_string(),
        params: params.clone(),
        approval: approval.unwrap_or_default(),
        ..Default::default()
    };
    let (id, result) = match replace {
        Some(id) => {
            let old = s.doc.plugin_run(id).cloned().ok_or_else(|| bad(cmd, format!("feature {id} is not one a plugin made")))?;
            let result = remake(s, id, PluginRun { features: old.features, joints: old.joints, components: old.components, ..run })?;
            (id, result)
        }
        None => {
            let (ran, before) = run_at(s, &run, None)?;
            let (features, joints, components) = made(&before, &s.doc);
            let Some(first) = features.first().and_then(|f| s.doc.feature_index(*f)) else {
                return Err(bad(cmd, "the entry made no features"));
            };
            let (approval, version, result) = (ran.approval, ran.version, ran.result.result);
            let kind = FeatureKind::Plugin { run: PluginRun { approval, version, features, joints, components, ..run } };
            // the entry's title ("Gear"), as its command is called
            let name = name.unwrap_or(ran.title);
            // a name another feature has: "Gear 2", "Gear 3"...
            let free = (1..).map(|k| if k == 1 { name.clone() } else { format!("{name} {k}") }).find(|n| s.doc.find_feature(n).is_none());
            let id = match s.doc_mut().add_feature(kind.clone(), free.as_deref()) {
                Ok(id) => id,
                Err(_) => s.doc_mut().add_feature(kind, None)?,
            };
            // the row goes before what its run made
            let doc = s.doc_mut();
            if let Some(at) = doc.feature_index(id) {
                let row = doc.features.remove(at);
                doc.features.insert(first.min(doc.features.len()), row);
            }
            (id, result)
        }
    };
    let run = s.doc.plugin_run(id).cloned().ok_or_else(|| bad(cmd, "the feature was not kept"))?;
    let params: BTreeSet<String> = s.doc.param_values().0.into_keys().collect();
    Ok(FeatureResult {
        feature: id,
        inputs: run.inputs().into_iter().filter(|n| params.contains(n)).collect(),
        features: run.features,
        joints: run.joints,
        components: run.components,
        result,
        param_warnings: vec![],
    })
}
