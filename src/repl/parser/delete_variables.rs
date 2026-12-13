use super::walk::Matches;
use super::ArgKey;
use crate::cmd;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct DeleteVariables {
    pub name_or_ids: Vec<String>,
}

impl From<DeleteVariables> for cmd::DeleteVariablesArgs {
    fn from(args: DeleteVariables) -> Self {
        Self {
            name_or_ids: args.name_or_ids,
        }
    }
}

impl From<Matches> for DeleteVariables {
    fn from(matches: Matches) -> Self {
        Self {
            name_or_ids: matches.arg_values(ArgKey::Name),
        }
    }
}
