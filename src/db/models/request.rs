use super::variable::VarString;
use crate::error::Error;
use reqwest::{Body, Method};
use sqlx::{FromRow, SqlitePool};
use std::collections::{HashMap, HashSet};
use std::convert::{TryFrom, TryInto};

#[derive(Debug, FromRow, PartialEq)]
/// Database representation of a Request
pub(crate) struct DbRequest {
    pub name: String,
    pub method: String,
    pub url: String,
    pub headers: String,
    pub body: Option<Vec<u8>>,
    pub body_kind: Option<String>,
}

impl From<Request> for DbRequest {
    fn from(req: Request) -> Self {
        Self {
            name: req.name,
            method: req.method.to_string(),
            url: req.url.to_string(),
            // Serialization can fail if `T`'s implementation of `Serialize` decides to fail, or if
            // `T` contains a map with non-string keys. We are serializing a vector of tuples with
            // known types, which should never fail.
            headers: serde_json::to_string(&req.headers).expect("headers serialize to JSON"),
            body_kind: req.body.as_ref().map(|b| b.kind().to_string()),
            body: req.body.map(|body| body.into_bytes()),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct Request {
    /// Name of the request
    pub name: String,
    /// HTTP method type
    pub method: Method,
    /// HTTP url string including protocol and parameters
    pub url: VarString,
    /// HTTP header key-value pairs
    pub headers: Vec<(VarString, VarString)>,
    /// HTTP request body
    pub body: Option<RequestBody>,
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) enum RequestBody {
    /// A blob of bytes
    Blob(Vec<u8>),
    /// A body that contains a variable string
    Payload(VarString),
}

impl RequestBody {
    fn into_bytes(self) -> Vec<u8> {
        match self {
            Self::Blob(body) => body,
            Self::Payload(v) => v.to_string().as_bytes().to_owned(),
        }
    }

    pub(crate) fn kind(&self) -> &'static str {
        match &self {
            RequestBody::Blob(_) => "raw",
            RequestBody::Payload(_) => "var",
        }
    }
}

impl Request {
    /// Create a new request object. Please note that method is case sensitive.
    pub(crate) fn new<N, M, U>(name: N, method: M, url: U) -> Self
    where
        N: Into<String>,
        M: TryInto<Method>,
        <M as TryInto<Method>>::Error: std::fmt::Debug,
        U: Into<VarString>,
    {
        Self {
            name: name.into(),
            method: method.try_into().unwrap_or(Method::GET),
            url: url.into(),
            headers: vec![],
            body: None,
        }
    }

    /// Add a single header key-value pair to the request.
    pub(crate) fn header<K, V>(mut self, key: K, value: V) -> Self
    where
        K: Into<VarString>,
        V: Into<VarString>,
    {
        self.headers.push((key.into(), value.into()));
        self
    }

    /// Add many header key-value pairs to the request.
    pub(crate) fn headers<K, V>(mut self, headers: Vec<(K, V)>) -> Self
    where
        K: Into<VarString>,
        V: Into<VarString>,
    {
        for (k, v) in headers {
            self = self.header(k, v)
        }
        self
    }

    /// Set the request body to exact data.
    /// This function is recommended if you don't intend to use variables in the request body.
    #[expect(dead_code, reason = "blob bodies are not exposed in the REPL yet")]
    pub(crate) fn body_raw<B>(mut self, body: B) -> Self
    where
        B: Into<Body>,
    {
        self.body = body
            .into()
            .as_bytes()
            .map(|body| RequestBody::Blob(body.to_owned()));
        self
    }

    /// Set the request body to a variable string.
    /// Bodies set by this function will be subject to variable replacement.
    pub(crate) fn body<B>(mut self, body: B) -> Self
    where
        B: Into<VarString>,
    {
        self.body = Some(RequestBody::Payload(body.into()));
        self
    }

    /// Build the HTTP request to send, with every {variable} replaced by
    /// its value in `values`.
    pub(crate) fn to_reqwest(
        &self,
        client: &reqwest::Client,
        values: &HashMap<String, String>,
    ) -> reqwest::RequestBuilder {
        let mut builder = client.request(self.method.clone(), self.url.substitute(values));
        for (key, value) in &self.headers {
            builder = builder.header(key.substitute(values), value.substitute(values));
        }
        match &self.body {
            Some(RequestBody::Blob(body)) => builder.body(body.clone()),
            Some(RequestBody::Payload(body)) => builder.body(body.substitute(values)),
            None => builder,
        }
    }

    /// Returns the unique set of input variables for this request.
    pub(crate) fn input_variables(&self) -> HashSet<&str> {
        let set_union = |vars: HashSet<_>, vs| vars.union(&vs).copied().collect();

        let mut vars = HashSet::new();
        vars = set_union(vars, self.url.variables());
        for (header, value) in &self.headers {
            vars = set_union(vars, header.variables());
            vars = set_union(vars, value.variables());
        }
        if let Some(RequestBody::Payload(body)) = &self.body {
            vars = set_union(vars, body.variables());
        }
        vars
    }

    /// Save the request to a sqlite database, replacing any request with
    /// the same name.
    pub(crate) async fn save(self, pool: &SqlitePool) -> Result<(), sqlx::Error> {
        let db_req: DbRequest = self.into();
        sqlx::query(
            "INSERT INTO requests
                (name, method, url, headers, body_kind, body)
                VALUES (?, ?, ?, ?, ?, ?)
                ON CONFLICT(name) DO UPDATE SET
                    method = excluded.method,
                    url = excluded.url,
                    headers = excluded.headers,
                    body_kind = excluded.body_kind,
                    body = excluded.body;",
        )
        .bind(db_req.name.as_str())
        .bind(db_req.method.as_str())
        .bind(db_req.url.as_str())
        .bind(db_req.headers.as_str())
        .bind(&db_req.body_kind)
        .bind(&db_req.body)
        .execute(pool)
        .await?;
        Ok(())
    }
}

impl TryFrom<DbRequest> for Request {
    type Error = Error;
    fn try_from(req: DbRequest) -> Result<Self, Self::Error> {
        let headers = serde_json::from_str(&req.headers)?;
        let body_kind = req.body_kind.as_deref();
        let body = req
            .body
            .map(|body| match body_kind {
                Some("raw") => Ok(RequestBody::Blob(body)),
                Some("var") => String::from_utf8(body)
                    .map(|b| RequestBody::Payload(b.into()))
                    .map_err(|e| e.into()),
                Some(k) => Err(Error::InvalidBodyKind(k.to_string())),
                None => Err(Error::MissingBodyKind),
            })
            .transpose()?;
        Ok(Self {
            name: req.name,
            method: req.method.parse()?,
            url: req.url.into(),
            headers,
            body,
        })
    }
}

#[cfg(test)]
mod test {
    use super::{Method, Request};
    use std::collections::HashSet;
    use std::str::FromStr;

    macro_rules! method {
        ($m:expr) => {
            Request::new("name", $m, "url").method
        };
    }

    macro_rules! set {
        ($( $x:expr ),*) => {{
            let mut set = HashSet::new();
            $( set.insert($x);)*
            set
        }};
    }

    #[test]
    fn method() {
        assert_eq!(method!(Method::GET), Method::GET);
        assert_eq!(method!("GET"), Method::GET);
        assert_eq!(method!("get"), Method::from_str("get").unwrap());
        assert_eq!(method!("foo"), Method::from_str("foo").unwrap());
        assert_eq!(method!(""), Method::GET);
    }

    #[test]
    fn headers() {
        assert_eq!(
            Request::new("foo", "bar", "baz")
                .header("foo", "bar")
                .header("bar", "baz")
                .headers
                .len(),
            2
        );
        assert_eq!(
            Request::new("foo", "bar", "baz")
                .header("foo", "bar")
                .headers(vec![("foo", "bar"), ("bar", "baz")])
                .headers
                .len(),
            3
        );
    }

    #[test]
    fn input_variables() {
        assert_eq!(
            Request::new("foo", "bar", "{baz}")
                .header("{header}", "{value}")
                .body("{body}{baz}")
                .input_variables(),
            set!["baz", "header", "value", "body"],
        );
    }
}
