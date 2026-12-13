use super::error::{NomError, NomErrorKind};
use super::walk::Matches;
use super::{invalid, missing, ArgKey, CmdLineBuilder, Completion, OptKey};
use crate::cmd;
use crate::error::Error;
use reqwest::Method;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct CreateRequest {
    pub name: String,
    pub url: String,
    pub method: Option<String>,
    pub headers: Vec<String>,
    // TODO: blob body
    pub body: Option<String>,
}

#[derive(Debug, Default, PartialEq, Clone)]
pub(crate) struct CreateRequestBuilder {
    pub name: Option<String>,
    pub url: Option<String>,
    pub method: Option<String>,
    pub headers: Vec<String>,
    // TODO: blob body
    pub body: Option<String>,
}

impl CmdLineBuilder for CreateRequestBuilder {
    fn add_arg<S: Into<String>>(&mut self, key: ArgKey, arg: S) -> Result<(), NomError<S>> {
        match key {
            ArgKey::Name => {
                self.name = Some(arg.into());
                Ok(())
            }
            ArgKey::Url => {
                self.url = Some(arg.into());
                Ok(())
            }
            _ => Err(NomError {
                kind: NomErrorKind::InvalidArg,
                word: arg,
            }),
        }
    }
    fn add_opt<S: Into<String>>(&mut self, key: OptKey, arg: S) -> Result<(), NomError<S>> {
        match key {
            OptKey::Header => self.headers.push(arg.into()),
            OptKey::Method => self.method = Some(arg.into()),
            _ => {
                return Err(NomError {
                    kind: NomErrorKind::InvalidOpt,
                    word: arg,
                })
            }
        }
        Ok(())
    }
    fn get_completion(&self, kind: Completion) -> Option<Completion> {
        match kind {
            Completion::Arg(ArgKey::Unknown) => None,
            _ => Some(kind),
        }
    }
    #[rustfmt::skip]
    fn usage(&self) {
        println!("    Create a named request to run. Variables may be used in the form {{variable}}");
        println!("    in the URL, headers, and body. If method is not provided, it will be inferred");
        println!("    from the name of the request, defaulting to GET.");
        println!("\nUSAGE:\n    create request [OPTIONS] <name> <url>");
        println!("\nARGS:");
        println!("    <name>    Name of the request");
        println!("    <url>     HTTP request URL");
        println!("\nOPTIONS:");
        println!("    -H, --header <headers>...    HTTP request headers");
        println!("    -m, --method <method>        HTTP request method");
        println!("\n");
    }
}

impl TryFrom<CreateRequestBuilder> for CreateRequest {
    type Error = Error;
    fn try_from(builder: CreateRequestBuilder) -> Result<Self, Self::Error> {
        let Some(name) = builder.name else {
            return Err(missing(ArgKey::Name));
        };
        let Some(url) = builder.url else {
            return Err(missing(ArgKey::Url));
        };
        Ok(CreateRequest {
            name,
            url,
            headers: builder.headers,
            method: builder.method,
            body: builder.body,
        })
    }
}

impl TryFrom<Matches> for CreateRequest {
    type Error = Error;
    fn try_from(matches: Matches) -> Result<Self, Self::Error> {
        let name = matches
            .arg(ArgKey::Name)
            .ok_or_else(|| missing(ArgKey::Name))?;
        let url = matches
            .arg(ArgKey::Url)
            .ok_or_else(|| missing(ArgKey::Url))?;
        let headers = matches.opt_values(OptKey::Header);
        if let Some(bad) = headers.iter().find(|h| !h.contains(':')) {
            return Err(invalid("KEY: VALUE", bad.clone()));
        }
        Ok(CreateRequest {
            name,
            url,
            method: matches.opt(OptKey::Method),
            headers,
            body: None,
        })
    }
}

impl TryFrom<CreateRequest> for cmd::CreateRequestArgs {
    type Error = Error;
    fn try_from(args: CreateRequest) -> Result<Self, Self::Error> {
        let header = |h: String| {
            h.split_once(':')
                .map(|(k, v)| (k.to_string(), v.trim_start().to_string()))
                .ok_or_else(|| invalid("KEY: VALUE", h.clone()))
        };
        let method_from_name = args
            .name
            .split_once('-')
            .map(|(p, _)| str_to_method(p))
            .unwrap_or(Method::GET);
        Ok(Self {
            name: args.name,
            url: args.url,
            headers: args
                .headers
                .into_iter()
                .map(header)
                .collect::<Result<Vec<_>, _>>()?,
            method: args
                .method
                .and_then(|m| Method::from_bytes(m.as_bytes()).ok())
                .unwrap_or(method_from_name),
            body: args.body,
        })
    }
}

fn str_to_method(s: &str) -> Method {
    match s.to_ascii_lowercase().as_str() {
        "post" | "create" => Method::POST,
        "delete" => Method::DELETE,
        "put" | "replace" => Method::PUT,
        "patch" | "update" => Method::PATCH,
        "head" => Method::HEAD,
        _ => Method::GET,
    }
}
