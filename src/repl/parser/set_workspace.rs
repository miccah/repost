use super::error::{NomError, NomErrorKind};
use super::walk::Matches;
use super::{ArgKey, CmdLineBuilder};

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct SetWorkspace {
    pub workspace: Option<String>,
}

#[derive(Debug, Default, PartialEq, Clone)]
pub(crate) struct SetWorkspaceBuilder {
    pub workspace: Option<String>,
}

impl CmdLineBuilder for SetWorkspaceBuilder {
    fn add_arg<S: Into<String>>(&mut self, key: ArgKey, arg: S) -> Result<(), NomError<S>> {
        match key {
            ArgKey::Name => {
                self.workspace = Some(arg.into());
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
        println!("    A workspace is where all requests and variables are stored and is written");
        println!("    to disk for persistence in the configured data directory. The 'playground'");
        println!("    workspace uses in-memory storage and will be lost when repost exits.");
        println!("\nUSAGE:\n    set workspace [name]");
        println!("\nARGS:");
        println!("    [name]    Name of the workspace (default: playground)");
        println!("\n");
    }
}

impl From<SetWorkspaceBuilder> for SetWorkspace {
    fn from(builder: SetWorkspaceBuilder) -> Self {
        SetWorkspace {
            workspace: builder.workspace,
        }
    }
}

impl From<Matches> for SetWorkspace {
    fn from(matches: Matches) -> Self {
        Self {
            workspace: matches.arg(ArgKey::Name),
        }
    }
}
