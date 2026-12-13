use super::walk::Matches;
use super::ArgKey;
use crate::cmd;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct PrintVariables {
    pub filters: Vec<String>,
}

impl From<PrintVariables> for cmd::GetVariablesArgs {
    fn from(args: PrintVariables) -> Self {
        Self {
            filters: args.filters,
        }
    }
}

impl From<Matches> for PrintVariables {
    fn from(matches: Matches) -> Self {
        Self {
            filters: matches.arg_values(ArgKey::Filter),
        }
    }
}
