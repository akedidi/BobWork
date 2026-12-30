//! Bot: durable proactive conversation, contextual discovery and delegated work.
//! Discovery has no tools. Execution uses Bob's existing permissioned chat pipeline.
pub mod chat;
pub(crate) mod native;
pub(crate) mod scan;
mod attention;
mod history;
mod humanize;
mod integrations;
mod context;
mod inference;
mod job_watch;
mod models;
mod runtime;
mod store;

pub use models::*;
pub use runtime::{execute_move, scan};
pub use store::MovesService;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod chat_tests;

#[cfg(test)]
mod proactivity_tests;

#[cfg(test)]
mod native_tests;
