//! A design can keep part interfaces (`interfaces`: a component's frames and the holes, seats,
//! sinks and keep-outs they ask of the parts placed against them), and a feature can be of type
//! `imprint`: an interface placed against target bodies, keeping the part's occurrence, the
//! interface's name, the bodies each imprint goes into, the ids of the holes it made and the
//! parameters they were made with. It builds nothing itself; the holes follow it as ordinary
//! features. An older design has neither and needs no step. The last release warns about the newer
//! format number, keeps an `imprint` feature as a `newer_file_feature` and builds the holes as they
//! were saved, never making them again.
