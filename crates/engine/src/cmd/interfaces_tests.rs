//! Part interfaces (prototype): a part's interface placed against a plate drills its imprints into
//! the plate, and the holes follow the part and the values they were made from.
use serde_json::Value;
use solidcraft_derive::json;

use crate::Session;

fn run(s: &mut Session, command: &str, p: Value) -> Value {
    s.execute(command, &p).unwrap_or_else(|e| panic!("{command} {p}: {e}"))
}

fn volume(s: &Session, name: &str) -> f64 {
    solidcraft_kernel::measure(&s.model.state().body(name).unwrap().body).unwrap().volume
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-4, "{a} != {b}");
}

/// A 20 × 20 × 2 mm plate whose top is at z = 0, and a part "Wheel" above it (a small block from
/// z = 0.5) with an interface "Pivot" at its origin: a 0.5 mm pivot hole through what is below it
/// and a 6 mm sink `sink_d` wide, 0.3 mm deep, from just above the plate. → the wheel's occurrence.
fn plate_and_wheel(s: &mut Session) -> u64 {
    run(s, "parameters.add", json!({"name": "sink_d", "expression": "6 mm"}));
    run(s, "solid.box", json!({"length": 20, "width": 20, "height": 2, "corner": [-10, -10, -2], "body_name": "Plate"}));
    let wheel = run(s, "component.create", json!({"name": "Wheel"}));
    run(s, "solid.box", json!({"length": 4, "width": 4, "height": 1, "corner": [-2, -2, 0.5]}));
    run(s, "component.activate", json!({"component": "root"}));
    run(
        s,
        "interface.define",
        json!({"name": "Pivot", "component": "Wheel", "imprints": [
            {"name": "Pivot hole", "against": true, "hole": {"diameter": "0.5 mm", "type": "simple"}},
            {"name": "Sink", "kind": "sink", "start": "0.2 mm", "against": true, "hole": {"diameter": "sink_d", "depth": "0.3 mm", "type": "simple"}}
        ]}),
    );
    wheel["occurrence"].as_u64().unwrap()
}

/// The plate less the sink and the pivot hole below it.
fn drilled(sink_d: f64) -> f64 {
    let pi = std::f64::consts::PI;
    800.0 - pi * (sink_d / 2.0).powi(2) * 0.3 - pi * 0.25f64.powi(2) * 1.7
}

fn row(s: &Session) -> solidcraft_doc::ImprintRun {
    s.doc.imprint_features().next().and_then(|f| f.imprint_run()).cloned().expect("an imprint row")
}

#[test]
fn an_interface_placed_against_a_plate_drills_its_imprints_and_keeps_a_row_before_them() {
    let mut s = Session::default();
    plate_and_wheel(&mut s);
    let placed = run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Pivot", "targets": ["Plate"]}));
    near(volume(&s, "Plate"), drilled(6.0));
    let r = row(&s);
    assert_eq!(r.features.len(), 2, "{r:?}");
    let at = |id: u64| s.doc.feature_index(id).unwrap();
    let id = placed["feature"].as_u64().unwrap();
    assert_eq!(at(r.features[0]), at(id) + 1, "the holes follow the row");
    assert_eq!(s.doc.feature(id).unwrap().name, "Wheel Pivot");
    let names: Vec<&str> = r.features.iter().map(|f| s.doc.feature(*f).unwrap().name.as_str()).collect();
    assert_eq!(names, ["Pivot Sink", "Pivot Pivot hole"], "blind ones first");
    assert!(s.doc.made_by_rows().count() == 2);
    // A keep-out or an imprint nobody named a body for cuts nothing; a body that isn't there is refused.
    let err = s.execute("interface.place", &json!({"part": "Wheel", "interface": "Pivot", "targets": ["Nothing"]})).unwrap_err();
    assert!(err.to_string().contains("no body `Nothing`"), "{err}");
}

#[test]
fn the_holes_follow_the_part_when_it_moves_and_keep_their_ids() {
    let mut s = Session::default();
    let wheel = plate_and_wheel(&mut s);
    run(&mut s, "interface.place", json!({"part": wheel, "interface": "Pivot", "targets": ["Plate"]}));
    let before = row(&s);
    run(&mut s, "occurrence.ground", json!({"occurrence": wheel, "grounded": false}));
    run(&mut s, "occurrence.move", json!({"occurrence": wheel, "translate": [3, 2, 0]}));
    let after = row(&s);
    assert_eq!(after.features, before.features, "the same holes, made again");
    assert_eq!(after.error, None);
    assert_eq!(after.made_from[0]["hole"]["position"], json!([3.0, 2.0, 0.2]));
    assert_eq!(after.made_from[1]["hole"]["position"], json!([3.0, 2.0, 0.01]));
    near(volume(&s, "Plate"), drilled(6.0));
    // Undo puts the holes back where they were, in one step with the move.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(row(&s).made_from, before.made_from);
}

#[test]
fn a_parameter_the_interface_names_changes_the_hole() {
    let mut s = Session::default();
    plate_and_wheel(&mut s);
    run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Pivot", "targets": {"Sink": ["Plate"]}}));
    assert_eq!(row(&s).features.len(), 1, "only the sink was asked for");
    let pi = std::f64::consts::PI;
    near(volume(&s, "Plate"), 800.0 - pi * 9.0 * 0.3);
    run(&mut s, "parameters.change", json!({"name": "sink_d", "expression": "8 mm"}));
    near(volume(&s, "Plate"), 800.0 - pi * 16.0 * 0.3);
}

#[test]
fn a_row_given_other_targets_changes_where_it_is_and_keeps_its_holes_ids() {
    let mut s = Session::default();
    plate_and_wheel(&mut s);
    let placed = run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Pivot", "targets": {"Sink": ["Plate"]}}));
    let id = placed["feature"].as_u64().unwrap();
    let hole = row(&s).features[0];
    let at = s.doc.feature_index(id).unwrap();
    // As many holes as before: they keep their ids.
    let changed = run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Pivot", "targets": {"Pivot hole": ["Plate"]}, "feature": id}));
    assert_eq!(changed["feature"].as_u64(), Some(id));
    assert_eq!(row(&s).features, [hole], "the same hole, made again");
    let pi = std::f64::consts::PI;
    near(volume(&s, "Plate"), 800.0 - pi * 0.0625 * 2.0);
    // More of them: new ones, and the row stays where it was, one row.
    run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Pivot", "targets": ["Plate"], "feature": id}));
    assert_eq!(row(&s).features.len(), 2);
    assert_eq!(s.doc.feature_index(id), Some(at), "the row stays where it was");
    assert_eq!(s.doc.imprint_features().count(), 1);
    near(volume(&s, "Plate"), drilled(6.0));
    // A change that can't be made leaves the row as it was.
    let err = s.execute("interface.place", &json!({"part": "Wheel", "interface": "Pivot", "targets": ["Nothing"], "feature": id})).unwrap_err();
    assert!(err.to_string().contains("no body `Nothing`"), "{err}");
    assert_eq!(row(&s).features.len(), 2);
    near(volume(&s, "Plate"), drilled(6.0));
}

#[test]
fn an_imprint_whose_axis_misses_its_target_is_refused_saying_so() {
    let mut s = Session::default();
    plate_and_wheel(&mut s);
    // Along the axis instead of against it: up, away from the plate below the part.
    run(
        &mut s,
        "interface.define",
        json!({"name": "Upside down", "component": "Wheel", "imprints": [
            {"name": "Pivot hole", "hole": {"diameter": "0.5 mm", "type": "simple"}}
        ]}),
    );
    let err = s.execute("interface.place", &json!({"part": "Wheel", "interface": "Upside down", "targets": ["Plate"]})).unwrap_err();
    assert!(err.to_string().contains("misses `Plate`"), "{err}");
    near(volume(&s, "Plate"), 800.0);
    assert_eq!(s.doc.imprint_features().count(), 0);
}

#[test]
fn an_imprint_with_an_end_cuts_from_its_start_to_its_end_wherever_the_part_is() {
    let mut s = Session::default();
    let wheel = plate_and_wheel(&mut s);
    // A seat from 1 mm above the frame down to 0.5 mm below it: in the plate (top at z = 0), the
    // half millimetre under the frame, whatever lies above.
    run(
        &mut s,
        "interface.define",
        json!({"name": "Seat", "component": "Wheel", "imprints": [
            {"name": "Seat", "kind": "seat", "start": "1 mm", "end": "-0.5 mm", "hole": {"diameter": "3 mm", "type": "simple"}},
            {"name": "Room", "kind": "keepout", "start": "0 mm", "end": "2 mm", "hole": {"diameter": "6 mm"}}
        ]}),
    );
    run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Seat", "targets": ["Plate"]}));
    let pi = std::f64::consts::PI;
    near(volume(&s, "Plate"), 800.0 - pi * 1.5f64.powi(2) * 0.5);
    // Lowered by 0.3 mm the seat goes 0.3 mm deeper: its end follows the part.
    run(&mut s, "occurrence.ground", json!({"occurrence": wheel, "grounded": false}));
    run(&mut s, "occurrence.move", json!({"occurrence": wheel, "translate": [0, 0, -0.3]}));
    near(volume(&s, "Plate"), 800.0 - pi * 1.5f64.powi(2) * 0.8);
    // An end together with a depth is refused; a span that never reaches its target is too.
    let err = s
        .execute(
            "interface.define",
            &json!({"name": "Both", "component": "Wheel", "imprints": [
            {"name": "X", "end": "1 mm", "hole": {"diameter": "1 mm", "depth": "1 mm"}}]}),
        )
        .unwrap_err();
    assert!(err.to_string().contains("leave out `depth`"), "{err}");
    run(
        &mut s,
        "interface.define",
        json!({"name": "Above", "component": "Wheel", "imprints": [
            {"name": "Air", "start": "1 mm", "end": "2 mm", "hole": {"diameter": "1 mm", "type": "simple"}}]}),
    );
    let err = s.execute("interface.place", &json!({"part": "Wheel", "interface": "Above", "targets": ["Plate"]})).unwrap_err();
    assert!(err.to_string().contains("misses `Plate`") || err.to_string().contains("not between"), "{err}");
}

#[test]
fn an_interface_goes_with_its_component() {
    let mut s = Session::default();
    plate_and_wheel(&mut s);
    let wheel = s.doc.components.iter().find(|c| c.name == "Wheel").map(|c| c.id).unwrap();
    run(&mut s, "component.delete", json!({"component": wheel}));
    assert!(s.doc.interfaces.is_empty(), "{:?}", s.doc.interfaces);
}

#[test]
fn a_room_is_cut_where_it_meets_its_targets_and_not_into_one_it_doesnt_reach() {
    let mut s = Session::default();
    plate_and_wheel(&mut s);
    // A bridge 3 mm above the plate; the wheel's room is two spans: one that reaches into the
    // plate, one that reaches only into the bridge.
    run(&mut s, "solid.box", json!({"length": 20, "width": 20, "height": 1, "corner": [-10, -10, 3], "body_name": "Bridge"}));
    run(
        &mut s,
        "interface.define",
        json!({"name": "Room", "component": "Wheel", "imprints": [
            {"name": "Low", "kind": "sink", "start": "-0.5 mm", "end": "1 mm", "hole": {"diameter": "4 mm", "type": "simple"}},
            {"name": "High", "kind": "sink", "start": "2 mm", "end": "3.5 mm", "hole": {"diameter": "2 mm", "type": "simple"}}
        ]}),
    );
    run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Room", "targets": ["Plate", "Bridge"]}));
    let pi = std::f64::consts::PI;
    near(volume(&s, "Plate"), 800.0 - pi * 4.0 * 0.5);
    near(volume(&s, "Bridge"), 400.0 - pi * 1.0 * 0.5);
    assert_eq!(row(&s).features.len(), 2, "one hole each where it meets");
}

/// A room whose axis misses a target it still reaches into with its side cuts its exact span
/// there; an open one opens out of the faces its footprint finds there. A target beside it that it
/// doesn't reach is left alone.
#[test]
fn a_room_cuts_a_target_beside_its_axis_that_it_reaches_into() {
    let mut s = Session::default();
    plate_and_wheel(&mut s);
    // the room is 4 mm wide about x = y = 0: it reaches 1 mm into "Side" (from x = 1) and into
    // "Shelf" (to x = -1), and not "Far" (3 mm or more from the axis)
    run(&mut s, "solid.box", json!({"length": 4, "width": 10, "height": 1, "corner": [1, -5, 0.1], "body_name": "Side"}));
    run(&mut s, "solid.box", json!({"length": 4, "width": 10, "height": 1, "corner": [-5, -5, 2], "body_name": "Shelf"}));
    run(&mut s, "solid.box", json!({"length": 4, "width": 3, "height": 1, "corner": [2.5, 6, 0.1], "body_name": "Far"}));
    run(
        &mut s,
        "interface.define",
        json!({"name": "Room", "component": "Wheel", "imprints": [
            {"name": "Low", "kind": "sink", "start": "0.2 mm", "end": "0.8 mm", "hole": {"diameter": "4 mm", "type": "simple"}},
            {"name": "High", "kind": "sink", "start": "2.2 mm", "end": "2.6 mm", "open": true, "hole": {"diameter": "4 mm", "type": "simple"}}
        ]}),
    );
    run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Room", "targets": {"Low": ["Side", "Far"], "High": ["Shelf"]}}));
    // the part of a 2 mm circle beyond 1 mm from its centre
    let segment = 4.0 * 0.5f64.acos() - 3f64.sqrt();
    // (each cut starts a run-in of 0.1 µm before the room's start)
    let close = |a: f64, b: f64| assert!((a - b).abs() < 1e-3, "{a} != {b}");
    close(volume(&s, "Side"), 40.0 - segment * 0.6);
    // "High" (2.2 to 2.6 mm, open) out of the shelf's nearer face, its underside at 2 mm
    close(volume(&s, "Shelf"), 40.0 - segment * 0.6);
    near(volume(&s, "Far"), 12.0);
    assert_eq!(row(&s).features.len(), 2, "a hole into each target it reaches");
}

/// The same for a room on a tilted axis: a target beside the axis, reached by the room's side,
/// is cut along the room's span.
#[test]
fn a_room_on_a_tilted_axis_cuts_a_target_beside_it() {
    let mut s = Session::default();
    plate_and_wheel(&mut s);
    // the axis runs in the x-z plane at 45°; "Beside" starts 0.6 mm to its side (y = 0.6)
    run(&mut s, "solid.box", json!({"length": 10, "width": 2.4, "height": 4.5, "corner": [-5, 0.6, 0.5], "body_name": "Beside"}));
    run(
        &mut s,
        "interface.define",
        json!({"name": "Tilted", "component": "Wheel", "at": ["0 mm", "0 mm", "1 mm"], "axis": [1, 0, 1], "imprints": [
            {"name": "Room", "kind": "sink", "start": "0.5 mm", "end": "2 mm", "hole": {"diameter": "2 mm", "type": "simple"}}
        ]}),
    );
    run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Tilted", "targets": ["Beside"]}));
    // the part of a 1 mm circle beyond 0.6 mm from its centre, along 1.5 mm of the axis
    let segment = 0.6f64.acos() - 0.6 * 0.8;
    let cut = 10.0 * 2.4 * 4.5 - volume(&s, "Beside");
    assert!((cut - segment * 1.5).abs() < 1e-3, "cut {cut}");
    assert_eq!(row(&s).features.len(), 1);
}

/// An open sink (a wheel's room sunk into a plate) is cut on through each target it overlaps, out
/// by that target's nearer face along the axis, or, flipped, its farther one; a target it doesn't
/// overlap is left alone.
#[test]
fn an_open_sink_opens_out_of_what_it_overlaps_by_the_nearer_face_or_flipped_the_farther() {
    let pi = std::f64::consts::PI;
    for flip in [false, true] {
        let mut s = Session::default();
        plate_and_wheel(&mut s);
        run(&mut s, "solid.box", json!({"length": 20, "width": 20, "height": 1, "corner": [-10, -10, 3], "body_name": "Bridge"}));
        // 0.1 mm up from the plate's underside (z = -2), and 0.2 mm down from the bridge's top (z = 4)
        run(
            &mut s,
            "interface.define",
            json!({"name": "Room", "component": "Wheel", "imprints": [
                {"name": "In plate", "kind": "sink", "start": "-1.9 mm", "end": "-1.6 mm", "open": true, "flip": flip,
                 "hole": {"diameter": "4 mm", "type": "simple"}},
                {"name": "In bridge", "kind": "sink", "start": "3.6 mm", "end": "3.8 mm", "open": true,
                 "hole": {"diameter": "2 mm", "type": "simple"}}
            ]}),
        );
        run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Room", "targets": ["Plate", "Bridge"]}));
        // down out of the plate's underside from -1.6, or flipped up out of its top from -1.9; each
        // hole starts its run-in (SPAN_RUN_IN) back from there
        let plate_cut = if flip { 1.9 } else { 0.4 };
        near(volume(&s, "Plate"), 800.0 - pi * 4.0 * (plate_cut + super::SPAN_RUN_IN));
        // up out of the bridge's top from 3.6: the nearer face
        near(volume(&s, "Bridge"), 400.0 - pi * 1.0 * (0.4 + super::SPAN_RUN_IN));
        assert_eq!(row(&s).features.len(), 2, "one hole each, into what it overlaps");
    }
    let mut s = Session::default();
    plate_and_wheel(&mut s);
    let refused = |s: &mut Session, imprint: Value| {
        s.execute("interface.define", &json!({"name": "Bad", "component": "Wheel", "imprints": [imprint]})).unwrap_err().to_string()
    };
    let e = refused(&mut s, json!({"name": "R", "kind": "sink", "start": "0 mm", "open": true, "hole": {"diameter": "1 mm"}}));
    assert!(e.contains("from its start to its end"), "{e}");
    let e = refused(&mut s, json!({"name": "R", "kind": "sink", "start": "0 mm", "end": "1 mm", "flip": true, "hole": {"diameter": "1 mm"}}));
    assert!(e.contains("give `open`"), "{e}");
}

/// An open sink whose hole would start on its target's face (a span that starts its run-in above
/// the plate's underside, opened upwards) is drilled from that face, not refused.
#[test]
fn an_open_sink_that_starts_on_a_face_is_drilled_from_it() {
    let mut s = Session::default();
    plate_and_wheel(&mut s);
    run(
        &mut s,
        "interface.define",
        json!({"name": "Room", "component": "Wheel", "imprints": [
            {"name": "On face", "kind": "sink", "start": "-1.9999 mm", "end": "-1.8 mm", "open": true, "flip": true,
             "hole": {"diameter": "1 mm", "type": "simple"}}
        ]}),
    );
    run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Room", "targets": ["Plate"]}));
    near(volume(&s, "Plate"), 800.0 - std::f64::consts::PI * 0.25 * 2.0);
}

/// An open sink that crosses its target whole (from below the plate to above it) is drilled from
/// the face its way out meets: the room through the plate.
#[test]
fn an_open_sink_that_crosses_its_target_whole_is_drilled_through_it() {
    let mut s = Session::default();
    plate_and_wheel(&mut s);
    run(
        &mut s,
        "interface.define",
        json!({"name": "Room", "component": "Wheel", "imprints": [
            {"name": "Across", "kind": "sink", "start": "-3 mm", "end": "1 mm", "open": true, "hole": {"diameter": "1 mm", "type": "simple"}}
        ]}),
    );
    run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Room", "targets": ["Plate"]}));
    near(volume(&s, "Plate"), 800.0 - std::f64::consts::PI * 0.25 * 2.0);
}

/// A hole that starts where an earlier hole of the row has opened the target (a seat starting at
/// the floor of a wheel's room) starts on the face that hole left, as much shorter, not refused.
#[test]
fn a_hole_starting_where_an_earlier_one_opened_the_target_starts_on_its_face() {
    let mut s = Session::default();
    plate_and_wheel(&mut s);
    run(
        &mut s,
        "interface.define",
        json!({"name": "Room", "component": "Wheel", "imprints": [
            {"name": "Wheel", "kind": "sink", "start": "-1.9 mm", "end": "-1.6 mm", "open": true, "hole": {"diameter": "4 mm", "type": "simple"}},
            {"name": "Seat", "kind": "sink", "start": "-1.6 mm", "end": "-1.3 mm", "hole": {"diameter": "1 mm", "type": "simple"}}
        ]}),
    );
    run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Room", "targets": ["Plate"]}));
    // the room down out of the underside from its run-in above -1.6; the seat from that floor to -1.3
    let pi = std::f64::consts::PI;
    let floor = 0.4 + super::SPAN_RUN_IN;
    near(volume(&s, "Plate"), 800.0 - pi * 4.0 * floor - pi * 0.25 * (2.0 - 1.3 - floor));
    assert_eq!(row(&s).features.len(), 2);
}

#[test]
fn deleting_the_row_deletes_its_holes() {
    let mut s = Session::default();
    plate_and_wheel(&mut s);
    let placed = run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Pivot", "targets": ["Plate"]}));
    let holes = row(&s).features;
    run(&mut s, "timeline.delete", json!({"feature": placed["feature"]}));
    assert!(holes.iter().all(|h| s.doc.feature(*h).is_none()));
    near(volume(&s, "Plate"), 800.0);
}

#[test]
fn an_interface_is_kept_listed_replaced_and_deleted_on_its_component() {
    let mut s = Session::default();
    plate_and_wheel(&mut s);
    let listed = run(&mut s, "interface.list", json!({"component": "Wheel"}));
    assert_eq!(listed["interfaces"][0]["name"], "Pivot");
    assert_eq!(listed["interfaces"][0]["imprints"][1]["kind"], "sink");
    for bad in [
        json!({"name": "X", "component": "Wheel", "imprints": []}),
        json!({"name": "X", "component": "Wheel", "imprints": [{"name": "A", "hole": {}}]}),
        json!({"name": "X", "component": "Wheel", "imprints": [{"name": "A", "hole": {"diameter": 1, "position": [0, 0, 0]}}]}),
        json!({"name": "X", "component": "Wheel", "axis": [0, 0, 0], "imprints": [{"name": "A", "hole": {"diameter": 1}}]}),
    ] {
        assert!(s.execute("interface.define", &bad).is_err(), "{bad}");
    }
    run(&mut s, "interface.define", json!({"name": "Pivot", "component": "Wheel", "delete": true}));
    assert!(s.doc.interfaces.is_empty());
}

#[test]
fn a_linked_parts_interface_comes_from_its_design_with_the_links_values() {
    let dir = std::env::temp_dir().join(format!("solidcraft-interfaces-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("wheel.solidcraft");
    let mut part = Session::default();
    run(&mut part, "parameters.add", json!({"name": "sink_d", "expression": "6 mm"}));
    run(&mut part, "solid.box", json!({"length": 4, "width": 4, "height": 1, "corner": [-2, -2, 0.5]}));
    run(
        &mut part,
        "interface.define",
        json!({"name": "Pivot", "component": "root", "imprints": [
            {"name": "Pivot hole", "against": true, "hole": {"diameter": "0.5 mm", "type": "simple"}},
            {"name": "Sink", "kind": "sink", "start": "0.2 mm", "against": true, "hole": {"diameter": "sink_d", "depth": "0.3 mm", "type": "simple"}}
        ]}),
    );
    run(&mut part, "file.save", json!({"path": source}));

    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 20, "width": 20, "height": 2, "corner": [-10, -10, -2], "body_name": "Plate"}));
    let inserted = run(&mut s, "component.insert_design", json!({"path": source, "name": "Wheel", "translate": [3, 2, 0]}));
    // The linked part's own bodies are no target: their holes would not be in its file.
    let linked_body = s.model.state().bodies.iter().map(|b| b.name.clone()).find(|n| n != "Plate").unwrap();
    let err = s.execute("interface.place", &json!({"part": "Wheel", "interface": "Pivot", "targets": [linked_body]})).unwrap_err();
    assert!(err.to_string().contains("is in a linked design"), "{err}");
    let listed = run(&mut s, "interface.list", json!({}));
    assert_eq!((&listed["interfaces"][0]["name"], &listed["interfaces"][0]["linked"]), (&json!("Pivot"), &json!(true)));
    run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Pivot", "targets": ["Plate"]}));
    near(volume(&s, "Plate"), drilled(6.0));
    let r = row(&s);
    assert_eq!(r.made_from[1]["hole"]["position"], json!([3.0, 2.0, 0.01]));
    assert_eq!(r.made_from[0]["hole"]["diameter"], json!(6.0), "the link's value, as a number");
    // The link builds the part with another value: the sink follows.
    run(&mut s, "component.set_link_parameters", json!({"component": inserted["component"], "parameters": {"sink_d": "8 mm"}}));
    near(volume(&s, "Plate"), drilled(8.0));
    assert_eq!(row(&s).features, r.features);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_keep_out_names_the_bodies_that_take_its_room_until_a_sink_makes_it() {
    let mut s = Session::default();
    plate_and_wheel(&mut s);
    // The wheel's room below it: 5 mm wide, from its origin 0.25 mm down; the plate's top is at 0.
    run(
        &mut s,
        "interface.define",
        json!({"name": "Room", "component": "Wheel", "imprints": [
            {"name": "Wheel room", "kind": "keepout", "against": true, "hole": {"diameter": "5 mm", "depth": "0.25 mm"}}
        ]}),
    );
    let clashes = run(&mut s, "interface.check", json!({}))["clashes"].clone();
    assert_eq!(clashes.as_array().unwrap().len(), 1, "{clashes}");
    assert_eq!(clashes[0]["body"], "Plate");
    let pi = std::f64::consts::PI;
    near(clashes[0]["volume"].as_f64().unwrap(), pi * 6.25 * 0.25);
    // The sink (6 mm wide, 0.3 mm deep) leaves the room free.
    run(&mut s, "interface.place", json!({"part": "Wheel", "interface": "Pivot", "targets": {"Sink": ["Plate"]}}));
    assert_eq!(run(&mut s, "interface.check", json!({}))["clashes"], json!([]));
}

/// A plate `T` thick (2 mm) from z = 0 up, and a part "Bush" pressed into it with an interface
/// "Press" at z = 1 whose axis points down into the plate: a 2 mm bore through it from well
/// above, and `imprints` more. → the bush's occurrence.
fn plate_and_bush(s: &mut Session, imprints: Value) -> u64 {
    run(s, "parameters.add", json!({"name": "T", "expression": "2 mm"}));
    run(s, "solid.box", json!({"length": 20, "width": 20, "height": "T", "corner": [-10, -10, 0], "body_name": "Plate"}));
    let bush = run(s, "component.create", json!({"name": "Bush"}));
    run(s, "solid.box", json!({"length": 2, "width": 2, "height": 1, "corner": [-1, -1, 8]}));
    run(s, "component.activate", json!({"component": "root"}));
    let mut all = vec![json!({"name": "Bore", "start": "-5 mm", "hole": {"diameter": "2 mm", "type": "simple"}})];
    all.extend(imprints.as_array().unwrap().iter().cloned());
    run(s, "interface.define", json!({"name": "Press", "component": "Bush", "at": [0, 0, 1], "axis": [0, 0, -1], "imprints": all}));
    bush["occurrence"].as_u64().unwrap()
}

/// A 90° countersink 3 mm wide round the 2 mm bore on a face of each target, its hole 0.6 mm deep
/// (past its cone, and short of the other face).
fn chamfer(name: &str, side: &str) -> Value {
    json!({"name": name, "kind": "seat", "at_face": side,
           "hole": {"diameter": "2 mm", "type": "countersink", "cs_diameter": "3 mm", "cs_angle": "90 deg", "depth": "0.6 mm"}})
}

/// The plate `t` thick less its bore and `chamfers` such chamfers: each a cone from 1.5 to 1 mm in
/// radius over 0.5 mm, less the bore in it.
fn bored(t: f64, chamfers: f64) -> f64 {
    let pi = std::f64::consts::PI;
    400.0 * t - pi * t - chamfers * pi * (0.5 / 3.0 * (2.25 + 1.5 + 1.0) - 0.5)
}

/// What the (first) row made the imprint `name` with.
fn made(s: &Session, name: &str) -> Value {
    row(s).made_from.as_array().unwrap().iter().find(|spec| spec["imprint"] == name).cloned().unwrap_or_else(|| panic!("no `{name}`"))
}

fn at(v: &Value, want: [f64; 3]) {
    let got: Vec<f64> = serde_json::from_value(v.clone()).unwrap();
    for (g, w) in got.iter().zip(want) {
        assert!((g - w).abs() < 1e-6, "{v} != {want:?}");
    }
}

#[test]
fn a_chamfer_on_the_targets_face_follows_that_face_when_the_plate_is_made_thicker() {
    let mut s = Session::default();
    plate_and_bush(&mut s, json!([chamfer("Chamfer", "near")]));
    run(&mut s, "interface.place", json!({"part": "Bush", "interface": "Press", "targets": ["Plate"]}));
    near(volume(&s, "Plate"), bored(2.0, 1.0));
    // drilled from just above the plate's top, which it then starts on
    at(&made(&s, "Chamfer")["hole"]["position"], [0.0, 0.0, 2.01]);
    let before = row(&s).features;
    run(&mut s, "parameters.change", json!({"name": "T", "expression": "3 mm"}));
    at(&made(&s, "Chamfer")["hole"]["position"], [0.0, 0.0, 3.01]);
    near(volume(&s, "Plate"), bored(3.0, 1.0));
    assert_eq!(row(&s).features, before, "the same holes, made again");
    assert_eq!(row(&s).error, None);
}

#[test]
fn an_imprint_on_the_far_face_starts_where_the_axis_leaves_its_target() {
    let mut s = Session::default();
    plate_and_bush(&mut s, json!([chamfer("Top", "near"), chamfer("Bottom", "far")]));
    run(&mut s, "interface.place", json!({"part": "Bush", "interface": "Press", "targets": ["Plate"]}));
    near(volume(&s, "Plate"), bored(2.0, 2.0));
    at(&made(&s, "Top")["hole"]["position"], [0.0, 0.0, 2.01]);
    at(&made(&s, "Top")["hole"]["direction"], [0.0, 0.0, -1.0]);
    // from the plate's underside, up into it
    at(&made(&s, "Bottom")["hole"]["position"], [0.0, 0.0, -0.01]);
    at(&made(&s, "Bottom")["hole"]["direction"], [0.0, 0.0, 1.0]);
    run(&mut s, "parameters.change", json!({"name": "T", "expression": "3 mm"}));
    at(&made(&s, "Top")["hole"]["position"], [0.0, 0.0, 3.01]);
    at(&made(&s, "Bottom")["hole"]["position"], [0.0, 0.0, -0.01]);
    near(volume(&s, "Plate"), bored(3.0, 2.0));
}

#[test]
fn a_turned_cove_is_cut_round_the_axis_on_its_targets_face() {
    let mut s = Session::default();
    // A quarter round from 2 mm wide at the face to 1 mm 1 mm down, about a centre at r 2, w 1.
    let through = [2.0 - std::f64::consts::FRAC_1_SQRT_2, 1.0 - std::f64::consts::FRAC_1_SQRT_2];
    let cove = json!({"name": "Cove", "kind": "turned", "at_face": "near", "section": [[2, 0], ["1 mm", "1 mm"]],
                      "arcs": [{"through": through, "between": [0, 1]}]});
    plate_and_bush(&mut s, json!([cove]));
    run(&mut s, "interface.place", json!({"part": "Bush", "interface": "Press", "targets": ["Plate"]}));
    // The cove turned: π ∫ (2 − √(1 − x²))² dx over 1 mm, π (5 − π − 1/3); the bore takes π of it.
    let pi = std::f64::consts::PI;
    let cove = |t: f64| 400.0 * t - pi * t - pi * (11.0 / 3.0 - pi);
    near(volume(&s, "Plate"), cove(2.0));
    assert_eq!(row(&s).features.len(), 3, "the bore, the section's sketch and its turn");
    run(&mut s, "parameters.change", json!({"name": "T", "expression": "3 mm"}));
    near(volume(&s, "Plate"), cove(3.0));
    at(&made(&s, "Cove")["entry"], [0.0, 0.0, 3.0]);
    // a turned imprint's size is its section, and only it has one
    for bad in [
        json!({"name": "X", "component": "Bush", "imprints": [{"name": "A", "kind": "turned", "section": [[1, 0]]}]}),
        json!({"name": "X", "component": "Bush", "imprints": [{"name": "A", "kind": "turned", "section": [[0, 0], [1, 1]]}]}),
        json!({"name": "X", "component": "Bush", "imprints": [{"name": "A", "kind": "turned", "section": [[1, 0], [1, 1]], "arcs": [{"through": [1, 1], "between": [0, 2]}]}]}),
        json!({"name": "X", "component": "Bush", "imprints": [{"name": "A", "section": [[1, 0], [1, 1]], "hole": {"diameter": 1}}]}),
        json!({"name": "X", "component": "Bush", "imprints": [{"name": "A", "kind": "keepout", "at_face": "near", "hole": {"diameter": 1, "depth": 1}}]}),
    ] {
        assert!(s.execute("interface.define", &bad).is_err(), "{bad}");
    }
}

#[test]
fn a_target_whose_faces_the_axis_misses_gets_nothing_and_a_note() {
    let mut s = Session::default();
    plate_and_bush(&mut s, json!([chamfer("Chamfer", "near")]));
    run(&mut s, "solid.box", json!({"length": 10, "width": 10, "height": 2, "corner": [30, 0, 0], "body_name": "Side"}));
    let placed =
        run(&mut s, "interface.place", json!({"part": "Bush", "interface": "Press", "targets": {"Bore": ["Plate"], "Chamfer": ["Plate", "Side"]}}));
    near(volume(&s, "Plate"), bored(2.0, 1.0));
    near(volume(&s, "Side"), 200.0);
    assert_eq!(placed["notes"].as_array().map(Vec::len), Some(1), "{placed}");
    assert_eq!(placed["notes"][0]["body"], "Side");
    // A placement that makes nothing at all is kept too: it makes its holes once the axis crosses.
    let only = run(&mut s, "interface.place", json!({"part": "Bush", "interface": "Press", "targets": {"Chamfer": ["Side"]}}));
    assert_eq!(only["features"], json!([]));
    assert!(s.doc.feature(only["feature"].as_u64().unwrap()).is_some());
    let notes = run(&mut s, "interface.check", json!({}))["notes"].clone();
    let bodies: Vec<&str> = notes.as_array().unwrap().iter().filter_map(|n| n["body"].as_str()).collect();
    assert_eq!(bodies, ["Side", "Side"], "{notes}");
    assert!(notes[0]["note"].as_str().unwrap().contains("crosses no face"), "{notes}");
}

/// A 20 × 20 × 2 mm plate whose top is at z = 0, a part "Bush" whose interface "Seat" bores a hole
/// `bush_d` wide (0.9 mm) through it along z, and a part "Pivot" whose interface "Room" is an open
/// sink 0.4 mm wide on the same axis, from 1 mm above the plate to 3 mm down.
fn bush_and_pivot(s: &mut Session) {
    run(s, "parameters.add", json!({"name": "bush_d", "expression": "0.9 mm"}));
    run(s, "solid.box", json!({"length": 20, "width": 20, "height": 2, "corner": [-10, -10, -2], "body_name": "Plate"}));
    for (part, z) in [("Bush", 5), ("Pivot", 8)] {
        run(s, "component.create", json!({"name": part}));
        run(s, "solid.box", json!({"length": 1, "width": 1, "height": 1, "corner": [-0.5, -0.5, z]}));
        run(s, "component.activate", json!({"component": "root"}));
    }
    run(
        s,
        "interface.define",
        json!({"name": "Seat", "component": "Bush", "axis": [0, 0, -1], "imprints": [
            {"name": "Bore", "start": "-1 mm", "end": "3 mm", "hole": {"diameter": "bush_d", "type": "simple"}}]}),
    );
    run(
        s,
        "interface.define",
        json!({"name": "Room", "component": "Pivot", "axis": [0, 0, -1], "imprints": [
            {"name": "Room", "kind": "sink", "start": "-1 mm", "end": "3 mm", "open": true, "hole": {"diameter": "0.4 mm", "type": "simple"}}]}),
    );
}

#[test]
fn a_room_in_a_hole_already_there_is_kept_with_a_note_and_cut_once_the_hole_goes() {
    let mut s = Session::default();
    bush_and_pivot(&mut s);
    let pi = std::f64::consts::PI;
    let bush = run(&mut s, "interface.place", json!({"part": "Bush", "interface": "Seat", "targets": ["Plate"]}));
    near(volume(&s, "Plate"), 800.0 - pi * 0.45f64.powi(2) * 2.0);
    // The room lies in the bush's bore: nothing left to cut, but no mistake either.
    let pivot = run(&mut s, "interface.place", json!({"part": "Pivot", "interface": "Room", "targets": ["Plate"]}));
    assert_eq!(pivot["features"], json!([]), "{pivot}");
    assert!(pivot["notes"][0]["note"].as_str().unwrap().contains("already open along its axis"), "{pivot}");
    let id = pivot["feature"].as_u64().unwrap();
    let kept = |s: &Session| s.doc.feature(id).and_then(|f| f.imprint_run()).cloned().expect("the room's row");
    assert_eq!(kept(&s).taken, [["Room".to_string(), "Plate".to_string()]]);
    let notes = run(&mut s, "interface.check", json!({}))["notes"].clone();
    assert!(notes.as_array().unwrap().iter().any(|n| n["imprint"] == "Room" && n["body"] == "Plate"), "{notes}");
    // The bush's hole made narrower than the room: the room is cut now.
    run(&mut s, "parameters.change", json!({"name": "bush_d", "expression": "0.3 mm"}));
    assert_eq!(kept(&s).features.len(), 1, "{:?}", kept(&s));
    assert!(kept(&s).taken.is_empty());
    near(volume(&s, "Plate"), 800.0 - pi * 0.2f64.powi(2) * 2.0);
    // Its bush placement gone, the room stays.
    run(&mut s, "timeline.delete", json!({"feature": bush["feature"]}));
    near(volume(&s, "Plate"), 800.0 - pi * 0.2f64.powi(2) * 2.0);
    // A room that misses every target is still refused.
    run(&mut s, "solid.box", json!({"length": 4, "width": 4, "height": 2, "corner": [30, 0, -2], "body_name": "Far"}));
    let err = s.execute("interface.place", &json!({"part": "Pivot", "interface": "Room", "targets": ["Far"]})).unwrap_err();
    assert!(err.to_string().contains("no hole was made"), "{err}");
}

/// Volumes to a hundredth of a mm³: an open sink is drilled from a tenth of a micrometre before
/// its span.
fn about(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-2, "{a} != {b}");
}

/// A plate Ø10 × 2 mm from z = 0 up, with a part "Part" whose interface "Iface" (at the origin,
/// along +z) has `imprints`; with `bored`, first a part whose interface bores a 0.8 mm hole right
/// through it on the same axis. The plate's volume as it then is.
fn bored_plate(s: &mut Session, bored: bool, imprints: Value) -> f64 {
    run(s, "solid.cylinder", json!({"diameter": 10, "height": 2, "base": [0, 0, 0], "axis": "Z", "body_name": "Plate"}));
    let mut parts = vec![("Part", "Iface", imprints)];
    if bored {
        parts.insert(
            0,
            ("Borer", "Bore", json!([{"name": "Bore", "kind": "hole", "start": "-20 mm", "end": "20 mm", "hole": {"diameter": "0.8 mm"}}])),
        );
    }
    for (i, (part, iface, imprints)) in parts.into_iter().enumerate() {
        run(s, "component.create", json!({"name": part}));
        run(s, "solid.box", json!({"length": 1, "width": 1, "height": 1, "corner": [20 + 5 * i, 20, 0]}));
        run(s, "component.activate", json!({"component": "root"}));
        run(s, "interface.define", json!({"name": iface, "component": part, "imprints": imprints}));
        if part == "Borer" {
            run(s, "interface.place", json!({"part": part, "interface": iface, "targets": ["Plate"]}));
        }
    }
    volume(s, "Plate")
}

#[test]
fn an_open_sink_opens_out_to_the_face_round_a_hole_already_on_its_axis() {
    let pi = std::f64::consts::PI;
    let recess = json!([{"name": "Recess", "kind": "sink", "start": "0.8 mm", "end": "1.0 mm", "open": true, "flip": true,
                         "hole": {"diameter": "6 mm", "type": "simple"}}]);
    // Without the bore: from 0.8 mm out to the plate's top at 2 mm.
    let mut s = Session::default();
    about(bored_plate(&mut s, false, recess.clone()), pi * 25.0 * 2.0);
    run(&mut s, "interface.place", json!({"part": "Part", "interface": "Iface", "targets": ["Plate"]}));
    about(volume(&s, "Plate"), pi * 25.0 * 2.0 - pi * 9.0 * 1.2);
    // With a 0.8 mm bore through the plate on its axis first: the same recess, out to the same face.
    let mut s = Session::default();
    about(bored_plate(&mut s, true, recess), pi * 25.0 * 2.0 - pi * 0.16 * 2.0);
    run(&mut s, "interface.place", json!({"part": "Part", "interface": "Iface", "targets": ["Plate"]}));
    about(volume(&s, "Plate"), pi * 25.0 * 2.0 - pi * 0.16 * 2.0 - pi * (9.0 - 0.16) * 1.2);
}

/// The area two circles of radius `r` share, their centres `d` apart.
fn lens(r: f64, d: f64) -> f64 {
    2.0 * r * r * (d / (2.0 * r)).acos() - d / 2.0 * (4.0 * r * r - d * d).sqrt()
}

/// The part of a circle of radius `r` beyond a chord `a` from its centre.
fn segment(r: f64, a: f64) -> f64 {
    r * r * (a / r).acos() - a * (r * r - a * a).sqrt()
}

/// A 10 mm open recess from 1.2 to 1.4 mm on the z axis, flipped or not, placed into "Plate"
/// (made by `target` first); the plate's volume before and after.
fn recess_into(s: &mut Session, flip: bool, target: impl FnOnce(&mut Session)) -> (f64, f64) {
    target(s);
    let before = volume(s, "Plate");
    run(s, "component.create", json!({"name": "B"}));
    run(s, "solid.box", json!({"length": 1, "width": 1, "height": 1, "corner": [20, 20, 0]}));
    run(s, "component.activate", json!({"component": "root"}));
    let recess = json!([{"name": "Recess", "kind": "sink", "start": "1.2 mm", "end": "1.4 mm", "open": true, "flip": flip,
                         "hole": {"diameter": "10 mm", "type": "simple"}}]);
    run(s, "interface.define", json!({"name": "Room", "component": "B", "imprints": recess}));
    run(s, "interface.place", json!({"part": "B", "interface": "Room", "targets": ["Plate"]}));
    (before, volume(s, "Plate"))
}

fn disc_at(x: f64) -> impl FnOnce(&mut Session) {
    move |s: &mut Session| {
        run(s, "solid.cylinder", json!({"diameter": 10, "height": 2, "base": [x, 0, 0], "axis": "Z", "body_name": "Plate"}));
    }
}

#[test]
fn an_open_sink_whose_axis_misses_its_target_opens_out_of_the_faces_its_footprint_finds() {
    let pi = std::f64::consts::PI;
    // On the axis: from 1.2 mm out to the top at 2 mm.
    let (before, after) = recess_into(&mut Session::default(), false, disc_at(0.0));
    about(after, before - pi * 25.0 * 0.8);
    // The axis 7 mm off the disc, the sink's circle over it from x 2 to 5: out to the top over
    // what they share, not a closed slot from 1.2 to 1.4 mm.
    let shared = lens(5.0, 7.0);
    let (before, after) = recess_into(&mut Session::default(), false, disc_at(7.0));
    about(after, before - shared * 0.8);
    // Flipped: out to the bottom.
    let (before, after) = recess_into(&mut Session::default(), true, disc_at(7.0));
    about(after, before - shared * 1.4);
}

#[test]
fn an_open_sink_beside_its_target_opens_to_each_height_of_a_step_in_it() {
    // A block from x 2 to 12, 2 mm high, with a step up to 3 mm from x 2 to 3.5: the sink's circle
    // covers x 2 to 5 of it, both heights.
    let stepped = |s: &mut Session| {
        run(s, "solid.box", json!({"length": 10, "width": 12, "height": 2, "corner": [2, -6, 0], "body_name": "Plate"}));
        run(s, "solid.box", json!({"length": 1.5, "width": 12, "height": 1, "corner": [2, -6, 2], "operation": "join", "targets": ["Plate"]}));
    };
    let (before, after) = recess_into(&mut Session::default(), false, stepped);
    about(before, 10.0 * 12.0 * 2.0 + 1.5 * 12.0);
    about(after, before - segment(5.0, 2.0) * 0.8 - (segment(5.0, 2.0) - segment(5.0, 3.5)) * 1.0);
}

#[test]
fn an_imprint_on_a_face_finds_that_face_round_a_hole_already_on_its_axis() {
    let pi = std::f64::consts::PI;
    // 3 mm wide, 0.5 mm deep, from the plate's underside (its nearer face along +z).
    let counterbore = json!([{"name": "Seat", "kind": "seat", "at_face": "near", "hole": {"diameter": "3 mm", "type": "simple", "depth": "0.5 mm"}}]);
    let mut s = Session::default();
    let before = bored_plate(&mut s, true, counterbore);
    let placed = run(&mut s, "interface.place", json!({"part": "Part", "interface": "Iface", "targets": ["Plate"]}));
    assert!(placed.get("notes").is_none(), "{placed}");
    about(volume(&s, "Plate"), before - pi * (2.25 - 0.16) * 0.5);
}
