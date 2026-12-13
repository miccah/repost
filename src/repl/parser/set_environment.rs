use super::error::{NomError, NomErrorKind};
use super::walk::Matches;
use super::{ArgKey, CmdLineBuilder};

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct SetEnvironment {
    pub environment: Option<String>,
}

#[derive(Debug, Default, PartialEq, Clone)]
pub(crate) struct SetEnvironmentBuilder {
    pub environment: Option<String>,
}

impl CmdLineBuilder for SetEnvironmentBuilder {
    fn add_arg<S: Into<String>>(&mut self, key: ArgKey, arg: S) -> Result<(), NomError<S>> {
        match key {
            ArgKey::Name => {
                self.environment = Some(arg.into());
                Ok(())
            }
            _ => Err(NomError {
                kind: NomErrorKind::InvalidArg,
                word: arg,
            }),
        }
    }
}

impl From<SetEnvironmentBuilder> for SetEnvironment {
    fn from(builder: SetEnvironmentBuilder) -> Self {
        SetEnvironment {
            environment: builder.environment,
        }
    }
}

impl From<Matches> for SetEnvironment {
    fn from(matches: Matches) -> Self {
        Self {
            environment: matches.arg(ArgKey::Name),
        }
    }
}
