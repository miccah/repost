use super::error::{NomError, NomErrorKind};
use super::walk::Matches;
use super::{ArgKey, CmdLineBuilder};
use crate::cmd;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct DeleteVariables {
    pub name_or_ids: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Clone)]
pub(crate) struct DeleteVariablesBuilder {
    pub name_or_ids: Vec<String>,
}

impl CmdLineBuilder for DeleteVariablesBuilder {
    fn add_arg<S: Into<String>>(&mut self, key: ArgKey, arg: S) -> Result<(), NomError<S>> {
        match key {
            ArgKey::Name => {
                self.name_or_ids.push(arg.into());
                Ok(())
            }
            _ => Err(NomError {
                kind: NomErrorKind::InvalidArg,
                word: arg,
            }),
        }
    }
}

impl From<DeleteVariablesBuilder> for DeleteVariables {
    fn from(builder: DeleteVariablesBuilder) -> Self {
        DeleteVariables {
            name_or_ids: builder.name_or_ids,
        }
    }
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
