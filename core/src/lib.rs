//! Sismographe (fili-stats) without Qt: the collector, the files it writes and what they say. Used by `fili-stats` (main.rs)
//! and by the window (the crate above).
pub mod analysis;
pub mod btf;
pub mod collect;
pub mod insight;
pub mod machine;
pub mod net;
pub mod procs;
pub mod report;
pub mod store;
pub mod traffic;
pub mod versions;
