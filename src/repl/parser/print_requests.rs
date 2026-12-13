use super::walk::Matches;
use super::ArgKey;
use crate::cmd;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct PrintRequests {
    pub filters: Vec<String>,
}

impl From<PrintRequests> for cmd::GetRequestsArgs {
    fn from(args: PrintRequests) -> Self {
        Self {
            filters: args.filters,
        }
    }
}

impl From<Matches> for PrintRequests {
    fn from(matches: Matches) -> Self {
        Self {
            filters: matches.arg_values(ArgKey::Filter),
        }
    }
}
