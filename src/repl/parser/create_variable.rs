use super::error::{NomError, NomErrorKind};
use super::{invalid, missing, ArgKey, CmdLineBuilder, OptKey};
use crate::cmd;
use crate::error::{Error, ParseError, ParseErrorKind};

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
    const ARGS: &'static [ArgKey] = &[ArgKey::Name];
    const FLAGS: &'static [OptKey] = &[OptKey::Secret];
    const HELP: &'static str = "Create a variable for an environment";

    fn add_arg<S: Into<String>>(&mut self, key: ArgKey, arg: S) -> Result<(), NomError<S>> {
        match key {
            ArgKey::Name => {
                self.name = Some(arg.into());
                Ok(())
            }
            ArgKey::Unknown => {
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
    #[rustfmt::skip]
    fn usage(&self) {
        println!("{}\n", Self::HELP);
        println!("    Create variables for environments. Names matching those found in requests will");
        println!("    be substituted for the value in the current environment. Variables marked as secret");
        println!("    will not be printed to the screen.");
        println!("\nUSAGE:\n    create variable <name> <environment=value>...");
        println!("\nARGS:");
        println!("    <name>                    Name of the variable");
        println!("    <environment=value>...    Value for the environment");
        println!("\nFLAGS:");
        println!("    --secret, -s              Mark this variable as secret");
        println!("\n");
    }
}

impl TryFrom<CreateVariableBuilder> for CreateVariable {
    type Error = Error;
    fn try_from(builder: CreateVariableBuilder) -> Result<Self, Self::Error> {
        let Some(name) = builder.name else {
            return Err(missing(ArgKey::Name));
        };
        if builder.env_vals.is_empty() {
            return Err(ParseError::new(ParseErrorKind::MissingArg("<env>=<value>"), "").into());
        }
        Ok(CreateVariable {
            name,
            env_vals: builder.env_vals,
            is_secret: builder.is_secret.unwrap_or(false),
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
