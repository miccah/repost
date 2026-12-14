use super::walk::Matches;
use super::{invalid, missing, ArgKey, OptKey};
use crate::cmd;
use crate::error::Error;
use reqwest::Method;
use std::fs;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct CreateRequest {
    pub name: String,
    pub url: String,
    pub method: Option<String>,
    pub headers: Vec<String>,
    /// The body as given to --data: text, or @FILE.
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
            body: matches.opt(OptKey::Data),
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
            body: args.body.map(read_body).transpose()?,
        })
    }
}

/// The body text for a --data value: the value itself, or the contents of
/// FILE for `@FILE`, like curl.
fn read_body(data: String) -> Result<String, Error> {
    match data.strip_prefix('@') {
        Some(path) => fs::read_to_string(path).map_err(|e| Error::ReadFile(path.to_string(), e)),
        None => Ok(data),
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

#[cfg(test)]
mod test {
    use super::super::parse_command;
    use super::super::Command;
    use crate::cmd::CreateRequestArgs;
    use crate::error::Error;

    fn body(line: &str) -> Result<Option<String>, Error> {
        let Command::CreateRequest(args) = parse_command(line)? else {
            panic!("{line:?} is not create request");
        };
        CreateRequestArgs::try_from(args).map(|a| a.body)
    }

    #[test]
    fn data_inline_and_from_file() {
        assert_eq!(body("c req foo url").expect("no body"), None);
        assert_eq!(
            body("c req -d '{\"id\": {id}}' foo url").expect("inline"),
            Some(String::from("{\"id\": {id}}"))
        );

        let path = std::env::temp_dir().join(format!("repost-body-{}.txt", std::process::id()));
        std::fs::write(&path, "from {file}").expect("write body file");
        let line = format!("c req --data @{} foo url", path.display());
        let got = body(&line);
        std::fs::remove_file(&path).expect("remove body file");
        assert_eq!(got.expect("file"), Some(String::from("from {file}")));

        let err = body("c req -d @/no/such/file foo url").expect_err("missing file");
        assert!(matches!(err, Error::ReadFile(ref p, _) if p == "/no/such/file"));
    }
}
