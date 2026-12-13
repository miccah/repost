use super::error::{NomError, NomErrorKind};
use super::walk::Matches;
use super::{ArgKey, CmdLineBuilder};
use crate::cmd;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct PrintVariables {
    pub filters: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Clone)]
pub(crate) struct PrintVariablesBuilder {
    pub filters: Vec<String>,
}

impl CmdLineBuilder for PrintVariablesBuilder {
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
    #[rustfmt::skip]
    fn usage(&self) {
        println!("    Print information about variables in the current workspace. If no filters");
        println!("    are provided, all variables are printed. If one or more more filters are");
        println!("    provided, the output will show variables that match any of the given filters.");
        println!("\nUSAGE:\n    print variables [filter]...");
        println!("\nARGS:");
        println!("    [filter]...    Print variables matching the filter");
        println!("\n");
    }
}

impl From<PrintVariablesBuilder> for PrintVariables {
    fn from(builder: PrintVariablesBuilder) -> Self {
        PrintVariables {
            filters: builder.filters,
        }
    }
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
