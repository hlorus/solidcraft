//! The interface forms: defined, placed, and an imprint row opened again and changed where it is.
use serde_json::json;
use solidcraft_engine::Sel;

use crate::SolveApp;
use crate::dialogs::{Kind, apply_commands, for_feature as edit_dialog};
use crate::test_support::run_all;

/// A 20 × 20 × 2 mm plate whose top is at z = 0, and a part "Wheel" above it. → its occurrence.
fn plate_and_wheel(app: &mut SolveApp) -> u64 {
    app.run("solid.box", json!({"length": 20, "width": 20, "height": 2, "corner": [-10, -10, -2], "body_name": "Plate"})).unwrap();
    let wheel = app.run("component.create", json!({"name": "Wheel"})).unwrap();
    app.run("solid.box", json!({"length": 4, "width": 4, "height": 1, "corner": [-2, -2, 0.5]})).unwrap();
    app.run("component.activate", json!({"component": "root"})).unwrap();
    wheel["occurrence"].as_u64().unwrap()
}

fn plate_volume(app: &mut SolveApp) -> f64 {
    app.session.execute("inspect.measure", &json!({"body": "Plate"})).unwrap()["bodies"][0]["volume_mm3"].as_f64().unwrap()
}

#[test]
fn an_interface_is_defined_placed_and_its_row_changed_through_the_forms() {
    let mut app = SolveApp::new(Default::default(), Default::default());
    let wheel = plate_and_wheel(&mut app);

    // Define: the part picked, a name, one through hole and a sink of 6 mm, 0.3 mm deep.
    app.start("interface.define");
    let mut d = app.dialog.clone().expect("the define form opens");
    d.inputs[0].items = vec![Sel::Occurrence { path: vec![wheel] }];
    let Kind::DefineInterface(k) = &mut d.kind else { panic!("wrong form") };
    k.name = "Pivot".into();
    k.imprints[0].diameter = "0.5 mm".into();
    k.imprints.push(k.imprints[0].clone());
    let sink = k.imprints.last_mut().unwrap();
    (sink.name, sink.kind, sink.diameter, sink.depth) = ("Sink".into(), 2, "6 mm".into(), "0.3 mm".into());
    let c = apply_commands(&app, &d).unwrap();
    assert_eq!(c[0].0, "interface.define");
    run_all(&mut app, c);
    let component = app.session.doc.occurrences.iter().find(|o| o.id == wheel).unwrap().component;
    let iface = app.session.doc.interface(component, "Pivot").expect("defined");
    assert_eq!(iface.imprints.len(), 2);
    assert_eq!(iface.imprints[1].hole["depth"], json!("0.3 mm"));

    // The define form reads it back to change it.
    let mut form = super::Define::default();
    super::load(&mut form, app.session.doc.interface(component, "Pivot").unwrap());
    assert_eq!(
        form.imprints.iter().map(|r| (r.name.as_str(), r.kind, r.depth.as_str())).collect::<Vec<_>>(),
        [("Hole", 0, ""), ("Sink", 2, "0.3 mm")]
    );
    assert_eq!(form.imprints[0].diameter, "0.5 mm");

    // A frame taken from a corner of the part, in its own coordinates (it isn't moved: the same).
    let corner = super::frame_of(&app, wheel, &Sel::Vertex { body: String::new(), point: cad_values::Vec3::new(2.0, 2.0, 1.5) });
    assert_eq!(corner.map(|(at, axis)| ([at.x, at.y, at.z], axis.is_none())), Some(([2.0, 2.0, 1.5], true)));
    assert_eq!(super::mm(1.5), "1.5 mm");
    assert_eq!(super::placeable(&app, component), ["Pivot"], "what Place Interface offers");

    // Place it against the plate.
    app.dialog = None;
    app.start("interface.place");
    let mut d = app.dialog.clone().expect("the place form opens");
    d.inputs[0].items = vec![Sel::Occurrence { path: vec![wheel] }];
    d.inputs[1].items = vec![Sel::Body { name: "Plate".into() }];
    let Kind::PlaceInterface(k) = &mut d.kind else { panic!("wrong form") };
    k.interface = "Pivot".into();
    let c = apply_commands(&app, &d).unwrap();
    assert_eq!(c[0].0, "interface.place");
    run_all(&mut app, c);
    let pi = std::f64::consts::PI;
    let drilled = 800.0 - pi * 9.0 * 0.3 - pi * 0.0625 * 1.7;
    assert!((plate_volume(&mut app) - drilled).abs() < 1e-4);

    // The imprint row opens the place form with its part, interface and bodies; OK changes it.
    let row = app.session.doc.imprint_features().next().unwrap().id;
    let mut edit = edit_dialog(&app, row, None).expect("the row opens its form");
    let Kind::PlaceInterface(k) = &edit.kind else { panic!("wrong edit form") };
    assert_eq!(k.interface, "Pivot");
    assert_eq!(edit.inputs[0].items, [Sel::Occurrence { path: vec![wheel] }]);
    assert_eq!(edit.inputs[1].items, [Sel::Body { name: "Plate".into() }]);
    let c = apply_commands(&app, &edit).unwrap();
    assert_eq!(c[0].0, "interface.place", "not a redefine: the row is changed by its own command");
    assert_eq!(c[0].1["feature"], json!(row));
    assert_eq!(c[0].1["targets"], json!({"Hole": ["Plate"], "Sink": ["Plate"]}), "each imprint keeps its bodies");
    edit.inputs[1].items.clear();
    assert!(apply_commands(&app, &edit).is_err(), "no bodies: nothing to drill");
}
