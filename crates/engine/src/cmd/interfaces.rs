//! Part interfaces (prototype; [`solidcraft_doc::interfaces`]): a part says where it meets the
//! parts around it and what they must have there, and placing it against them makes that.
//!
//! `interface.define` keeps an interface on a component: a frame (a point and an axis, or a named
//! joint origin) and its imprints, each a hole, a seat, a sink or a keep-out given as `solid.hole`'s
//! own parameters. `interface.place` puts one occurrence's interface against target bodies: it
//! drills each imprint's hole into the bodies named for it, in the design's frame, and keeps a
//! [`FeatureKind::Imprint`] row before the holes. After any other edit, [`follow`] works out again
//! what each row's holes would be made with (where the part now is, and the values of its
//! interface) and makes them again where that differs, in the same undo step, keeping their ids.
//! The holes cut the target's own definition, as any hole in it does.
//!
//! Prototype: the rebuild itself never makes holes; only edits do.

use std::collections::{BTreeMap, BTreeSet};

use cad_values::Vec3;
use serde::Deserialize;
use serde_json::{Value, json};
use solidcraft_doc::expr::Kind;
use solidcraft_doc::joints::JointOrigin;
use solidcraft_doc::{Document, FaceSide, FeatureKind, Imprint, ImprintKind, ImprintRun, Interface, ModelState};
use solidcraft_geom::prelude::*;

use super::CommandSpec;
use super::plugin_feature::{Previous, keep_ids, marker_anchor, restore_marker};
use crate::{Result, Session, params::bad};

pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec::new("interface.define", "Define Interface", define).icon("hole").at("SOLID", "ASSEMBLE").params(
        "name; component?: id or name (default: the active one; 0 or root: the design itself); at?: [x,y,z] lengths or \
         length expressions (default the origin), axis?: [x,y,z] numbers or expressions without a unit (default +z), both \
         in the component's coordinates | origin?: a joint origin's name, on the component's part (its frame); imprints: \
         [{name, kind?: hole|seat|sink|keepout (default hole), start?: length along the axis from the point where it \
         starts (default 0), end?: length along the axis where it ends (then it cuts exactly from start to end, \
         no depth; a sink also into a target its axis misses but its side reaches), against?: bool (goes against the axis), open?: bool (a sink with an end: cut on without end out of \
         each target it overlaps, by that target's nearer face along the axis), flip?: bool (an open sink: by the \
         farther face instead), at_face?: near|far (its entry is where its axis crosses each target's nearer or farther face \
         along the axis, against it with against: start and end measure from there, positive into the target; a target its \
         axis crosses no face of is left out, and interface.check says so), hole: solid.hole's parameters without position, \
         direction and targets: diameter | thread | clearance (fit?), head?, type?, cb_diameter?, cb_depth?, \
         cs_diameter?, cs_angle?, depth? (default through), …; strings may be expressions of the design's parameters; \
         kind turned instead: section: [[r, w], …] (radius from the axis and depth into the target from the entry, at start \
         along the axis or on at_face: numbers in mm or length expressions; the first radius above zero), arcs?: [{through: \
         [r, w], between: [i, i+1]}] (round segments of the section): closed along the axis, turned about it and cut out \
         of each target; no hole}]; \
         depth?: length a placing command sets the frame into the body the part goes into by default; \
         each imprint's into?: seat|next (the body the part sits in, or the next one along the axis: for placing commands; \
         the engine reads neither); delete?: bool → {interface}: keeps the interface on the component, replacing the one of that name",
    ),
    CommandSpec::new("interface.list", "Interfaces", list)
        .noundo()
        .params("component?: id or name → {interfaces}: the design's part interfaces (of that component)"),
    CommandSpec::new("interface.place", "Place Interface", place).icon("hole").at("SOLID", "ASSEMBLE").params(
        "part: occurrence id, or the name or id of a component placed once (0 or root: the design itself); interface: \
         its name; targets: [bodies] (every imprint into these) | {imprint name: [bodies]}; name?; feature?: an imprint \
         row's id, to change that row (not its name) (its part, interface and targets) instead of adding one → {feature, features, notes?}: \
         drills each imprint into its bodies where the part's interface is, and keeps a row before the holes that makes \
         them again whenever the part moves or the values of its interface change, in that edit's undo step; notes: the \
         targets an imprint on a face cut nothing in (its axis crosses none of their faces), and those a room (a sink from \
         its start to its end) found already open along its axis (its span in a hole already there), as interface.check \
         gives them: such a placement is kept and cuts there once that changes; one whose imprints miss every target is refused",
    ),
    CommandSpec::new("interface.check", "Check Keep-outs", check).noundo().params(
        "part?: occurrence id, or the name or id of a component placed once (default: every placed part with \
         interfaces) → {clashes: [{part, interface, imprint, body, volume}], notes: [{part, interface, imprint, body, note}]}: \
         the bodies of other parts that take room a keep-out of the part's interfaces keeps (a cylinder its diameter wide \
         and its depth long, from its start along or against the axis), each body where its part is first placed; notes: \
         the targets of placed interfaces nothing is cut in, because the axis crosses no face of them for an imprint on a \
         face, and the placements that could not make their holes again, with why",
    ),
];

#[derive(Deserialize)]
struct DefineParams {
    name: String,
    #[serde(default)]
    component: Option<Value>,
    #[serde(default)]
    at: Option<[Value; 3]>,
    #[serde(default)]
    axis: Option<[Value; 3]>,
    #[serde(default)]
    origin: Option<String>,
    #[serde(default)]
    depth: Option<Value>,
    #[serde(default)]
    imprints: Vec<Imprint>,
    #[serde(default)]
    delete: bool,
}

#[derive(Deserialize)]
struct PlaceParams {
    part: Value,
    interface: String,
    targets: Value,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    feature: Option<u64>,
}

/// `solid.hole`'s parameters an imprint may not give: the interface places it.
const PLACED: &[&str] = &["position", "direction", "targets", "participants", "sketch", "points", "single", "flip", "name", "from_position"];

fn key(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn component(doc: &Document, v: Option<&Value>, default: u64, cmd: &str) -> Result<u64> {
    match v {
        None | Some(Value::Null) => Ok(default),
        Some(v) => {
            let k = key(v);
            doc.resolve_component(&k).map_err(|e| bad(cmd, e.to_string()))?.ok_or_else(|| bad(cmd, format!("no component `{k}`")))
        }
    }
}

/// An expression as text: a number is a length in mm (`unit`) or a plain number.
fn expr_text(v: &Value, unit: &str, what: &str, cmd: &str) -> Result<String> {
    match v {
        Value::String(s) => Ok(s.clone()),
        Value::Number(n) if unit.is_empty() => Ok(n.to_string()),
        Value::Number(n) => Ok(format!("{n} {unit}")),
        _ => Err(bad(cmd, format!("`{what}` must be numbers or expressions"))),
    }
}

fn define(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "interface.define";
    let p: DefineParams = serde_json::from_value(p.clone()).map_err(|e| bad(cmd, e.to_string()))?;
    let name = p.name.trim().to_string();
    if name.is_empty() {
        return Err(bad(cmd, "an interface needs a name"));
    }
    let comp = component(&s.doc, p.component.as_ref(), s.active_component, cmd)?;
    if p.delete {
        if s.doc.interface(comp, &name).is_none() {
            return Err(bad(cmd, format!("no interface `{name}` on that component")));
        }
        s.doc_mut().interfaces.retain(|i| !(i.component == comp && i.name == name));
        return Ok(json!({"interface": null}));
    }
    let three = |v: &Option<[Value; 3]>, unit: &str, what: &str, default: [&str; 3]| -> Result<[String; 3]> {
        match v {
            None => Ok(default.map(str::to_string)),
            Some([x, y, z]) => Ok([expr_text(x, unit, what, cmd)?, expr_text(y, unit, what, cmd)?, expr_text(z, unit, what, cmd)?]),
        }
    };
    let at = three(&p.at, "mm", "at", ["0 mm", "0 mm", "0 mm"])?;
    let axis = three(&p.axis, "", "axis", ["0", "0", "1"])?;
    if p.origin.is_none() {
        for e in &at {
            s.doc.eval(e, Kind::Length).map_err(|why| bad(cmd, format!("`at`: {why}")))?;
        }
        let v: Vec<f64> =
            axis.iter().map(|e| s.doc.eval(e, Kind::Unitless).map_err(|why| bad(cmd, format!("`axis`: {why}")))).collect::<Result<_>>()?;
        if v.iter().map(|c| c * c).sum::<f64>() < 1e-18 {
            return Err(bad(cmd, "`axis` must not be zero"));
        }
    }
    if let Some(o) = &p.origin
        && !s.doc.assembly.origins.iter().any(|n| &n.name == o)
    {
        return Err(bad(cmd, format!("no joint origin `{o}`")));
    }
    if p.imprints.is_empty() {
        return Err(bad(cmd, "an interface needs imprints"));
    }
    let mut seen = BTreeSet::new();
    for i in &p.imprints {
        if i.name.trim().is_empty() || !seen.insert(i.name.clone()) {
            return Err(bad(cmd, format!("each imprint needs a name of its own (`{}`)", i.name)));
        }
        if let Some(into) = &i.into
            && into != "seat"
            && into != "next"
        {
            return Err(bad(cmd, format!("imprint `{}`: `into` is seat or next", i.name)));
        }
        if let Some(k) = PLACED.iter().find(|k| i.hole.contains_key(**k)) {
            return Err(bad(cmd, format!("imprint `{}`: the interface gives `{k}`", i.name)));
        }
        let turned = i.kind == ImprintKind::Turned;
        if turned {
            turned_section(&s.doc, i).map_err(|why| bad(cmd, format!("imprint `{}`: {why}", i.name)))?;
            if !i.hole.is_empty() || i.end.is_some() {
                return Err(bad(cmd, format!("imprint `{}`: a turned imprint's section is its size: leave out `hole` and `end`", i.name)));
            }
        } else if !i.section.is_empty() || !i.arcs.is_empty() {
            return Err(bad(cmd, format!("imprint `{}`: `section` and `arcs` are a turned imprint's (kind turned)", i.name)));
        }
        if i.at_face.is_some() && i.kind == ImprintKind::Keepout {
            return Err(bad(cmd, format!("keep-out `{}`: `at_face` is for an imprint that cuts", i.name)));
        }
        let sized = turned || ["diameter", "thread", "clearance"].iter().any(|k| i.hole.contains_key(*k));
        if !sized || (i.kind == ImprintKind::Keepout && !i.hole.contains_key("diameter")) {
            return Err(bad(cmd, format!("imprint `{}` needs a diameter, a thread or a clearance (a keep-out: a diameter)", i.name)));
        }
        if i.kind == ImprintKind::Keepout && !i.hole.contains_key("depth") && i.end.is_none() {
            return Err(bad(cmd, format!("keep-out `{}` needs a depth or an end (how long its room is)", i.name)));
        }
        if i.open && !(i.kind == ImprintKind::Sink && i.end.is_some()) {
            return Err(bad(cmd, format!("imprint `{}`: `open` is for a sink from its start to its end", i.name)));
        }
        if i.flip && !i.open {
            return Err(bad(cmd, format!("imprint `{}`: `flip` turns an open sink the other way: give `open` too", i.name)));
        }
        if i.end.is_some() && ["depth", "to"].iter().any(|k| i.hole.contains_key(*k)) {
            return Err(bad(cmd, format!("imprint `{}`: an end gives its length: leave out `depth`", i.name)));
        }
        for (what, e) in [("start", &i.start), ("end", &i.end)] {
            if let Some(e) = e {
                s.doc.eval(e, Kind::Length).map_err(|why| bad(cmd, format!("imprint `{}`: `{what}`: {why}", i.name)))?;
            }
        }
    }
    let depth = match &p.depth {
        None | Some(Value::Null) => None,
        Some(v) => {
            let e = expr_text(v, "mm", "depth", cmd)?;
            s.doc.eval(&e, Kind::Length).map_err(|why| bad(cmd, format!("`depth`: {why}")))?;
            Some(e)
        }
    };
    let interface = Interface { name: name.clone(), component: comp, at, axis, origin: p.origin, depth, imprints: p.imprints };
    let doc = s.doc_mut();
    match doc.interfaces.iter_mut().find(|i| i.component == comp && i.name == name) {
        Some(old) => *old = interface.clone(),
        None => doc.interfaces.push(interface.clone()),
    }
    Ok(json!({"interface": interface}))
}

fn list(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "interface.list";
    let comp = match p.get("component") {
        None | Some(Value::Null) => None,
        v => Some(component(&s.doc, v, 0, cmd)?),
    };
    let mut interfaces: Vec<Value> = s.doc.interfaces.iter().filter(|i| comp.is_none_or(|c| i.component == c)).map(|i| json!(i)).collect();
    // a linked design's own, as the link builds it
    let linked: Vec<u64> = s.doc.links.keys().copied().filter(|c| comp.is_none_or(|k| k == *c)).collect();
    for c in linked.into_iter().filter(|c| !s.doc.interfaces.iter().any(|i| i.component == *c)) {
        for mut i in interfaces_of(s, &s.doc, c).map_err(|why| bad(cmd, why))? {
            i.component = c;
            let mut v = json!(i);
            v["linked"] = json!(true);
            interfaces.push(v);
        }
    }
    Ok(json!({"interfaces": interfaces}))
}

/// The occurrence `part` names: an occurrence id, or a component placed once.
fn part_occurrence(doc: &Document, v: &Value, cmd: &str) -> Result<u64> {
    if let Some(id) = v.as_u64()
        && (id == 0 || doc.occurrences.iter().any(|o| o.id == id))
    {
        return Ok(id);
    }
    let comp = component(doc, Some(v), 0, cmd)?;
    if comp == 0 {
        return Ok(0);
    }
    let placed: Vec<u64> = doc.occurrences.iter().filter(|o| o.component == comp).map(|o| o.id).collect();
    match placed.as_slice() {
        [one] => Ok(*one),
        [] => Err(bad(cmd, "that component is not placed")),
        _ => Err(bad(cmd, "that component is placed more than once: give the occurrence id")),
    }
}

fn component_of(doc: &Document, occurrence: u64) -> Option<u64> {
    if occurrence == 0 { Some(0) } else { doc.occurrences.iter().find(|o| o.id == occurrence).map(|o| o.component) }
}

/// An interface as its holes are worked out from: its frame in its part's coordinates and its
/// imprints, each with where it starts along the axis. A linked part's comes from its design
/// file, with the values the link builds it with, and its imprints' sizes are numbers then.
struct Resolved {
    name: String,
    at: Vec3,
    axis: Vec3,
    /// Each imprint, where it starts along the axis and where it ends when it gives an end.
    imprints: Vec<(Imprint, f64, Option<f64>)>,
}

/// `solid.hole`'s parameters that are lengths, and angles: what a linked part's values come to.
const LENGTHS: &[&str] = &["diameter", "depth", "cb_diameter", "cb_depth", "cs_diameter", "head_gap", "thread_depth", "head_clearance", "bridge"];
const ANGLES: &[&str] = &["cs_angle", "tip_angle"];

/// `iface` with its values read in `doc`; with `numbers`, its imprints' sizes too.
fn resolve_in(doc: &Document, iface: &Interface, numbers: bool) -> std::result::Result<Resolved, String> {
    let v = |e: &String, k: Kind| doc.eval(e, k).map_err(|why| format!("interface `{}`: {why}", iface.name));
    let [x, y, z] = &iface.at;
    let [i, j, k] = &iface.axis;
    let at = Vec3::new(v(x, Kind::Length)?, v(y, Kind::Length)?, v(z, Kind::Length)?);
    let axis = Vec3::new(v(i, Kind::Unitless)?, v(j, Kind::Unitless)?, v(k, Kind::Unitless)?);
    let mut imprints = Vec::new();
    for imprint in &iface.imprints {
        let start = match &imprint.start {
            Some(e) => doc.eval(e, Kind::Length).map_err(|why| format!("imprint `{}`: `start`: {why}", imprint.name))?,
            None => 0.0,
        };
        let mut imprint = imprint.clone();
        if numbers {
            for (key, value) in imprint.hole.iter_mut() {
                let kind = if LENGTHS.contains(&key.as_str()) {
                    Kind::Length
                } else if ANGLES.contains(&key.as_str()) {
                    Kind::Angle
                } else {
                    continue;
                };
                if let Value::String(e) = value {
                    let n = doc.eval(e, kind).map_err(|why| format!("imprint `{}`: `{key}`: {why}", imprint.name))?;
                    *value = json!(tidy(if kind == Kind::Angle { n.to_degrees() } else { n }));
                }
            }
            let name = imprint.name.clone();
            for value in imprint.section.iter_mut().flatten().chain(imprint.arcs.iter_mut().flat_map(|a| a.through.iter_mut())) {
                let n = length(doc, Some(&*value), "section").map_err(|why| format!("imprint `{name}`: {why}"))?;
                *value = json!(tidy(n));
            }
        }
        let end = match &imprint.end {
            Some(e) => Some(doc.eval(e, Kind::Length).map_err(|why| format!("imprint `{}`: `end`: {why}", imprint.name))?),
            None => None,
        };
        imprints.push((imprint, start, end));
    }
    Ok(Resolved { name: iface.name.clone(), at, axis, imprints })
}

/// Linked designs read for their interfaces, by file, its time and size, and the link's row and
/// values: the design with those values.
type SourceKey = (std::path::PathBuf, Option<std::time::SystemTime>, u64, Option<u64>, Vec<(String, String)>);
static SOURCES: std::sync::LazyLock<std::sync::Mutex<Vec<(SourceKey, std::sync::Arc<Document>)>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(Vec::new()));

/// The design the component `comp` is linked to, with the row and the values the link builds it
/// with; `None` for a component that is no linked design.
fn linked_source(s: &Session, comp: u64) -> std::result::Result<Option<std::sync::Arc<Document>>, String> {
    let Some(link) = s.doc.links.get(&comp).filter(|l| l.is_design()) else { return Ok(None) };
    let file = super::design_link::resolve(s.path.as_deref(), &link.path);
    let meta = std::fs::metadata(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let values: Vec<(String, String)> = link.parameters.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let key: SourceKey = (file.clone(), meta.modified().ok(), meta.len(), link.configuration, values.clone());
    if let Some((_, doc)) = SOURCES.lock().ok().and_then(|kept| kept.iter().find(|(k, _)| *k == key).cloned()) {
        return Ok(Some(doc));
    }
    let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut doc = solidcraft_io::read_design(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    if let Some(row) = link.configuration {
        doc.apply_configuration(solidcraft_doc::config::RowKey::Id(row)).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    if !values.is_empty() {
        doc.set_parameters_within_limits(&values).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    let doc = std::sync::Arc::new(doc);
    if let Ok(mut kept) = SOURCES.lock() {
        if kept.len() >= 16 {
            kept.remove(0);
        }
        kept.push((key, doc.clone()));
    }
    Ok(Some(doc))
}

/// The interfaces of the component `comp`: its own, or a linked design's (the design's own, with
/// the link's values).
fn interfaces_of(s: &Session, doc: &Document, comp: u64) -> std::result::Result<Vec<Interface>, String> {
    let own: Vec<Interface> = doc.interfaces.iter().filter(|i| i.component == comp).cloned().collect();
    if !own.is_empty() {
        return Ok(own);
    }
    Ok(linked_source(s, comp)?.map(|src| src.interfaces.iter().filter(|i| i.component == 0).cloned().collect()).unwrap_or_default())
}

/// The interfaces a component offers to be placed: its own, or a linked design's (with the link's
/// values); none when its linked design can't be read.
pub fn part_interfaces(s: &Session, component: u64) -> Vec<Interface> {
    interfaces_of(s, &s.doc, component).unwrap_or_default()
}

/// The interface `name` of the occurrence `part`, and its frame in the world: its point and its
/// (unit) axis.
fn resolve(s: &Session, doc: &Document, part: u64, name: &str) -> std::result::Result<(Resolved, Vec3, Vec3), String> {
    let comp = component_of(doc, part).ok_or_else(|| format!("the part (occurrence {part}) is gone"))?;
    let mut r = match doc.interface(comp, name) {
        Some(iface) => resolve_in(doc, iface, false)?,
        None => {
            let src = linked_source(s, comp)?.ok_or_else(|| format!("the part has no interface `{name}`"))?;
            let iface = src.interface(0, name).ok_or_else(|| format!("the part has no interface `{name}`"))?;
            if iface.origin.is_some() {
                return Err(format!("interface `{name}` of a linked part is at a joint origin: give it a point and an axis"));
            }
            resolve_in(&src, iface, true)?
        }
    };
    if let Some(origin) = doc.interface(comp, name).and_then(|i| i.origin.clone()) {
        let named = doc.assembly.origins.iter().find(|n| n.name == origin).ok_or_else(|| format!("no joint origin `{origin}`"))?;
        let o = JointOrigin::new(part, named.origin.snap.clone());
        let st = s.model.state();
        let m = solidcraft_doc::joints::resolve_origin(doc, &st, &o).map_err(|e| format!("joint origin `{origin}`: {e}"))?;
        (r.at, r.axis) = (Vec3::new(m[3][0], m[3][1], m[3][2]), Vec3::new(m[2][0], m[2][1], m[2][2]));
    }
    let m = if part == 0 { solidcraft_doc::IDENTITY } else { solidcraft_doc::joints::occurrence_world(doc, part) };
    let axis = solidcraft_doc::apply_vector(&m, r.axis).normalized().ok_or_else(|| format!("interface `{name}` has no axis"))?;
    let at = solidcraft_doc::apply_point(&m, r.at);
    Ok((r, at, axis))
}

/// A number as the holes keep it: rounding noise doesn't make them again.
fn tidy(v: f64) -> f64 {
    let r = (v * 1e9).round() / 1e9;
    if r == 0.0 { 0.0 } else { r }
}

/// How far back from its start a through hole starts drilling, off any face it starts on.
const THROUGH_RUN_IN: f64 = 0.01;
/// The same for an imprint from its start to its end: as little as keeps it off a face.
const SPAN_RUN_IN: f64 = 1e-4;
/// How deep an open sink that starts on or outside its target's face goes on: deeper than any part.
const OPEN_DEPTH: f64 = 1000.0;
/// How near a face an open sink's start counts as on it (closer than the kernel tells inside from
/// on a face): it is then drilled from that face.
const OPEN_NEAR: f64 = 1e-3;

/// What a row's holes would be made with now: per imprint and target, `solid.hole`'s parameters,
/// or a turned imprint's entry, direction and section. An imprint on a face of a target its axis
/// crosses no face of is kept as missed there: it makes nothing, and is made when that changes.
fn specs(s: &Session, run: &ImprintRun) -> std::result::Result<Vec<Value>, String> {
    let doc = s.placed_document();
    let (iface, at, axis) = resolve(s, &doc, run.part, &run.interface)?;
    // The faces an imprint starts on are found on the targets without the row's holes, which
    // follow it in the timeline: the holes along the axis would hide them.
    let faces = match run.features.first() {
        Some(first) if s.model.result(*first).is_some() => s.model.state_before(*first),
        _ => s.model.state(),
    };
    let mut out = Vec::new();
    for (imprint, start, end) in iface.imprints.iter().filter(|(i, ..)| i.kind != ImprintKind::Keepout) {
        let Some(targets) = run.targets.get(&imprint.name) else { continue };
        let start = *start;
        for target in targets {
            // Whether the face was found beside the axis, a hole already there having opened it.
            let mut open_axis = false;
            // The frame it is measured in: the interface's, or for one on a face, that face where
            // the axis crosses it, its axis into the target.
            let (at, axis, along) = match imprint.at_face {
                None => (at, axis, if imprint.against { -axis } else { axis }),
                Some(side) => {
                    let along = if imprint.against { -axis } else { axis };
                    let radius = if imprint.kind == ImprintKind::Turned {
                        turned_section(&doc, imprint)?.0.iter().map(|[r, _]| *r).fold(0.0, f64::max)
                    } else {
                        room_radius(&doc, &json!(imprint.hole))
                    };
                    match crossing(&faces, &doc, target, at, along, side, radius) {
                        Some((p, beside)) => {
                            open_axis = beside;
                            let inward = if side == FaceSide::Near { along } else { -along };
                            (p, inward, inward)
                        }
                        None => {
                            out.push(json!({"imprint": imprint.name, "target": target, "missed": true}));
                            continue;
                        }
                    }
                }
            };
            if imprint.kind == ImprintKind::Turned {
                let entry = at + along * start;
                let (section, arcs) = turned_section(&doc, imprint)?;
                out.push(json!({"imprint": imprint.name, "target": target, "turned": true,
                                "entry": [tidy(entry.x), tidy(entry.y), tidy(entry.z)],
                                "direction": [tidy(along.x), tidy(along.y), tidy(along.z)],
                                "section": section, "arcs": arcs}));
                continue;
            }
            // From its start to its end: drilled from just before the start (off any face there) the
            // whole way, cutting what of its targets lies between.
            if let Some(end) = *end {
                let dir = if end >= start { axis } else { -axis };
                let length = (end - start).abs();
                let p = at + axis * start - dir * SPAN_RUN_IN;
                let mut hole = imprint.hole.clone();
                hole.insert("position".into(), json!([tidy(p.x), tidy(p.y), tidy(p.z)]));
                hole.insert("direction".into(), json!([tidy(dir.x), tidy(dir.y), tidy(dir.z)]));
                hole.insert("depth".into(), json!(format!("{} mm", tidy(length + SPAN_RUN_IN))));
                hole.insert("from_position".into(), json!(true));
                hole.insert("targets".into(), json!([target]));
                let sink = imprint.kind == ImprintKind::Sink;
                let mut spec = json!({"imprint": imprint.name, "target": target, "blind": false, "span": tidy(length), "sink": sink,
                                "open": imprint.open, "flip": imprint.flip, "hole": hole});
                if open_axis {
                    spec["open_axis"] = json!(true);
                }
                out.push(spec);
                continue;
            }
            let dir = along;
            let through = !imprint.hole.contains_key("depth") && !imprint.hole.contains_key("to");
            // A through hole drills from just before its start, wherever that is; a blind one starts
            // on the target's first face its direction meets, its depth measured from there: found
            // when it is drilled ([`drill`]), on the target as it is without the row's holes. One on
            // a face starts on that face (from before it), its head's recess there, or from its start
            // when that lies in the target.
            let on_face = imprint.at_face.is_some();
            // On a face found beside an open axis, it is drilled from just off that face on the
            // axis, in the hole there: a point the axis can't find a face from.
            let (p, blind, free) = if open_axis && start <= 0.0 {
                (at - dir * SPAN_RUN_IN, false, true)
            } else if on_face && start <= 0.0 {
                (at - dir * THROUGH_RUN_IN, true, false)
            } else if on_face {
                (at + dir * start, false, true)
            } else {
                (at + axis * start - if through { dir * THROUGH_RUN_IN } else { Vec3::new(0.0, 0.0, 0.0) }, !through, through)
            };
            let mut hole = imprint.hole.clone();
            hole.insert("position".into(), json!([tidy(p.x), tidy(p.y), tidy(p.z)]));
            hole.insert("direction".into(), json!([tidy(dir.x), tidy(dir.y), tidy(dir.z)]));
            hole.insert("targets".into(), json!([target]));
            if free {
                hole.insert("from_position".into(), json!(true));
            }
            let mut spec = json!({"imprint": imprint.name, "target": target, "blind": blind, "hole": hole});
            if open_axis {
                spec["open_axis"] = json!(true);
            }
            out.push(spec);
        }
    }
    // Blind ones first: one that starts on the target's face must find it there, before a hole
    // through it on the same axis has opened that face.
    out.sort_by_key(|spec| spec["blind"].as_bool() != Some(true));
    Ok(out)
}

/// A turned imprint's section and round segments, in mm: refused when it has fewer than two
/// points, a radius below zero, a first radius of zero, or a segment that joins no neighbours.
#[allow(clippy::type_complexity)]
fn turned_section(doc: &Document, imprint: &Imprint) -> std::result::Result<(Vec<[f64; 2]>, Vec<([usize; 2], [f64; 2])>), String> {
    let pair = |v: &[Value; 2]| -> std::result::Result<[f64; 2], String> {
        Ok([length(doc, Some(&v[0]), "section")?, length(doc, Some(&v[1]), "section")?])
    };
    let section: Vec<[f64; 2]> = imprint.section.iter().map(&pair).collect::<std::result::Result<_, _>>()?;
    if section.len() < 2 {
        return Err("a turned imprint needs a section of two points or more: [[r, w], …]".into());
    }
    if section.iter().any(|[r, _]| *r < 0.0) || section[0][0] <= 0.0 {
        return Err("a section's radii are not below zero, and its first is above it".into());
    }
    let mut arcs = Vec::new();
    for arc in &imprint.arcs {
        let [i, j] = arc.between;
        if j != i + 1 || j >= section.len() || arcs.iter().any(|(b, _): &([usize; 2], [f64; 2])| b[0] == i) {
            return Err(format!("an arc joins two neighbouring points of the section, once: [i, i+1] (not [{i}, {j}])"));
        }
        let t = pair(&arc.through)?;
        arcs.push((arc.between, [tidy(t[0]), tidy(t[1])]));
    }
    Ok((section.iter().map(|[r, w]| [tidy(*r), tidy(*w)]).collect(), arcs))
}

/// Where the line along `dir` through `at` (in the design's frame) crosses `target`'s nearer face
/// along it (where it first goes in) or its farther one (where it last comes out), in `st`, the
/// body where its part is first placed; `None` when it crosses none.
/// Where an axis a hole already there has opened crosses no face, a line beside it within
/// `radius` does: the face there, brought back onto the axis; the flag says it came from beside it.
fn crossing(st: &ModelState, doc: &Document, target: &str, at: Vec3, dir: Vec3, side: FaceSide, radius: f64) -> Option<(Vec3, bool)> {
    let body = st.body(target)?;
    let placed = doc.component_transform(doc.body_component(target, body.feature));
    let back = solidcraft_doc::mat_inverse(&placed)?;
    let (from, way) = match side {
        FaceSide::Near => (at - dir * OPEN_DEPTH, dir),
        FaceSide::Far => (at + dir * OPEN_DEPTH, -dir),
    };
    let hit = |off: Vec3| {
        let (o, d) = (solidcraft_doc::apply_point(&back, from + off), solidcraft_doc::apply_vector(&back, way));
        body.body.raycast_face(o, d).filter(|(t, _)| *t >= 0.0).map(|(t, _)| t)
    };
    ring_offsets(dir, radius).into_iter().find_map(|ring| {
        let t: Vec<f64> = ring.iter().map(|o| hit(*o)).collect::<Option<_>>()?;
        Some((from + way * t[0], ring[0].dot(ring[0]) > 0.0))
    })
}

/// Where the ray from `from` along `dir` (a unit vector, in the world) first meets the body
/// `target`, where its part is first placed; refused when no material of it lies ahead.
fn entry(s: &Session, doc: &Document, target: &str, from: Vec3, dir: Vec3) -> std::result::Result<Vec3, String> {
    let st = s.model.state();
    let body = st.body(target).ok_or_else(|| format!("no body `{target}`"))?;
    let placed = doc.component_transform(doc.body_component(target, body.feature));
    let back = solidcraft_doc::mat_inverse(&placed).ok_or_else(|| format!("`{target}` is placed flat"))?;
    let (o, d) = (solidcraft_doc::apply_point(&back, from), solidcraft_doc::apply_vector(&back, dir));
    let misses = || format!("its axis misses `{target}`: it points away from it, or past it");
    let (t, _) = body.body.raycast_face(o, d).filter(|(t, _)| *t >= -1e-9).ok_or_else(misses)?;
    // Material ahead: right after the start (it starts in the target), or right after the first
    // face the ray meets (it goes in there). A ray that only leaves the target cuts nothing.
    const AHEAD: f64 = 1e-4;
    if !body.body.contains(o + d * AHEAD) && !body.body.contains(o + d * (t + AHEAD)) {
        return Err(misses());
    }
    Ok(from + dir * t)
}

/// How far from `from` along `dir` (in the design's frame) `target`'s material goes on before it
/// leaves it: 0 where `from` is not inside it.
fn leave(s: &Session, doc: &Document, target: &str, from: Vec3, dir: Vec3) -> f64 {
    let st = s.model.state();
    let Some(body) = st.body(target) else { return 0.0 };
    let placed = doc.component_transform(doc.body_component(target, body.feature));
    let Some(back) = solidcraft_doc::mat_inverse(&placed) else { return 0.0 };
    let (o, d) = (solidcraft_doc::apply_point(&back, from), solidcraft_doc::apply_vector(&back, dir));
    if !body.body.contains(o) {
        return 0.0;
    }
    body.body.raycast_face(o, d).map_or(0.0, |(t, _)| t.max(0.0))
}

/// Check where a hole drilled from its position (`from_position`) starts, on `target` as the
/// holes before it left it: when that point is no longer well inside the material, the hole
/// starts where its direction first meets the target instead, as much shorter. False when it
/// meets nothing that way, or nothing of its depth is left.
fn restart(s: &Session, target: &str, hole: &mut Value) -> bool {
    if hole.get("from_position").and_then(Value::as_bool) != Some(true) {
        return true;
    }
    let read = |k: &str| -> Option<Vec3> {
        let v: Vec<f64> = serde_json::from_value(hole.get(k)?.clone()).ok()?;
        Some(Vec3::new(*v.first()?, *v.get(1)?, *v.get(2)?))
    };
    let (Some(p), Some(d)) = (read("position"), read("direction")) else { return true };
    let doc = s.placed_document().into_owned();
    if inside(s, &doc, target, p) && leave(s, &doc, target, p, d) > OPEN_NEAR && leave(s, &doc, target, p, -d) > OPEN_NEAR {
        return true;
    }
    let Ok(q) = entry(s, &doc, target, p - d * (10.0 * OPEN_NEAR), d) else { return false };
    let moved = (q.x - p.x) * d.x + (q.y - p.y) * d.y + (q.z - p.z) * d.z;
    let depth =
        hole.get("depth").and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|t| t.trim().trim_end_matches("mm").trim().parse::<f64>().ok())));
    let Some(h) = hole.as_object_mut() else { return true };
    h.remove("from_position");
    h.insert("position".into(), json!([tidy(q.x), tidy(q.y), tidy(q.z)]));
    match depth {
        Some(length) if length - moved <= 1e-9 => return false,
        Some(length) => {
            h.insert("depth".into(), json!(format!("{} mm", tidy(length - moved))));
        }
        None => {}
    }
    true
}

/// Whether a room, `radius` about the axis from `start` along `dir` (a unit vector) for `length`,
/// reaches into `target` beside its axis: lines along the axis on rings across the room are cast
/// as the axis is; one that starts in the target, or goes into it before the room's end, does.
/// Rings close to the rim find a target the room reaches into by a sliver.
fn reaches(s: &Session, doc: &Document, target: &str, start: Vec3, dir: Vec3, length: f64, radius: f64) -> bool {
    const RINGS: [f64; 7] = [0.25, 0.5, 0.75, 0.9, 0.96, 0.99, 0.999];
    const AROUND: usize = 96;
    if radius <= 0.0 {
        return false;
    }
    let (u, v) = across(dir);
    RINGS.iter().any(|ring| {
        (0..AROUND).any(|k| {
            let angle = std::f64::consts::TAU * k as f64 / AROUND as f64;
            let o = start + (u * angle.cos() + v * angle.sin()) * (radius * ring);
            inside(s, doc, target, o) || entry(s, doc, target, o, dir).is_ok_and(|p| p.dist(o) <= length + 1e-9)
        })
    })
}

/// How far the way out of `target` is, beyond a sink's end and before its start, for a sink
/// `radius` about the axis from `start` along `dir` (a unit vector) for `length` whose axis misses
/// the target: on lines along the axis across the sink's footprint that meet the target within its
/// span, the nearest face each way. `None` when no such line meets it.
fn footprint_exits(s: &Session, doc: &Document, target: &str, start: Vec3, dir: Vec3, length: f64, radius: f64) -> Option<(f64, f64)> {
    const RINGS: [f64; 7] = [0.25, 0.5, 0.75, 0.9, 0.96, 0.99, 0.999];
    const AROUND: usize = 48;
    const IN: f64 = 1e-4;
    let (u, v) = across(dir);
    let mut exits: Option<(f64, f64)> = None;
    for ring in RINGS {
        for k in 0..AROUND {
            let angle = std::f64::consts::TAU * k as f64 / AROUND as f64;
            let o = start + (u * angle.cos() + v * angle.sin()) * (radius * ring);
            // a point of the line in the material, within the span
            let p = if inside(s, doc, target, o) {
                o
            } else {
                match entry(s, doc, target, o, dir) {
                    Ok(q) if q.dist(o) <= length + 1e-9 => q + dir * IN,
                    _ => continue,
                }
            };
            // A line in one of the target's side faces finds a face there at once, one way or the
            // other: no thickness to read, so not read.
            let (up, down) = (leave(s, doc, target, p, dir), leave(s, doc, target, p, -dir));
            if !inside(s, doc, target, p) || up < IN / 2.0 || down < IN / 2.0 {
                continue;
            }
            let t = (p - o).dot(dir);
            let ahead = t + up - length;
            let back = down - t;
            exits = Some(exits.map_or((ahead, back), |(a, b)| (a.min(ahead), b.min(back))));
        }
    }
    exits
}

/// Where to read a target about an axis `dir` for an imprint `radius` wide: on the axis first, then
/// on rings of lines beside it within the imprint, should a hole already there have opened the
/// axis. A ring counts only when every line of it finds the target, which then closes round the
/// axis: a target beside the axis is not read this way.
fn ring_offsets(dir: Vec3, radius: f64) -> Vec<Vec<Vec3>> {
    const AROUND: usize = 8;
    let mut out = vec![vec![Vec3::new(0.0, 0.0, 0.0)]];
    if radius > 0.0 {
        let (u, v) = across(dir);
        for ring in [0.5, 0.75, 0.9] {
            let angles = (0..AROUND).map(|k| std::f64::consts::TAU * k as f64 / AROUND as f64);
            out.push(angles.map(|a| (u * a.cos() + v * a.sin()) * (radius * ring)).collect());
        }
    }
    out
}

/// Two unit directions across the axis `dir` (a unit vector), square to it and to each other.
fn across(dir: Vec3) -> (Vec3, Vec3) {
    let cross = |a: Vec3, b: Vec3| Vec3::new(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x);
    let other = if dir.x.abs() < 0.9 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
    let u = cross(dir, other);
    let u = u * (1.0 / u.dot(u).sqrt());
    (u, cross(dir, u))
}

/// Whether `target` is open where a room, `radius` about the axis from `start` along `dir` for
/// `length`, lies, but closes round it: lines along the axis at some distance from it meet the
/// target within the room's span all the way round. A room in a hole that is already there (a
/// pivot's room in the bore of a bush another part placed) is in its target, with nothing left
/// to cut; a target beside the axis is met on one side only.
fn encloses(s: &Session, doc: &Document, target: &str, start: Vec3, dir: Vec3, length: f64, radius: f64) -> bool {
    const AROUND: usize = 12;
    let (u, v) = across(dir);
    [1.5, 2.0, 4.0, 8.0, 16.0, 32.0].iter().any(|k| {
        let r = radius.max(0.05) * k;
        (0..AROUND).all(|i| {
            let angle = std::f64::consts::TAU * i as f64 / AROUND as f64;
            let o = start + (u * angle.cos() + v * angle.sin()) * r;
            inside(s, doc, target, o) || entry(s, doc, target, o, dir).is_ok_and(|p| p.dist(o) <= length + 1e-9)
        })
    })
}

/// Whether the room `spec` (from [`specs`]) meets `target` now: its span starts in it, goes into
/// it before its end, or its side reaches into it.
fn room_meets(s: &Session, spec: &Value, target: &str) -> bool {
    let read = |k: &str| -> Option<Vec3> {
        let v: Vec<f64> = serde_json::from_value(spec["hole"][k].clone()).ok()?;
        Some(Vec3::new(*v.first()?, *v.get(1)?, *v.get(2)?))
    };
    let (Some(from), Some(dir), Some(length)) = (read("position"), read("direction"), spec["span"].as_f64()) else { return false };
    let doc = s.placed_document();
    let start = from + dir * SPAN_RUN_IN;
    let radius = room_radius(&doc, &spec["hole"]);
    inside(s, &doc, target, start)
        || entry(s, &doc, target, start, dir).is_ok_and(|p| p.dist(start) <= length + 1e-9)
        || reaches(s, &doc, target, start, dir, length, radius)
}

/// A room's radius: its widest diameter's half.
fn room_radius(doc: &Document, hole: &Value) -> f64 {
    ["diameter", "cb_diameter", "cs_diameter"].iter().filter_map(|k| length(doc, hole.get(*k), k).ok()).fold(0.0, f64::max) / 2.0
}

/// Whether `p` (in the design's frame) is inside `target`'s material, not on its faces.
fn inside(s: &Session, doc: &Document, target: &str, p: Vec3) -> bool {
    let st = s.model.state();
    let Some(body) = st.body(target) else { return false };
    let placed = doc.component_transform(doc.body_component(target, body.feature));
    solidcraft_doc::mat_inverse(&placed).is_some_and(|back| body.body.contains(solidcraft_doc::apply_point(&back, p)))
}

/// Drill `specs` at the marker, in the design's frame; returns the holes, in timeline order, and
/// the rooms that found their target already open (`[imprint, target]`, [`ImprintRun::taken`]).
fn drill(s: &mut Session, specs: &[Value], interface: &str) -> Result<(Vec<u64>, Vec<[String; 2]>)> {
    let before: BTreeSet<u64> = s.doc.features.iter().map(|f| f.id).collect();
    let active = (s.active_component, s.active_occurrence_path.clone());
    (s.active_component, s.active_occurrence_path) = (0, None);
    let mut taken = Vec::new();
    let made = (|| -> Result<()> {
        // Where each hole meets its target, on the targets as they are before any of them is
        // drilled: a hole whose axis misses its target (a part mated the wrong way round, a target
        // beside it) would cut nothing, or a sliver where it starts, and is refused saying so.
        let doc = s.placed_document().into_owned();
        let mut holes = Vec::new();
        for spec in specs {
            let target = spec["target"].as_str().unwrap_or_default();
            // A target an imprint on a face missed has nothing made in it; a turned imprint is cut
            // where it meets its target, and nothing where it doesn't.
            if spec["missed"].as_bool() == Some(true) {
                continue;
            }
            if spec["turned"].as_bool() == Some(true) {
                holes.push((spec["imprint"].as_str().unwrap_or("turned").to_owned(), target.to_owned(), spec.clone(), false));
                continue;
            }
            let mut hole = spec["hole"].clone();
            let read = |k: &str| -> Option<Vec3> {
                let v: Vec<f64> = serde_json::from_value(hole[k].clone()).ok()?;
                Some(Vec3::new(*v.first()?, *v.get(1)?, *v.get(2)?))
            };
            let (Some(from), Some(dir)) = (read("position"), read("direction")) else { continue };
            // A through hole's position is drawn back off its start (THROUGH_RUN_IN): it is
            // checked from the start itself.
            let blind = spec["blind"].as_bool() == Some(true);
            let span = spec["span"].as_f64();
            let start = match span {
                Some(_) => from + dir * SPAN_RUN_IN,
                None if blind => from,
                None => from + dir * THROUGH_RUN_IN,
            };
            let imprint = spec["imprint"].as_str().unwrap_or("");
            // A room (a sink from its start to its end) whose axis misses its target can still
            // reach into it with its side: there it cuts its exact span ([`reaches`]).
            let room = spec["sink"].as_bool() == Some(true);
            let radius = room_radius(&doc, &hole);
            let reached = |s: &Session| room && reaches(s, &doc, target, start, dir, span.unwrap_or(0.0), radius);
            // A room that meets nothing of its target where the target closes round it is in a hole
            // already there: kept, to be cut once that changes.
            let open_round = |s: &Session| room && encloses(s, &doc, target, start, dir, span.unwrap_or(0.0), radius);
            // An open sink: where it overlaps the target, drilled through it from its far end the way
            // out of the target that is nearer (or, flipped, farther): the span and all beyond it.
            if spec["open"].as_bool() == Some(true) {
                let length = span.unwrap_or(0.0);
                let end = start + dir * length;
                // Read on its axis, or where a hole already there (a bore through the target) has
                // opened the axis, on a line beside it within the sink, where the target still is:
                // its faces there are the ones it opens out to.
                let meets_at = |o: Vec3| {
                    let p = start + o;
                    inside(s, &doc, target, p) || entry(s, &doc, target, p, dir).is_ok_and(|q| q.dist(p) <= length + 1e-9)
                };
                let beside = ring_offsets(dir, radius).into_iter().find(|ring| ring.iter().all(|o| meets_at(*o))).map(|ring| ring[0]);
                let Some(o) = beside else {
                    // Its axis misses the target, its side reaches into it: it opens out of the faces
                    // its footprint finds, from its start (or, the other way, its end) across all of
                    // it, as deep as no part is. A step in those faces is opened at each height.
                    if reached(s) {
                        if let Some((ahead, back)) = footprint_exits(s, &doc, target, start, dir, length, radius) {
                            let forward = (ahead < back) != (spec["flip"].as_bool() == Some(true));
                            let (at, way) = if forward { (start - dir * SPAN_RUN_IN, dir) } else { (end + dir * SPAN_RUN_IN, -dir) };
                            hole["position"] = json!([tidy(at.x), tidy(at.y), tidy(at.z)]);
                            hole["direction"] = json!([tidy(way.x), tidy(way.y), tidy(way.z)]);
                            hole["depth"] = json!(format!("{OPEN_DEPTH} mm"));
                        }
                        holes.push((imprint.to_owned(), target.to_owned(), hole, false));
                    } else if open_round(s) {
                        taken.push([imprint.to_owned(), target.to_owned()]);
                    }
                    continue;
                };
                let off_axis = o.dot(o) > 0.0;
                let (back, ahead) = (leave(s, &doc, target, start + o, -dir), leave(s, &doc, target, end + o, dir));
                let forward = (ahead < back) != (spec["flip"].as_bool() == Some(true));
                let (from, way) = if forward { (start - dir * SPAN_RUN_IN, dir) } else { (end + dir * SPAN_RUN_IN, -dir) };
                // drilled from there when it lies well inside the material; otherwise (on or by a
                // face, as a span that ends at one does, or outside the target, as one that crosses
                // it whole does) from where its way out first meets the target, on that face, as
                // deep as no part is: a hole that starts on a face needs a depth
                let within = inside(s, &doc, target, from + o)
                    && leave(s, &doc, target, from + o, way) > OPEN_NEAR
                    && leave(s, &doc, target, from + o, -way) > OPEN_NEAR;
                let at = if within {
                    from
                } else {
                    match entry(s, &doc, target, from + o - way * (10.0 * OPEN_NEAR), way) {
                        // back on the axis, and off the face there when the axis is open
                        Ok(p) if off_axis => p - o - way * SPAN_RUN_IN,
                        Ok(p) => p,
                        Err(_) => continue,
                    }
                };
                hole["position"] = json!([tidy(at.x), tidy(at.y), tidy(at.z)]);
                hole["direction"] = json!([tidy(way.x), tidy(way.y), tidy(way.z)]);
                if let Some(h) = hole.as_object_mut() {
                    h.remove("depth");
                    // On an open axis it starts in the hole there, never on a face: drilled from
                    // that point, as deep as no part is.
                    if off_axis && !within {
                        h.insert("depth".into(), json!(format!("{OPEN_DEPTH} mm")));
                    } else if !within {
                        h.remove("from_position");
                        h.insert("depth".into(), json!(format!("{OPEN_DEPTH} mm")));
                    }
                }
                // (where it starts isn't checked again on an open axis: the axis finds nothing there)
                holes.push((imprint.to_owned(), target.to_owned(), hole, !off_axis));
                continue;
            }
            // An imprint on a face whose axis a hole already there has opened was placed on the face
            // beside it ([`specs`]): nothing on the axis to check it against.
            if spec["open_axis"].as_bool() == Some(true) {
                holes.push((imprint.to_owned(), target.to_owned(), hole, false));
                continue;
            }
            // A sink from its start to its end (a part's room) is cut where it meets a target, and
            // not into one it doesn't reach: a mobile's room meets one plate with some of its
            // spans, the other with others. Any other imprint must meet each of its targets.
            // One from its start to its end that starts inside its target meets it there (its ray
            // would only find the face it leaves by).
            let starts_in = span.is_some() && inside(s, &doc, target, start);
            let p = match entry(s, &doc, target, start, dir) {
                Ok(p) => p,
                Err(_) if starts_in => start,
                Err(_) if room => {
                    if reached(s) {
                        holes.push((imprint.to_owned(), target.to_owned(), hole, false));
                    } else if open_round(s) {
                        taken.push([imprint.to_owned(), target.to_owned()]);
                    }
                    continue;
                }
                Err(why) => return Err(bad("interface.place", format!("imprint `{imprint}`: {why}"))),
            };
            // One from its start to its end meets its target before its end.
            if let Some(length) = span
                && !starts_in
                && p.dist(start) > length + 1e-9
            {
                if room {
                    if reached(s) {
                        holes.push((imprint.to_owned(), target.to_owned(), hole, false));
                    } else if open_round(s) {
                        taken.push([imprint.to_owned(), target.to_owned()]);
                    }
                    continue;
                }
                return Err(bad("interface.place", format!("imprint `{imprint}`: `{target}` is not between its start and its end")));
            }
            if blind {
                hole["position"] = json!([tidy(p.x), tidy(p.y), tidy(p.z)]);
            }
            // The run-in keeps a span off a face it starts on; one that starts inside its target
            // is drilled from its start, so it cuts no deeper there than it says.
            if let Some(length) = span
                && starts_in
            {
                hole["position"] = json!([tidy(start.x), tidy(start.y), tidy(start.z)]);
                hole["depth"] = json!(format!("{} mm", tidy(length)));
            }
            holes.push((spec["imprint"].as_str().unwrap_or("hole").to_owned(), target.to_owned(), hole, true));
        }
        // (the last: whether where it starts is checked again: not for a room's span cut beside its
        // axis, which starts off its target, nor for a turned imprint)
        for (imprint, target, mut hole, check) in holes {
            // Where it starts was found on the targets before any hole: one drilled from a point
            // in the material that an earlier hole of the row has opened to a face (a wheel's
            // room under its arbor's) starts on that face instead, as much shorter, and one that
            // has nothing left to cut is left out.
            if check && !restart(s, &target, &mut hole) {
                continue;
            }
            let base = format!("{interface} {imprint}");
            let free = (1..).map(|k| if k == 1 { base.clone() } else { format!("{base} {k}") }).find(|n| s.doc.find_feature(n).is_none());
            if hole["turned"].as_bool() == Some(true) {
                turn(s, free.as_deref().unwrap_or(&base), &target, &hole)?;
                continue;
            }
            hole["name"] = json!(free);
            s.execute("solid.hole", &hole)?;
        }
        Ok(())
    })();
    (s.active_component, s.active_occurrence_path) = active;
    made?;
    Ok((s.doc.features.iter().map(|f| f.id).filter(|id| !before.contains(id)).collect(), taken))
}

/// Cut a turned imprint (`spec`, from [`specs`]) out of `target`: its section drawn on a plane
/// through its axis (x across it, y along it into the target), closed along the axis, and turned
/// about it. A section that starts on the entry runs on a little above it, off the face there.
fn turn(s: &mut Session, name: &str, target: &str, spec: &Value) -> Result<()> {
    let cmd = "interface.place";
    let read = |k: &str| -> Option<Vec3> {
        let v: Vec<f64> = serde_json::from_value(spec[k].clone()).ok()?;
        Some(Vec3::new(*v.first()?, *v.get(1)?, *v.get(2)?))
    };
    let (Some(o), Some(n)) = (read("entry"), read("direction")) else { return Err(bad(cmd, "a turned imprint lost its axis")) };
    let section: Vec<[f64; 2]> = serde_json::from_value(spec["section"].clone()).map_err(|e| bad(cmd, e.to_string()))?;
    let arcs: Vec<([usize; 2], [f64; 2])> = serde_json::from_value(spec["arcs"].clone()).map_err(|e| bad(cmd, e.to_string()))?;
    let (Some(first), Some(last)) = (section.first().copied(), section.last().copied()) else { return Ok(()) };
    let other = if n.x.abs() < 0.9 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
    let u = (other - n * other.dot(n)).normalized().ok_or_else(|| bad(cmd, "a turned imprint has no axis"))?;
    // the outline: in from the axis to the first point (from above the entry when it is on it),
    // along the section, and back to the axis and along it
    let top = if first[1] <= 1e-9 { first[1] - THROUGH_RUN_IN } else { first[1] };
    let mut edges: Vec<([f64; 2], [f64; 2], Option<[f64; 2]>)> = vec![([0.0, top], [first[0], top], None), ([first[0], top], first, None)];
    for (i, pair) in section.windows(2).enumerate() {
        edges.push((pair[0], pair[1], arcs.iter().find(|(b, _)| b[0] == i).map(|(_, t)| *t)));
    }
    edges.push((last, [0.0, last[1]], None));
    edges.push(([0.0, last[1]], [0.0, top], None));
    let base = format!("{name} section");
    let free = (1..).map(|k| if k == 1 { base.clone() } else { format!("{base} {k}") }).find(|n| s.doc.find_feature(n).is_none());
    let sketch =
        s.execute("sketch.create", &json!({"plane": {"origin": [o.x, o.y, o.z], "x_dir": [u.x, u.y, u.z], "y_dir": [n.x, n.y, n.z]}, "name": free}))?;
    let sk = sketch.get("sketch").and_then(Value::as_u64).ok_or_else(|| bad(cmd, "the section's sketch was not made"))?;
    let drawn = (|| -> Result<()> {
        for (a, b, through) in edges {
            if (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9 {
                continue;
            }
            match through {
                None => s.execute("sketch.line", &json!({"points": [a, b]}))?,
                Some(t) => s.execute("sketch.arc.three_point", &json!({"start": a, "end": b, "through": t}))?,
            };
        }
        s.execute("sketch.finish", &json!({}))?;
        Ok(())
    })();
    if let Err(e) = drawn {
        let _ = s.execute("sketch.cancel", &json!({}));
        return Err(e);
    }
    s.execute(
        "solid.revolve",
        &json!({"sketch": sk, "axis": {"origin": [o.x, o.y, o.z], "dir": [n.x, n.y, n.z]}, "operation": "cut", "targets": [target], "name": name}),
    )?;
    Ok(())
}

fn place(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "interface.place";
    let p: PlaceParams = serde_json::from_value(p.clone()).map_err(|e| bad(cmd, e.to_string()))?;
    let part = part_occurrence(&s.doc, &p.part, cmd)?;
    let comp = component_of(&s.doc, part).ok_or_else(|| bad(cmd, "no such part"))?;
    let iface = resolve(s, &s.placed_document(), part, &p.interface).map_err(|why| bad(cmd, why))?.0;
    let cut: Vec<&Imprint> = iface.imprints.iter().map(|(i, ..)| i).filter(|i| i.kind != ImprintKind::Keepout).collect();
    let bodies = |v: &Value| -> Result<Vec<String>> {
        let names: Vec<String> = serde_json::from_value(v.clone()).map_err(|_| bad(cmd, "targets are body names"))?;
        let st = s.model.state();
        if let Some(gone) = names.iter().find(|n| st.body(n).is_none()) {
            return Err(bad(cmd, format!("no body `{gone}`")));
        }
        // The holes go into the target's own definition: a linked design's is in its file, which a
        // hole made here would never reach.
        for name in &names {
            let owner = st.body(name).map(|b| s.doc.body_component(name, b.feature)).unwrap_or(0);
            if s.doc.links.contains_key(&owner) {
                return Err(bad(
                    cmd,
                    format!(
                        "`{name}` is in a linked design: its holes would not be in its file; open that design to place them there, or break the link"
                    ),
                ));
            }
        }
        Ok(names)
    };
    let targets: BTreeMap<String, Vec<String>> = match &p.targets {
        Value::Array(_) => {
            let all = bodies(&p.targets)?;
            cut.iter().map(|i| (i.name.clone(), all.clone())).collect()
        }
        Value::Object(o) => {
            let mut out = BTreeMap::new();
            for (name, v) in o {
                if !cut.iter().any(|i| &i.name == name) {
                    return Err(bad(cmd, format!("the interface has no imprint `{name}` that cuts")));
                }
                out.insert(name.clone(), bodies(v)?);
            }
            out
        }
        _ => return Err(bad(cmd, "targets: [bodies] or {imprint: [bodies]}")),
    };
    if targets.values().all(Vec::is_empty) {
        return Err(bad(cmd, "no imprint has a target"));
    }
    if let Some(id) = p.feature {
        return change(s, id, ImprintRun { part, interface: iface.name.clone(), targets, ..Default::default() });
    }
    let mut run = ImprintRun { part, interface: iface.name.clone(), targets, ..Default::default() };
    let specs = specs(s, &run).map_err(|why| bad(cmd, why))?;
    let (features, taken) = drill(s, &specs, &iface.name)?;
    // A placement whose imprints on a face crossed none of a target's, or whose rooms found a
    // target already open there, is kept: it cuts them when that changes. One whose imprints miss
    // every target is refused.
    let mut notes = missed(&specs, part, &iface.name);
    notes.extend(taken_notes(&taken, part, &iface.name));
    let first = features.first().and_then(|f| s.doc.feature_index(*f));
    if first.is_none() && notes.is_empty() {
        return Err(bad(cmd, "no hole was made"));
    }
    run.features = features.clone();
    run.made_from = json!(specs);
    run.taken = taken;
    let kind = FeatureKind::Imprint { run };
    let part_name = s.doc.components.iter().find(|c| c.id == comp).map(|c| c.name.clone()).unwrap_or_else(|| s.doc.name.clone());
    let name = p.name.unwrap_or_else(|| format!("{} {}", part_name, iface.name));
    let free = (1..).map(|k| if k == 1 { name.clone() } else { format!("{name} {k}") }).find(|n| s.doc.find_feature(n).is_none());
    let id = match s.doc_mut().add_feature(kind.clone(), free.as_deref()) {
        Ok(id) => id,
        Err(_) => s.doc_mut().add_feature(kind, None)?,
    };
    // the row goes before its holes
    let doc = s.doc_mut();
    if let (Some(at), Some(first)) = (doc.feature_index(id), first) {
        let row = doc.features.remove(at);
        doc.features.insert(first.min(doc.features.len()), row);
    }
    let mut out = json!({"feature": id, "features": features});
    if !notes.is_empty() {
        out["notes"] = json!(notes);
    }
    Ok(out)
}

/// The imprint row `id` with another part, interface or targets: its holes made again where they
/// are in the timeline, keeping the ids of those still made.
fn change(s: &mut Session, id: u64, wanted: ImprintRun) -> Result<Value> {
    let cmd = "interface.place";
    let old = s.doc.feature(id).and_then(|f| f.imprint_run()).cloned().ok_or_else(|| bad(cmd, format!("feature {id} is no imprint row")))?;
    let before = s.doc.clone();
    let run = ImprintRun { features: old.features.clone(), made_from: old.made_from.clone(), ..wanted };
    let outcome = (|| {
        let specs = specs(s, &run).map_err(|why| bad(cmd, why))?;
        if let Some(r) = s.doc_mut().imprint_run_mut(id) {
            *r = run.clone();
        }
        remake(s, id, &run, specs)
    })();
    if let Err(e) = outcome {
        s.doc = before;
        return Err(e);
    }
    let features = s.doc.feature(id).and_then(|f| f.imprint_run()).map(|r| r.features.clone()).unwrap_or_default();
    Ok(json!({"feature": id, "features": features}))
}

/// Make the holes of the row `id` again from `specs`: on failure the design is as before.
fn remake(s: &mut Session, id: u64, run: &ImprintRun, specs: Vec<Value>) -> Result<()> {
    let saved = s.doc.clone();
    let attempt = (|| {
        let previous: Previous =
            s.doc.features.iter().filter(|f| run.features.contains(&f.id)).map(|f| (f.id, std::mem::discriminant(&f.kind))).collect();
        for (feature, _) in previous.iter().rev() {
            if s.doc.feature(*feature).is_some() {
                s.doc_mut().delete_feature(*feature)?;
            }
        }
        // the targets as they are without the row's holes, for where blind ones start
        s.refresh();
        let anchor = marker_anchor(&s.doc);
        let row = s.doc.feature_index(id).ok_or_else(|| bad("interface.place", "the row went with its holes"))?;
        s.doc_mut().marker = Some((row + 1).min(s.doc.features.len()));
        let made = drill(s, &specs, &run.interface);
        restore_marker(s.doc_mut(), anchor);
        let (made, taken) = made?;
        let features = keep_ids(s.doc_mut(), &previous, made);
        if let Some(r) = s.doc_mut().imprint_run_mut(id) {
            r.features = features;
            r.taken = taken;
            r.made_from = json!(specs);
            r.error = None;
        }
        Ok(())
    })();
    if attempt.is_err() {
        s.doc = saved;
    }
    attempt
}

/// What `specs` left out: a note for each target an imprint on a face found no face of.
fn missed(specs: &[Value], part: u64, interface: &str) -> Vec<Value> {
    specs
        .iter()
        .filter(|spec| spec["missed"].as_bool() == Some(true))
        .map(|spec| {
            let body = spec["target"].as_str().unwrap_or_default();
            json!({"part": part, "interface": interface, "imprint": spec["imprint"], "body": body,
                   "note": format!("its axis crosses no face of `{body}`: nothing is cut there")})
        })
        .collect()
}

/// A note for each room that found its target already open ([`ImprintRun::taken`]).
fn taken_notes(taken: &[[String; 2]], part: u64, interface: &str) -> Vec<Value> {
    taken
        .iter()
        .map(|[imprint, body]| {
            json!({"part": part, "interface": interface, "imprint": imprint, "body": body,
                   "note": format!("nothing left to cut in `{body}`: already open along its axis")})
        })
        .collect()
}

/// Whether a room the row `run` found its target already open for meets it now (the hole it lay
/// in went, or got smaller): the row is then made again.
fn reopened(s: &Session, run: &ImprintRun) -> bool {
    let Some(specs) = run.made_from.as_array() else { return false };
    run.taken.iter().any(|[imprint, target]| {
        specs.iter().filter(|spec| spec["imprint"] == imprint.as_str() && spec["target"] == target.as_str()).any(|spec| room_meets(s, spec, target))
    })
}

/// The holes rows made are suppressed with their row, and not without it.
fn follow_suppression(s: &mut Session) {
    let wanted: BTreeMap<u64, bool> =
        s.doc.imprint_features().flat_map(|row| row.made_features().iter().map(|f| (*f, row.suppressed)).collect::<Vec<_>>()).collect();
    if s.doc.features.iter().any(|f| wanted.get(&f.id).is_some_and(|w| *w != f.suppressed)) {
        for f in s.doc_mut().features.iter_mut() {
            if let Some(w) = wanted.get(&f.id) {
                f.suppressed = *w;
            }
        }
    }
}

/// After an edit: each row whose holes would now be made otherwise (the part moved, a value of
/// its interface changed) makes them again, in timeline order. One that can't keeps its holes and
/// records why.
pub(crate) fn follow(s: &mut Session) -> Result<()> {
    // An interface goes with its component (a part a plugin feature makes again is a new one).
    let gone = |doc: &Document, c: u64| c != 0 && !doc.components.iter().any(|k| k.id == c);
    if s.doc.interfaces.iter().any(|i| gone(&s.doc, i.component)) {
        let doc = s.doc_mut();
        let kept: Vec<Interface> = doc.interfaces.iter().filter(|i| !gone(doc, i.component)).cloned().collect();
        doc.interfaces = kept;
    }
    follow_suppression(s);
    let rows: Vec<u64> = s.doc.imprint_features().filter(|f| !f.suppressed).map(|f| f.id).collect();
    // Imprints on a face find it on the model as this edit left it.
    if !rows.is_empty() && s.model.is_stale() {
        s.refresh();
    }
    for id in rows {
        let Some(run) = s.doc.feature(id).and_then(|f| f.imprint_run()).cloned() else { continue };
        let outcome = match specs(s, &run) {
            Ok(specs) if json!(specs) == run.made_from && !reopened(s, &run) => Ok(()),
            Ok(specs) => remake(s, id, &run, specs).map_err(|e| e.to_string()),
            Err(why) => Err(why),
        };
        let error = outcome.err();
        if run.error != error
            && let Some(r) = s.doc_mut().imprint_run_mut(id)
        {
            r.error = error;
        }
    }
    Ok(())
}

/// A size an imprint keeps: a number (mm) or a length expression of `doc`.
fn length(doc: &Document, v: Option<&Value>, what: &str) -> std::result::Result<f64, String> {
    match v {
        Some(Value::Number(n)) => n.as_f64().ok_or_else(|| format!("`{what}` is no number")),
        Some(Value::String(e)) => doc.eval(e, Kind::Length).map_err(|why| format!("`{what}`: {why}")),
        _ => Err(format!("`{what}` is missing")),
    }
}

fn check(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "interface.check";
    let doc = s.placed_document().into_owned();
    let parts: Vec<u64> = match p.get("part") {
        None | Some(Value::Null) => doc.occurrences.iter().map(|o| o.id).collect(),
        Some(v) => vec![part_occurrence(&doc, v, cmd)?],
    };
    let st = s.model.state();
    let mut clashes = Vec::new();
    let mut notes = Vec::new();
    for row in doc.imprint_features().filter(|f| !f.suppressed) {
        let Some(run) = row.imprint_run() else { continue };
        if !parts.contains(&run.part) && p.get("part").is_some_and(|v| !v.is_null()) {
            continue;
        }
        if let Some(why) = &run.error {
            notes.push(json!({"part": run.part, "interface": run.interface, "note": format!("its holes could not be made again: {why}")}));
        }
        if let Ok(specs) = specs(s, run) {
            notes.extend(missed(&specs, run.part, &run.interface));
        }
        notes.extend(taken_notes(&run.taken, run.part, &run.interface));
    }
    for occ in parts {
        let Some(comp) = component_of(&doc, occ) else { continue };
        for iface in interfaces_of(s, &doc, comp).map_err(|why| bad(cmd, why))? {
            if !iface.imprints.iter().any(|i| i.kind == ImprintKind::Keepout) {
                continue;
            }
            let (r, at, axis) = resolve(s, &doc, occ, &iface.name).map_err(|why| bad(cmd, why))?;
            for (imprint, start, end) in r.imprints.iter().filter(|(i, ..)| i.kind == ImprintKind::Keepout) {
                let at_what = |what: &str| format!("keep-out `{}`: {what}", imprint.name);
                let d = length(&doc, imprint.hole.get("diameter"), "diameter").map_err(|why| bad(cmd, at_what(&why)))?;
                let (dir, h) = match end {
                    Some(end) => (if *end >= *start { axis } else { -axis }, (end - start).abs()),
                    None => (
                        if imprint.against { -axis } else { axis },
                        length(&doc, imprint.hole.get("depth"), "depth").map_err(|why| bad(cmd, at_what(&why)))?,
                    ),
                };
                let room = solidcraft_kernel::cylinder(at + axis * *start, dir, d / 2.0, h).map_err(|e| bad(cmd, at_what(&e.to_string())))?;
                for b in st.bodies.iter() {
                    let owner = doc.body_component(&b.name, b.feature);
                    if owner == comp {
                        continue;
                    }
                    let Some(back) = solidcraft_doc::mat_inverse(&doc.component_transform(owner)) else { continue };
                    let Ok(local) = solidcraft_kernel::transform_matrix(&room, back) else { continue };
                    let taken = match solidcraft_kernel::boolean(&b.body, &local, solidcraft_kernel::BoolOp::Intersect) {
                        Ok(Some(x)) => solidcraft_kernel::measure(&x).map(|m| m.volume).unwrap_or(0.0),
                        _ => 0.0,
                    };
                    if taken > 1e-9 {
                        clashes.push(json!({"part": occ, "interface": iface.name, "imprint": imprint.name, "body": b.name, "volume": tidy(taken)}));
                    }
                }
            }
        }
    }
    Ok(json!({"clashes": clashes, "notes": notes}))
}

#[cfg(test)]
#[path = "interfaces_tests.rs"]
mod tests;
