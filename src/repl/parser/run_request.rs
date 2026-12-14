use super::walk::Matches;
use super::{missing, ArgKey};
use crate::cmd;
use crate::error::Error;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct RunRequest {
    pub name: String,
}

impl TryFrom<Matches> for RunRequest {
    type Error = Error;
    fn try_from(matches: Matches) -> Result<Self, Self::Error> {
        let name = matches
            .arg(ArgKey::Name)
            .ok_or_else(|| missing(ArgKey::Name))?;
        Ok(Self { name })
    }
}

impl From<RunRequest> for cmd::RunRequestArgs {
    fn from(args: RunRequest) -> Self {
        Self { name: args.name }
    }
}
