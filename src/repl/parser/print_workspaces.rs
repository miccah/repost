use super::walk::Matches;
use super::ArgKey;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct PrintWorkspaces {
    pub filters: Vec<String>,
}

impl From<Matches> for PrintWorkspaces {
    fn from(matches: Matches) -> Self {
        Self {
            filters: matches.arg_values(ArgKey::Filter),
        }
    }
}
