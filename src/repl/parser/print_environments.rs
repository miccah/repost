use super::error::{NomError, NomErrorKind};
use super::walk::Matches;
use super::{ArgKey, CmdLineBuilder};
use crate::cmd;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct PrintEnvironments {
    pub filters: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Clone)]
pub(crate) struct PrintEnvironmentsBuilder {
    pub filters: Vec<String>,
}

impl CmdLineBuilder for PrintEnvironmentsBuilder {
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
        println!("    Environments are derived from existing variables. If no filters are");
        println!("    provided, all environments are printed. If one or more more filters");
        println!("    are provided, the output will show environments that match any of the");
        println!("    given filters.");
        println!("\nUSAGE:\n    print environments [filter]...");
        println!("\nARGS:");
        println!("    [filter]...    Print environments matching the filter");
        println!("\n");
    }
}

impl From<PrintEnvironmentsBuilder> for PrintEnvironments {
    fn from(builder: PrintEnvironmentsBuilder) -> Self {
        PrintEnvironments {
            filters: builder.filters,
        }
    }
}

impl From<PrintEnvironments> for cmd::GetEnvironmentsArgs {
    fn from(args: PrintEnvironments) -> Self {
        Self {
            filters: args.filters,
        }
    }
}

impl From<Matches> for PrintEnvironments {
    fn from(matches: Matches) -> Self {
        Self {
            filters: matches.arg_values(ArgKey::Filter),
        }
    }
}
