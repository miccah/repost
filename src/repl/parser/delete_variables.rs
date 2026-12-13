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
    #[rustfmt::skip]
    fn usage(&self) {
        println!("    Delete variables across all environments. If an environment is set in the REPL, only");
        println!("    variables from that environment will be deleted.");
        println!("\nUSAGE:\n    delete variables [name|id]...");
        println!("\nARGS:");
        println!("    [name|id]    Name or integer ID of the variable to delete");
        println!("\n");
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
