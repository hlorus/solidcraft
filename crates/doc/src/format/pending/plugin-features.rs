//! A feature can be of type `plugin`: a feature a plugin's entry made (RFC 0002 phase 3). It keeps
//! the plugin id, the entry, the input it ran with, the package approval it ran from, its version,
//! the ids of the features, joints and components its run made, and the error of a failed run
//! again. It builds nothing itself; the features its run made follow it as ordinary features. An
//! older design has none and needs no step. The last release warns about the newer format number
//! and names this change among those it doesn't know (`crates/doc/src/newer_file.rs`); it keeps a
//! `plugin` feature as a `newer_file_feature` (an error on rebuild, saved back as it came) and
//! builds the features that follow it as they were saved, never running the entry again.
