//! Handles in the view for a plugin dialog's number fields marked `x-solidcraft-handle`: an arrow
//! along an axis for a distance, a ring about it for an angle. Where each sits comes from the
//! entry's preview: its result's `handles.<field>` gives an `origin` and an `axis` in the design's
//! millimetres, and a field it gives none for shows no handle. A drag sets the field to its value
//! when the drag began plus the change (along the axis in mm, or the turn about it in degrees),
//! within the field's limits, as typing it would; the preview follows. While a drag runs the
//! handle stays where it began, since the preview trails the value.

use cad_values::Vec3;
use egui::Pos2;
use serde_json::Value;

use crate::SolveApp;
use crate::gizmo::{Change, Triad};
use crate::plugin_menu::HandleKind;
use crate::viewport::Proj;

/// A field's handle where the preview puts it.
pub(crate) struct Placed {
    pub(crate) key: String,
    pub(crate) kind: HandleKind,
    pub(crate) value: f64,
    pub(crate) axis: Vec3,
    pub(crate) triad: Triad,
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x)
}

fn unit(a: Vec3) -> Option<Vec3> {
    let n = dot(a, a).sqrt();
    (n.is_finite() && n > 1e-12).then(|| a / n)
}

/// A right-handed frame whose Z is `axis`.
fn frame(axis: Vec3) -> Option<[Vec3; 3]> {
    let z = unit(axis)?;
    let across = if z.x.abs() < 0.9 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
    let x = unit(cross(across, z))?;
    Some([x, cross(z, x), z])
}

/// The previewed dialog's handles, where its preview's result puts them.
pub(crate) fn placed(app: &SolveApp) -> Vec<Placed> {
    let Some(handles) = app.preview.plugin_result.as_ref().and_then(|r| r.get("handles")) else { return Vec::new() };
    let point = |v: &Value| serde_json::from_value::<Vec3>(v.clone()).ok().filter(|p| p.is_finite());
    crate::plugin_menu::handle_fields(app)
        .into_iter()
        .filter_map(|(key, kind, value)| {
            let at = handles.get(&key)?;
            let (center, axis) = (point(at.get("origin")?)?, point(at.get("axis")?)?);
            let frame = frame(axis)?;
            let arrow = kind == HandleKind::Arrow;
            let triad = Triad { center, translate: arrow, rotate: !arrow, frame, axes: [false, false, arrow], rings: [false, false, !arrow] };
            Some(Placed { key, kind, value, axis: frame[2], triad })
        })
        .collect()
}

/// Draw the previewed plugin dialog's handles and apply their drags to its fields.
pub(crate) fn show(app: &mut SolveApp, ui: &mut egui::Ui, painter: &egui::Painter, proj: &Proj) {
    let Some(dialog) = crate::plugin_menu::previewed(app) else { return };
    let step = crate::canvas::snap_step(app.cam.half_height());
    for p in placed(app) {
        let id = egui::Id::new(("sc_plugin_handle", dialog, p.key.as_str()));
        let begun = id.with("begun");
        // (the value when the drag began, the handle then)
        let held: Option<(f64, Triad)> = ui.data(|d| d.get_temp(begun));
        let triad = held.map_or(p.triad, |(_, t)| t);
        let Some(drag) = crate::gizmo::show(ui, painter, proj, id, &triad, step) else { continue };
        if drag.started || held.is_none() {
            ui.data_mut(|d| d.insert_temp(begun, (p.value, triad)));
        }
        let base = held.map_or(p.value, |(v, _)| v);
        let change = match (p.kind, drag.change) {
            (HandleKind::Arrow, Change::Translate(by)) => Some(dot(by, p.axis)),
            (HandleKind::Ring, Change::Rotate { axis: 2, angle }) => Some(angle.to_degrees()),
            _ => None,
        };
        if let Some(change) = change {
            crate::plugin_menu::set_number(app, dialog, &p.key, base + change);
        }
        if drag.done {
            ui.data_mut(|d| d.remove::<(f64, Triad)>(begun));
        }
    }
}

/// Whether a press at `p` takes one of the handles (before navigation and picking see it).
pub(crate) fn owns_pointer(app: &SolveApp, proj: &Proj, p: Pos2) -> bool {
    placed(app).iter().any(|h| crate::gizmo::contains_pointer(proj, &h.triad, p))
}
