use super::walk::Matches;
use super::{invalid, missing, ArgKey, OptKey};
use crate::cmd;
use crate::error::Error;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct CreateVariable {
    pub name: String,
    pub env_vals: Vec<String>,
    pub is_secret: bool,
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
        if let Some(i) = env_vals.iter().position(|ev| !ev.contains('=')) {
            let span = matches.arg_span(ArgKey::EnvVal, i);
            return Err(invalid("ENV=VALUE", env_vals[i].clone(), span));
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
                .ok_or_else(|| invalid("ENV=VALUE", h.clone(), None))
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
