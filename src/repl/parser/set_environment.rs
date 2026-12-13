use super::walk::Matches;
use super::ArgKey;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct SetEnvironment {
    pub environment: Option<String>,
}

impl From<Matches> for SetEnvironment {
    fn from(matches: Matches) -> Self {
        Self {
            environment: matches.arg(ArgKey::Name),
        }
    }
}
