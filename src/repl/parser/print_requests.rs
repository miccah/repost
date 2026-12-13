use super::error::{NomError, NomErrorKind};
use super::walk::Matches;
use super::{ArgKey, CmdLineBuilder};
use crate::cmd;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct PrintRequests {
    pub filters: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Clone)]
pub(crate) struct PrintRequestsBuilder {
    pub filters: Vec<String>,
}

impl CmdLineBuilder for PrintRequestsBuilder {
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
        println!("    Print information about requests in the current workspace. If no filters");
        println!("    are provided, all requests are printed. If one or more more filters are");
        println!("    provided, the output will show requests that match any of the given filters.");
        println!("\nUSAGE:\n    print requests [filter]...");
        println!("\nARGS:");
        println!("    [filter]...    Print requests matching the filter");
        println!("\n");
    }
}

impl From<PrintRequestsBuilder> for PrintRequests {
    fn from(builder: PrintRequestsBuilder) -> Self {
        PrintRequests {
            filters: builder.filters,
        }
    }
}

impl From<PrintRequests> for cmd::GetRequestsArgs {
    fn from(args: PrintRequests) -> Self {
        Self {
            filters: args.filters,
        }
    }
}

impl From<Matches> for PrintRequests {
    fn from(matches: Matches) -> Self {
        Self {
            filters: matches.arg_values(ArgKey::Filter),
        }
    }
}
