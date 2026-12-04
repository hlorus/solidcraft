//! A design can carry `plugin_features`: timeline folders a plugin entry made, each with the
//! plugin id, the entry, the input it ran with, the package approval it ran from, its version, the
//! components it made and the error of a failed run again. The folder itself is an ordinary
//! timeline folder and its features ordinary features. An older design has none and needs no step.
//! The last release warns about the newer format number and names this change among those it
//! doesn't know (`crates/doc/src/newer_file.rs`); it builds the folders' features as they were
//! saved, never runs the entry again, and a save by it drops `plugin_features`.
