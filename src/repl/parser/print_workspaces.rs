use super::error::{NomError, NomErrorKind};
use super::walk::Matches;
use super::{ArgKey, CmdLineBuilder};

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct PrintWorkspaces {
    pub filters: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Clone)]
pub(crate) struct PrintWorkspacesBuilder {
    pub filters: Vec<String>,
}

impl CmdLineBuilder for PrintWorkspacesBuilder {
    fn add_arg<S: Into<String>>(&mut self, key: ArgKey, arg: S) -> Result<(), NomError<S>> {
        match key {
            ArgKey::Filter => {
                self.filters.push(arg.into());
                Ok(())
            }
            _ => Err(NomError {
                kind: NomErrorKind::InvalidArg,
                word: arg,
            }),
        }
    }
}

impl From<PrintWorkspacesBuilder> for PrintWorkspaces {
    fn from(builder: PrintWorkspacesBuilder) -> Self {
        PrintWorkspaces {
            filters: builder.filters,
        }
    }
}

impl From<Matches> for PrintWorkspaces {
    fn from(matches: Matches) -> Self {
        Self {
            filters: matches.arg_values(ArgKey::Filter),
        }
    }
}
