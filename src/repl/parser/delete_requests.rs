use super::error::{NomError, NomErrorKind};
use super::walk::Matches;
use super::{ArgKey, CmdLineBuilder};
use crate::cmd;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct DeleteRequests {
    pub names: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Clone)]
pub(crate) struct DeleteRequestsBuilder {
    pub names: Vec<String>,
}

impl CmdLineBuilder for DeleteRequestsBuilder {
    fn add_arg<S: Into<String>>(&mut self, key: ArgKey, arg: S) -> Result<(), NomError<S>> {
        match key {
            ArgKey::Name => {
                self.names.push(arg.into());
                Ok(())
            }
            _ => Err(NomError {
                kind: NomErrorKind::InvalidArg,
                word: arg,
            }),
        }
    }
    #[rustfmt::skip]
    fn usage(&self) {
        println!("    Delete requests by unique name.");
        println!("\nUSAGE:\n    delete requests [name]...");
        println!("\nARGS:");
        println!("    [name]    Unique name of the request to delete");
        println!("\n");
    }
}

impl From<DeleteRequestsBuilder> for DeleteRequests {
    fn from(builder: DeleteRequestsBuilder) -> Self {
        DeleteRequests {
            names: builder.names,
        }
    }
}

impl From<DeleteRequests> for cmd::DeleteRequestsArgs {
    fn from(args: DeleteRequests) -> Self {
        Self { names: args.names }
    }
}

impl From<Matches> for DeleteRequests {
    fn from(matches: Matches) -> Self {
        Self {
            names: matches.arg_values(ArgKey::Name),
        }
    }
}
