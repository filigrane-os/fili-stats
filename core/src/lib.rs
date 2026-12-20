//! Sismographe (fili-stats) without Qt: the collector, the files it writes and what they say. Used by `fili-stats` (main.rs)
//! and by the window (the crate above).
pub mod analysis;
pub mod btf;
pub mod collect;
pub mod insight;
pub mod machine;
// Kernel interfaces (netlink, bpf): each unsafe block says why it holds
#[allow(unsafe_code)]
pub mod net;
pub mod procs;
pub mod report;
pub mod store;
#[allow(unsafe_code)]
pub mod sys;
#[allow(unsafe_code)]
pub mod traffic;
pub mod versions;
