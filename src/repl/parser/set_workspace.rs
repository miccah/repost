use super::walk::Matches;
use super::ArgKey;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct SetWorkspace {
    pub workspace: Option<String>,
}

impl From<Matches> for SetWorkspace {
    fn from(matches: Matches) -> Self {
        Self {
            workspace: matches.arg(ArgKey::Name),
        }
    }
}
