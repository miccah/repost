//! Walk a line's words against `COMMANDS`. It never fails: problems are
//! recorded and the walk keeps going, so execution can report them and
//! completion can ignore them.

#![allow(
    dead_code,
    reason = "execution and completion switch over in sections 6 and 7"
)]

use super::{ArgKey, OptKey};

/// What the line gave each part of the command.
#[derive(Debug, Default, PartialEq, Clone)]
pub(super) struct Matches {
    /// Positional arguments in order, with the key each one filled.
    pub(super) args: Vec<(ArgKey, String)>,
    /// Options and their values, in order. Repeats are kept.
    pub(super) opts: Vec<(OptKey, String)>,
    /// Flags, in order.
    pub(super) flags: Vec<OptKey>,
}
