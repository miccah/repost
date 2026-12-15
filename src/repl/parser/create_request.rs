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
        let body = args.body.map(read_body).transpose()?;
        // -m, then a verb in the name, then POST for a body, then GET.
        let fallback = match body {
            Some(_) => Method::POST,
            None => Method::GET,
        };
        let method = args
            .method
            .and_then(|m| Method::from_bytes(m.as_bytes()).ok())
            .or_else(|| {
                args.name
                    .split_once('-')
                    .and_then(|(p, _)| str_to_method(p))
            })
            .unwrap_or(fallback);
        Ok(Self {
            name: args.name,
            url: args.url,
            headers: args
                .headers
                .into_iter()
                .map(header)
                .collect::<Result<Vec<_>, _>>()?,
            method,
            body,
        })
    }
}

/// The body for a --data value: the value itself, or the bytes of FILE for
/// `@FILE`, like curl.
fn read_body(data: String) -> Result<Vec<u8>, Error> {
    match data.strip_prefix('@') {
        Some(path) => fs::read(path).map_err(|e| Error::ReadFile(path.to_string(), e)),
        None => Ok(data.into_bytes()),
    }
}

/// The method a name prefix like `get` or `update` stands for.
fn str_to_method(s: &str) -> Option<Method> {
    Some(match s.to_ascii_lowercase().as_str() {
        "get" => Method::GET,
        "post" | "create" => Method::POST,
        "delete" => Method::DELETE,
        "put" | "replace" => Method::PUT,
        "patch" | "update" => Method::PATCH,
        "head" => Method::HEAD,
        _ => return None,
    })
}

#[cfg(test)]
mod test {
    use super::super::parse_command;
    use super::super::Command;
    use crate::cmd::CreateRequestArgs;
    use crate::error::Error;

    fn body(line: &str) -> Result<Option<Vec<u8>>, Error> {
        let Command::CreateRequest(args) = parse_command(line)? else {
            panic!("{line:?} is not create request");
        };
        CreateRequestArgs::try_from(args).map(|a| a.body)
    }

    #[test]
    fn method_precedence() {
        let method = |line: &str| {
            let Ok(Command::CreateRequest(args)) = parse_command(line) else {
                panic!("{line:?} is not create request");
            };
            CreateRequestArgs::try_from(args).expect("args").method
        };
        let cases = [
            ("c req -m PUT -d x post-user url", "PUT"),
            ("c req -d x put-user url", "PUT"),
            ("c req -d x get-user url", "GET"),
            ("c req -d x user url", "POST"),
            ("c req -d x nope-user url", "POST"),
            ("c req user url", "GET"),
            ("c req update-user url", "PATCH"),
        ];
        for (line, want) in cases {
            assert_eq!(method(line), want, "{line:?}");
        }
    }

    #[test]
    fn data_inline_and_from_file() {
        assert_eq!(body("c req foo url").expect("no body"), None);
        assert_eq!(
            body("c req -d '{\"id\": {id}}' foo url").expect("inline"),
            Some(b"{\"id\": {id}}".to_vec())
        );

        let path = std::env::temp_dir().join(format!("repost-body-{}.txt", std::process::id()));
        std::fs::write(&path, "from {file}").expect("write body file");
        let line = format!("c req --data @{} foo url", path.display());
        let got = body(&line);
        std::fs::remove_file(&path).expect("remove body file");
        assert_eq!(got.expect("file"), Some(b"from {file}".to_vec()));

        let path = std::env::temp_dir().join(format!("repost-body-{}.bin", std::process::id()));
        std::fs::write(&path, [0xff, 0x00, 0xfe]).expect("write binary body file");
        let line = format!("c req -d @{} foo url", path.display());
        let got = body(&line);
        std::fs::remove_file(&path).expect("remove binary body file");
        assert_eq!(got.expect("binary file"), Some(vec![0xff, 0x00, 0xfe]));

        let err = body("c req -d @/no/such/file foo url").expect_err("missing file");
        assert!(matches!(err, Error::ReadFile(ref p, _) if p == "/no/such/file"));
    }
}
