//! `repost` is an interpreter to define and send HTTP requests for multiple
//! environments.

mod cmd;
mod db;
mod error;
mod repl;

pub use error::Result;
pub use repl::{Repl, ReplConfig};
