//! Universal, harness-neutral capability pack support.
//!
//! Adapters only inspect and normalize sources. `PackManager` is the sole
//! writer and owns transactions, integrity records and projections.

pub mod adapters;
pub mod cli;
pub mod manager;
pub mod model;
pub mod workflow;
