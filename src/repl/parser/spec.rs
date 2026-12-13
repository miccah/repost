//! What a command looks like on the command line, as data. The parser is
//! driven by these specs, so adding a command means adding a spec.

use super::{ArgKey, CommandKind, OptKey};

/// The shape of one command.
#[derive(Debug)]
pub(super) struct CommandSpec {
    pub(super) kind: CommandKind,
    /// The words that name the command, each with its aliases. The first
    /// alias is the one shown in help.
    pub(super) words: &'static [&'static [&'static str]],
    /// One line for the command list.
    pub(super) help: &'static str,
    /// Positional arguments, in order.
    pub(super) args: &'static [ArgKey],
    /// Options that take a value.
    pub(super) opts: &'static [OptKey],
    /// Options without a value.
    pub(super) flags: &'static [OptKey],
    /// What any arguments after `args` are, or `None` if there can't be
    /// any.
    pub(super) rest: Option<ArgKey>,
}
