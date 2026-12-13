use super::walk::Matches;
use super::ArgKey;
use crate::cmd;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct PrintEnvironments {
    pub filters: Vec<String>,
}

impl From<PrintEnvironments> for cmd::GetEnvironmentsArgs {
    fn from(args: PrintEnvironments) -> Self {
        Self {
            filters: args.filters,
        }
    }
}

impl From<Matches> for PrintEnvironments {
    fn from(matches: Matches) -> Self {
        Self {
            filters: matches.arg_values(ArgKey::Filter),
        }
    }
}
