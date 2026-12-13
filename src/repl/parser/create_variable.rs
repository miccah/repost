use super::error::{NomError, NomErrorKind};
use super::walk::Matches;
use super::{invalid, missing, ArgKey, CmdLineBuilder, OptKey};
use crate::cmd;
use crate::error::Error;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct CreateVariable {
    pub name: String,
    pub env_vals: Vec<String>,
    pub is_secret: bool,
}

#[derive(Debug, Default, PartialEq, Clone)]
pub(crate) struct CreateVariableBuilder {
    pub name: Option<String>,
    pub env_vals: Vec<String>,
    pub is_secret: Option<bool>,
}

impl CmdLineBuilder for CreateVariableBuilder {
    fn add_arg<S: Into<String>>(&mut self, key: ArgKey, arg: S) -> Result<(), NomError<S>> {
        match key {
            ArgKey::Name => {
                self.name = Some(arg.into());
                Ok(())
            }
            ArgKey::EnvVal => {
                self.env_vals.push(arg.into());
                Ok(())
            }
            _ => Err(NomError {
                kind: NomErrorKind::InvalidArg,
                word: arg,
            }),
        }
    }
    fn add_flag<S: Into<String>>(&mut self, _key: OptKey) -> Result<(), NomError<S>> {
        self.is_secret = Some(true);
        Ok(())
    }
}

impl TryFrom<CreateVariableBuilder> for CreateVariable {
    type Error = Error;
    fn try_from(builder: CreateVariableBuilder) -> Result<Self, Self::Error> {
        let Some(name) = builder.name else {
            return Err(missing(ArgKey::Name));
        };
        if builder.env_vals.is_empty() {
            return Err(missing(ArgKey::EnvVal));
        }
        Ok(CreateVariable {
            name,
            env_vals: builder.env_vals,
            is_secret: builder.is_secret.unwrap_or(false),
        })
    }
}

impl TryFrom<Matches> for CreateVariable {
    type Error = Error;
    fn try_from(matches: Matches) -> Result<Self, Self::Error> {
        let name = matches
            .arg(ArgKey::Name)
            .ok_or_else(|| missing(ArgKey::Name))?;
        let env_vals = matches.arg_values(ArgKey::EnvVal);
        if env_vals.is_empty() {
            return Err(missing(ArgKey::EnvVal));
        }
        if let Some(bad) = env_vals.iter().find(|ev| !ev.contains('=')) {
            return Err(invalid("ENV=VALUE", bad.clone()));
        }
        Ok(CreateVariable {
            name,
            env_vals,
            is_secret: matches.flag(OptKey::Secret),
        })
    }
}

impl TryFrom<CreateVariable> for cmd::CreateVariableArgs {
    type Error = Error;
    fn try_from(args: CreateVariable) -> Result<Self, Self::Error> {
        let env_val = |h: String| {
            h.split_once('=')
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .ok_or_else(|| invalid("ENV=VALUE", h.clone()))
        };
        Ok(Self {
            name: args.name,
            env_vals: args
                .env_vals
                .into_iter()
                .map(env_val)
                .collect::<Result<Vec<_>, _>>()?,
            is_secret: args.is_secret,
            source: "user".to_string(),
        })
    }
}
