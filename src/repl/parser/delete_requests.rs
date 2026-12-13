use super::walk::Matches;
use super::ArgKey;
use crate::cmd;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct DeleteRequests {
    pub names: Vec<String>,
}

impl From<DeleteRequests> for cmd::DeleteRequestsArgs {
    fn from(args: DeleteRequests) -> Self {
        Self { names: args.names }
    }
}

impl From<Matches> for DeleteRequests {
    fn from(matches: Matches) -> Self {
        Self {
            names: matches.arg_values(ArgKey::Name),
        }
    }
}
