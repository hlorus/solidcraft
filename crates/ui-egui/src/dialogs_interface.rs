//! Part interfaces (prototype; `interface.define`, `interface.place`): the forms that keep an
//! interface on a part and place it against the bodies it drills into. An imprint row opens the
//! place form again, and OK changes that row where it is.
use std::collections::BTreeMap;

use crate::dialogs::tool_body::ToolBody;
use crate::{
    SolveApp,
    dialogs::Kind,
    selection::{BODIES, EDGES, FACES, OCCURRENCES, SelInput, VERTICES},
    tool_form::{Accessory, Field},
};
use cad_values::Vec3;
use serde_json::{Map, Value, json};
use solidcraft_engine::{
    Sel,
    doc::{FeatureKind, Imprint, ImprintKind, Interface},
};

/// The place form: the part (an occurrence pick), which of its interfaces, and the bodies.
#[derive(Clone, Debug, Default)]
pub struct Place {
    pub interface: String,
    /// The edited row's targets per imprint, and all of them together: kept while the picked
    /// bodies are those.
    loaded: Option<(Vec<String>, BTreeMap<String, Vec<String>>)>,
}

/// The define form: the part, the interface's name, its frame and its imprints.
#[derive(Clone, Debug)]
pub struct Define {
    pub name: String,
    pub at: [String; 3],
    pub axis: usize,
    /// An axis none of the choices names, kept as it was defined.
    custom_axis: Option<[String; 3]>,
    /// A frame at a joint origin, kept as it was defined.
    origin: Option<String>,
    /// How deep placing commands set it into its seat by default; empty: not said.
    pub depth: String,
    pub imprints: Vec<Row>,
    /// The component and name of the interface last read into the form.
    loaded: Option<(u64, String)>,
    /// The pick the frame was last taken from.
    frame_from: Option<Sel>,
    next: u32,
}

/// One imprint of the define form; `rest` keeps `solid.hole` parameters the form doesn't show.
#[derive(Clone, Debug)]
pub struct Row {
    key: u32,
    pub name: String,
    pub kind: usize,
    pub diameter: String,
    pub depth: String,
    pub start: String,
    /// Where it ends: then it cuts from its start to here, and has no depth.
    pub end: String,
    /// Which body placing commands put it into: 0 not said, 1 its seat, 2 the next one.
    pub into: usize,
    pub against: bool,
    rest: Map<String, Value>,
}

const KINDS: [(ImprintKind, &str); 4] =
    [(ImprintKind::Hole, "Hole"), (ImprintKind::Seat, "Seat"), (ImprintKind::Sink, "Sink"), (ImprintKind::Keepout, "Keep-out")];
/// Which body placing commands put an imprint into.
const INTO: [(&str, &str); 2] = [("seat", "Its seat"), ("next", "The next part")];
const AXES: [(&str, [&str; 3]); 6] = [
    ("+Z", ["0", "0", "1"]),
    ("−Z", ["0", "0", "-1"]),
    ("+X", ["1", "0", "0"]),
    ("−X", ["-1", "0", "0"]),
    ("+Y", ["0", "1", "0"]),
    ("−Y", ["0", "-1", "0"]),
];

impl Row {
    fn new(key: u32, name: &str) -> Row {
        Row {
            key,
            name: name.into(),
            kind: 0,
            diameter: "1 mm".into(),
            depth: String::new(),
            start: "0 mm".into(),
            end: String::new(),
            into: 0,
            against: true,
            rest: Map::new(),
        }
    }
}

impl Default for Define {
    fn default() -> Self {
        Define {
            name: String::new(),
            at: ["0 mm".into(), "0 mm".into(), "0 mm".into()],
            axis: 0,
            custom_axis: None,
            origin: None,
            depth: String::new(),
            imprints: vec![Row::new(0, "Hole")],
            loaded: None,
            frame_from: None,
            next: 1,
        }
    }
}

pub fn start(_: &SolveApp, id: &str) -> Option<(Kind, Vec<SelInput>)> {
    match id {
        "interface.place" => Some((
            Kind::PlaceInterface(Place::default()),
            vec![SelInput::new("ui.interface.part", OCCURRENCES, false), SelInput::new("ui.interface.into", BODIES, true)],
        )),
        "interface.define" => Some((
            Kind::DefineInterface(Define::default()),
            vec![SelInput::new("ui.interface.part", OCCURRENCES, false), SelInput::new("ui.interface.frame_from", EDGES | FACES | VERTICES, false)],
        )),
        _ => None,
    }
}

/// The picked part: its occurrence and its component.
fn part(app: &SolveApp, inputs: &[SelInput]) -> Option<(u64, u64)> {
    let [Sel::Occurrence { path }] = crate::selection::items(inputs, 0) else { return None };
    let occurrence = *path.last()?;
    let component = app.session.doc.occurrences.iter().find(|o| o.id == occurrence)?.component;
    Some((occurrence, component))
}

fn interfaces(app: &SolveApp, component: u64) -> Vec<&Interface> {
    app.session.doc.interfaces.iter().filter(|i| i.component == component).collect()
}

/// The interfaces a part can be placed with: its own, or its linked design's.
fn placeable(app: &SolveApp, component: u64) -> Vec<String> {
    solidcraft_engine::part_interfaces(&app.session, component).into_iter().map(|i| i.name).collect()
}

/// A length in millimetres as the form shows it.
fn mm(v: f64) -> String {
    let v = (v * 1e6).round() / 1e6;
    format!("{} mm", if v == 0.0 { 0.0 } else { v })
}

/// The frame a pick gives, in the part's own coordinates: a round edge or a cylinder, cone or
/// torus face its centre and axis, a vertex its point.
fn frame_of(app: &SolveApp, occurrence: u64, pick: &Sel) -> Option<(Vec3, Option<Vec3>)> {
    let (at, axis) = match pick {
        Sel::Vertex { point, .. } => (*point, None),
        other => crate::dialogs::round_axis(&app.session, other).map(|(o, d)| (o, Some(d)))?,
    };
    let doc = &app.session.doc;
    let back = solidcraft_engine::doc::mat_inverse(&solidcraft_engine::doc::joints::occurrence_world(doc, occurrence))?;
    Some((solidcraft_engine::doc::apply_point(&back, at), axis.map(|d| solidcraft_engine::doc::apply_vector(&back, d))))
}

fn bodies(inputs: &[SelInput]) -> Vec<String> {
    let mut names: Vec<String> =
        crate::selection::items(inputs, 1).iter().filter_map(|s| if let Sel::Body { name } = s { Some(name.clone()) } else { None }).collect();
    names.sort();
    names.dedup();
    names
}

pub fn place_rows(app: &SolveApp, host: &mut impl ToolBody, k: &mut Place, inputs: &[SelInput]) -> bool {
    let Some((_, component)) = part(app, inputs) else {
        host.show([Field::status("interface_pick_part", "Pick the part to place: a body of it, or its Browser row.")]);
        return false;
    };
    let names = placeable(app, component);
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    if names.is_empty() {
        host.show([Field::warning("interface_none", "This part has no interface: define one on it first.")]);
        return false;
    }
    let mut chosen = names.iter().position(|n| *n == k.interface).unwrap_or(0);
    let enter = host.show([Field::choice("interface_name", "Interface", &mut chosen, &names)]);
    k.interface = names[chosen].to_owned();
    enter
}

/// `interface.place`, or with `feature` the change of that imprint row.
pub fn place_commands(app: &SolveApp, k: &Place, inputs: &[SelInput], feature: Option<u64>) -> Result<Vec<(String, Value)>, String> {
    let (occurrence, _) = part(app, inputs).ok_or("Pick the part to place.")?;
    if k.interface.is_empty() {
        return Err("This part has no interface: define one on it first.".into());
    }
    let picked = bodies(inputs);
    if picked.is_empty() {
        return Err("Pick the bodies its holes go into.".into());
    }
    let targets = match &k.loaded {
        // An edited row keeps each imprint's own bodies while the picks are the same.
        Some((all, each)) if *all == picked => json!(each),
        _ => json!(picked),
    };
    let mut params = json!({"part": occurrence, "interface": k.interface, "targets": targets});
    if let Some(id) = feature {
        params["feature"] = json!(id);
    }
    Ok(vec![("interface.place".into(), params)])
}

/// An imprint row opens the place form with its part, interface and bodies.
pub fn for_feature(app: &SolveApp, kind: &FeatureKind) -> Option<(Kind, Vec<SelInput>, Map<String, Value>)> {
    let FeatureKind::Imprint { run } = kind else { return None };
    let (_, mut inputs) = start(app, "interface.place")?;
    let mut all: Vec<String> = run.targets.values().flatten().cloned().collect();
    all.sort();
    all.dedup();
    inputs[0].items = vec![Sel::Occurrence { path: vec![run.part] }];
    inputs[1].items = all.iter().map(|name| Sel::Body { name: name.clone() }).collect();
    let place = Place { interface: run.interface.clone(), loaded: Some((all, run.targets.clone())) };
    Some((Kind::PlaceInterface(place), inputs, Map::new()))
}

/// Read the part's interface `k.name` into the form.
fn load(k: &mut Define, iface: &Interface) {
    k.at = iface.at.clone();
    k.origin = iface.origin.clone();
    k.depth = iface.depth.clone().unwrap_or_default();
    match AXES.iter().position(|(_, a)| a.iter().zip(&iface.axis).all(|(x, y)| y.trim() == *x)) {
        Some(i) => (k.axis, k.custom_axis) = (i, None),
        None => (k.axis, k.custom_axis) = (AXES.len(), Some(iface.axis.clone())),
    }
    k.imprints = iface
        .imprints
        .iter()
        .enumerate()
        .map(|(i, imprint)| {
            let mut rest = imprint.hole.clone();
            let mut take = |key: &str| rest.remove(key).map(|v| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string())).unwrap_or_default();
            let (diameter, depth) = (take("diameter"), take("depth"));
            Row {
                key: i as u32,
                name: imprint.name.clone(),
                kind: KINDS.iter().position(|(kind, _)| *kind == imprint.kind).unwrap_or(0),
                diameter,
                depth,
                start: imprint.start.clone().unwrap_or_else(|| "0 mm".into()),
                end: imprint.end.clone().unwrap_or_default(),
                into: INTO.iter().position(|(v, _)| imprint.into.as_deref() == Some(*v)).map_or(0, |i| i + 1),
                against: imprint.against,
                rest,
            }
        })
        .collect();
    k.next = k.imprints.len() as u32;
}

pub fn define_rows(app: &SolveApp, host: &mut impl ToolBody, k: &mut Define, inputs: &[SelInput]) -> bool {
    let Some((occurrence, component)) = part(app, inputs) else {
        host.show([Field::status("interface_pick_part", "Pick the part the interface belongs to: a body of it, or its Browser row.")]);
        return false;
    };
    let existing: Vec<String> = interfaces(app, component).iter().map(|i| i.name.clone()).collect();
    if k.name.trim().is_empty()
        && let Some(first) = existing.first()
    {
        k.name = first.clone();
    }
    // A part and a name it already has: its interface, to change.
    let wanted = (component, k.name.trim().to_owned());
    if k.loaded.as_ref() != Some(&wanted) {
        if let Some(iface) = app.session.doc.interface(component, &wanted.1) {
            load(k, iface);
        }
        k.loaded = Some(wanted);
    }
    // A new pick for the frame: its point, and its axis when it has one, in the part's coordinates.
    if let [pick] = crate::selection::items(inputs, 1)
        && k.frame_from.as_ref() != Some(pick)
    {
        if let Some((at, axis)) = frame_of(app, occurrence, pick) {
            k.at = [mm(at.x), mm(at.y), mm(at.z)];
            k.origin = None;
            if let Some(d) = axis {
                let unit = |x: &str| x.parse::<f64>().unwrap_or(0.0);
                match AXES.iter().position(|(_, a)| (unit(a[0]) * d.x + unit(a[1]) * d.y + unit(a[2]) * d.z) > 1.0 - 1e-9) {
                    Some(i) => (k.axis, k.custom_axis) = (i, None),
                    None => {
                        let tidy = |v: f64| format!("{}", (v * 1e9).round() / 1e9);
                        (k.axis, k.custom_axis) = (AXES.len(), Some([tidy(d.x), tidy(d.y), tidy(d.z)]));
                    }
                }
            }
        }
        k.frame_from = Some(pick.clone());
    }
    let mut enter = host.show([Field::text("interface_name", "Name", &mut k.name, "Pivot")]);
    if !existing.is_empty() {
        let note = format!("On this part: {}", existing.join(", "));
        host.show([Field::status("interface_existing", &note)]);
    }

    let mut axes: Vec<&str> = AXES.iter().map(|(label, _)| *label).collect();
    if k.custom_axis.is_some() {
        axes.push("As defined");
    }
    let frame = match &k.origin {
        Some(origin) => {
            let note = format!("At the joint origin {origin}");
            host.show([Field::status("interface_origin", &note)]);
            false
        }
        None => {
            let [x, y, z] = &mut k.at;
            host.show([Field::section(
                "interface_frame",
                "Frame",
                true,
                vec![
                    Field::expr("interface_x", "X", x, ""),
                    Field::expr("interface_y", "Y", y, ""),
                    Field::expr("interface_z", "Z", z, ""),
                    Field::choice("interface_axis", "Axis", &mut k.axis, &axes),
                ],
            )])
        }
    };
    enter |= frame;

    let kinds: Vec<&str> = KINDS.iter().map(|(_, label)| *label).collect();
    let intos: Vec<&str> = std::iter::once("Not said").chain(INTO.iter().map(|(_, label)| *label)).collect();
    enter |= host.show([Field::expr("interface_depth", "Default depth", &mut k.depth, "how deep it sits, when placed")]);
    let titles: Vec<String> = k.imprints.iter().map(|r| if r.name.trim().is_empty() { "Imprint".into() } else { r.name.clone() }).collect();
    let ids: Vec<[String; 9]> = k
        .imprints
        .iter()
        .map(|r| ["heading", "name", "kind", "diameter", "depth", "start", "end", "into", "against"].map(|role| format!("imprint_{}_{role}", r.key)))
        .collect();
    let count = k.imprints.len();
    let mut removed = vec![false; count];
    let mut fields = Vec::new();
    for (((row, [heading, name, kind, diameter, depth, start, end, into, against]), title), remove) in
        k.imprints.iter_mut().zip(&ids).zip(&titles).zip(&mut removed)
    {
        fields.extend([
            Field::accessory(heading, Accessory::RemovableHeading { title, action_name: heading, tooltip: "Remove this imprint", removed: remove }),
            Field::text(name, "Name", &mut row.name, "Hole"),
            Field::choice(kind, "Kind", &mut row.kind, &kinds),
            Field::expr(diameter, "Diameter", &mut row.diameter, ""),
            Field::expr(depth, "Depth", &mut row.depth, "through"),
            Field::expr(start, "Start", &mut row.start, ""),
            Field::expr(end, "End", &mut row.end, "none: from its depth"),
            Field::choice(into, "Goes into", &mut row.into, &intos),
            Field::toggle(against, "Against the axis", &mut row.against),
        ]);
    }
    let mut add = false;
    fields.push(Field::action("interface_add_imprint", "Add Imprint", count < 20, &mut add));
    enter |= host.show([Field::section("interface_imprints", "Imprints", true, fields)]);
    if let Some(i) = removed.iter().position(|r| *r) {
        k.imprints.remove(i);
    }
    if add {
        let key = k.next;
        k.next += 1;
        k.imprints.push(Row::new(key, &format!("Hole {}", k.imprints.len() + 1)));
    }
    enter
}

pub fn define_commands(app: &SolveApp, k: &Define, inputs: &[SelInput]) -> Result<Vec<(String, Value)>, String> {
    let (_, component) = part(app, inputs).ok_or("Pick the part the interface belongs to.")?;
    let name = k.name.trim();
    if name.is_empty() {
        return Err("Give the interface a name.".into());
    }
    if k.imprints.is_empty() {
        return Err("Add an imprint.".into());
    }
    let imprints: Vec<Value> = k
        .imprints
        .iter()
        .map(|r| {
            let kind = KINDS.get(r.kind).map_or(ImprintKind::Hole, |(kind, _)| *kind);
            let mut hole = r.rest.clone();
            let end = Some(r.end.trim().to_owned()).filter(|e| !e.is_empty());
            for (key, value) in [("diameter", &r.diameter), ("depth", &r.depth)] {
                // An end gives its length: a depth would be refused.
                if !value.trim().is_empty() && !(key == "depth" && end.is_some()) {
                    hole.insert(key.into(), json!(value.trim()));
                }
            }
            if kind != ImprintKind::Keepout && !hole.contains_key("type") {
                hole.insert("type".into(), json!("simple"));
            }
            let imprint = Imprint {
                name: r.name.trim().to_owned(),
                kind,
                start: Some(r.start.trim().to_owned()).filter(|s| !s.is_empty()),
                end,
                into: r.into.checked_sub(1).and_then(|i| INTO.get(i)).map(|(v, _)| (*v).to_owned()),
                against: r.against,
                open: false,
                flip: false,
                at_face: None,
                section: Vec::new(),
                arcs: Vec::new(),
                hole,
            };
            json!(imprint)
        })
        .collect();
    let mut params = json!({"name": name, "component": component, "imprints": imprints});
    if !k.depth.trim().is_empty() {
        params["depth"] = json!(k.depth.trim());
    }
    match &k.origin {
        Some(origin) => params["origin"] = json!(origin),
        None => {
            let axis = match (AXES.get(k.axis), &k.custom_axis) {
                (Some((_, axis)), _) => axis.map(str::to_owned),
                (None, Some(axis)) => axis.clone(),
                (None, None) => AXES[0].1.map(str::to_owned),
            };
            params["at"] = json!(k.at);
            params["axis"] = json!(axis);
        }
    }
    Ok(vec![("interface.define".into(), params)])
}

#[cfg(test)]
#[path = "dialogs_interface_tests.rs"]
mod tests;
