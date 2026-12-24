//! Part interfaces (prototype): where a part meets the parts around it, and what those parts must
//! have there.
//!
//! An [`Interface`] belongs to a component (a part): a frame on it (a point and an axis in the
//! component's coordinates, as expressions of the design's parameters, or a named joint origin of
//! the part) and the [`Imprint`]s it asks of the parts it is placed against. An imprint is
//! semantic: a hole, a seat or a sink, given as `solid.hole`'s own parameters (a diameter, a
//! tapped thread, a clearance fit, a head's recess, a depth), so what it makes stays a hole the
//! design knows as one; a keep-out is a space no other part may take, and cuts nothing.
//!
//! Placing an interface against target bodies keeps a [`FeatureKind::Imprint`] row in the
//! timeline: the part's occurrence, the interface and the bodies each imprint goes into. The holes
//! it made follow it as ordinary features, which build with or without it; the engine makes them
//! again when the part moves or the values they were made from change.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Document, Feature, FeatureKind};

/// Where a part meets another and what the other must have there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Interface {
    pub name: String,
    /// The component whose part it is (0: the design itself).
    #[serde(default)]
    pub component: u64,
    /// The frame's point, in the component's coordinates: length expressions.
    #[serde(default = "origin")]
    pub at: [String; 3],
    /// The frame's axis (z), in the component's coordinates: expressions without a unit.
    #[serde(default = "z_axis")]
    pub axis: [String; 3],
    /// A joint origin of the part, by name, instead of `at` and `axis`: its frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// How deep a placing command sets the frame into the body the part goes into, unless told
    /// otherwise (a length expression): a screw's head flush, half a pin. The engine doesn't read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<String>,
    #[serde(default)]
    pub imprints: Vec<Imprint>,
}

fn origin() -> [String; 3] {
    ["0 mm".into(), "0 mm".into(), "0 mm".into()]
}

fn z_axis() -> [String; 3] {
    ["0".into(), "0".into(), "1".into()]
}

/// What a kind of imprint means. Holes, seats and sinks are cut as holes; a keep-out is not cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImprintKind {
    /// A hole the part goes through or into: a pivot hole, a clearance hole, a tapped hole.
    #[default]
    Hole,
    /// A hole with the recess a head or a shoulder sits in: a counterbore, a countersink.
    Seat,
    /// A pocket that leaves room around the part: a wheel's sink.
    Sink,
    /// Room no other part may take: checked, never cut.
    Keepout,
    /// A recess of any section turned about the axis: a chamfer, a cone, a cove ([`Imprint::section`]).
    Turned,
}

/// Which face of each target an imprint starts on ([`Imprint::at_face`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaceSide {
    /// Where the axis first goes into the target.
    Near,
    /// Where the axis last comes out of it.
    Far,
}

/// A round segment of a turned imprint's section: between two neighbouring points of it, through
/// a third.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TurnedArc {
    /// `[r, w]`, as the section's points are.
    pub through: [serde_json::Value; 2],
    /// The indices of the section's points it joins: `[i, i + 1]`.
    pub between: [usize; 2],
}

/// What an interface asks of a part it is placed against.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Imprint {
    pub name: String,
    #[serde(default)]
    pub kind: ImprintKind,
    /// Where it starts along the axis from the frame's point: a length expression (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    /// Where it ends along the axis from the frame's point (a length expression): it then cuts
    /// exactly from its start to here, whatever faces its targets have there, which way `against`
    /// says or not. A seat under a head, a pin's hole, a wheel's room: where the part is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
    /// Which body a placing command puts it into: `seat`, the body the part sits in, or `next`, the
    /// next body along the axis beyond it (a tapped part, a located part). The engine doesn't read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<String>,
    /// Goes against the axis instead of along it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub against: bool,
    /// A sink from its start to its end that cuts on without end, out of each target it overlaps:
    /// by that target's nearer face along the axis, or the other way with `flip`. A wheel's room
    /// sunk into a plate opens towards the train, not only round the wheel.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    /// An open sink leaves each target by its farther face along the axis instead.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flip: bool,
    /// Its entry (where it starts) is where its axis crosses each target's nearer or farther face
    /// along the axis (against it with `against`), wherever that target is: `start` and `end` then
    /// measure from that face, positive into the target. A chamfer on a plate's face round a bush
    /// pressed into it, wherever the plate's face is. A target its axis crosses no face of is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_face: Option<FaceSide>,
    /// A turned imprint's section, from its entry: `[r, w]` pairs, a radius from the axis and a
    /// depth along it into the target (each a number, mm, or a length expression). It is closed
    /// along the axis and turned about it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub section: Vec<[serde_json::Value; 2]>,
    /// The round segments of a turned imprint's section; the others are straight.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arcs: Vec<TurnedArc>,
    /// `solid.hole`'s parameters for it, without its position, direction and targets: `diameter`
    /// or `thread` or `clearance` (with `fit`), `head`, `type`, `cb_diameter`, `cb_depth`,
    /// `cs_diameter`, `cs_angle`, `depth` (none: through), …; strings in it may be expressions of
    /// the design's parameters. A keep-out's `diameter` and `depth` are its room.
    /// A turned imprint has none: its section is its size.
    #[serde(default)]
    pub hole: serde_json::Map<String, serde_json::Value>,
}

/// An interface placed against target bodies, as its [`FeatureKind::Imprint`] row keeps it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImprintRun {
    /// The occurrence of the part whose interface it is (0: the design itself).
    #[serde(default)]
    pub part: u64,
    /// The interface, by name, of the occurrence's component.
    pub interface: String,
    /// The bodies each imprint goes into, by the imprint's name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub targets: BTreeMap<String, Vec<String>>,
    /// The holes it made, in timeline order: the features that follow the row.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<u64>,
    /// The parameters the holes were made with: when what they would be made with now differs,
    /// they are made again.
    #[serde(default)]
    pub made_from: serde_json::Value,
    /// The rooms (sinks from their start to their end) it made nothing of in a target because the
    /// target is already open there, `[imprint, target]`: their span lies in a hole of it (a pivot's
    /// room in the bore of a bush another part placed). It cuts them once the target closes there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub taken: Vec<[String; 2]>,
    /// Why making them again last failed: the holes stay those made before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

// The row names its occurrence and bodies itself; the holes it made are walked as features.
impl crate::walk::Walk for ImprintRun {}

impl Feature {
    /// The run of an interface placed against bodies.
    pub fn imprint_run(&self) -> Option<&ImprintRun> {
        match &self.kind {
            FeatureKind::Imprint { run } => Some(run),
            _ => None,
        }
    }

    /// The features a row made that follow it: a plugin's run's, or an interface's holes.
    pub fn made_features(&self) -> &[u64] {
        match &self.kind {
            FeatureKind::Plugin { run } => &run.features,
            FeatureKind::Imprint { run } => &run.features,
            _ => &[],
        }
    }
}

impl Document {
    /// The interface `name` of `component`.
    pub fn interface(&self, component: u64, name: &str) -> Option<&Interface> {
        self.interfaces.iter().find(|i| i.component == component && i.name == name)
    }

    /// The interfaces placed against bodies, in timeline order.
    pub fn imprint_features(&self) -> impl Iterator<Item = &Feature> {
        self.features.iter().filter(|f| matches!(f.kind, FeatureKind::Imprint { .. }))
    }

    pub fn imprint_run_mut(&mut self, id: u64) -> Option<&mut ImprintRun> {
        match self.features.iter_mut().find(|f| f.id == id).map(|f| &mut f.kind) {
            Some(FeatureKind::Imprint { run }) => Some(run),
            _ => None,
        }
    }

    /// The features rows made (plugins' runs, interfaces' holes): shown as the row that made them.
    pub fn made_by_rows(&self) -> impl Iterator<Item = u64> + '_ {
        self.features.iter().flat_map(|f| f.made_features().iter().copied())
    }
}
