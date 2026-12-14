use super::walk::Matches;
use super::{invalid, missing, ArgKey, OptKey};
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
        if let Some(i) = headers.iter().position(|h| !h.contains(':')) {
            let span = matches.opt_span(OptKey::Header, i);
            return Err(invalid("KEY: VALUE", headers[i].clone(), span));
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
                .ok_or_else(|| invalid("KEY: VALUE", h.clone(), None))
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
