use crate::db::{
    self,
    models::{secret, Environment, Request, Variable},
    Db,
};
use crate::error::{Error, Result};
use reqwest::{Method, StatusCode};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

pub(crate) struct Cmd<'db> {
    db: &'db Db,
}

impl<'db> Cmd<'db> {
    pub(crate) fn new(db: &'db Db) -> Self {
        Self { db }
    }

    pub(crate) async fn create_request(&self, args: CreateRequestArgs) -> Result<()> {
        let req = Request::new(args.name, args.method, args.url).headers(args.headers);
        // A text body can hold {variables}; anything else is sent as is.
        let req = match args.body.map(String::from_utf8) {
            Some(Ok(text)) => req.body(text),
            Some(Err(e)) => req.body_raw(e.into_bytes()),
            None => req,
        };

        req.save(self.db.pool()).await?;
        Ok(())
    }

    /// Send the request named in `args` once for each set of `values` its
    /// {variables} take (see `value_sets`), handing each exchange to
    /// `on_exchange` as it completes. Stops at the first failure.
    pub(crate) async fn run_request(
        &self,
        args: RunRequestArgs,
        values: &HashMap<String, Vec<Value>>,
        mut on_exchange: impl FnMut(Exchange),
    ) -> Result<()> {
        let req = db::query_as_request!(
            sqlx::query_as("SELECT * FROM requests WHERE name = ?")
                .bind(&args.name)
                .fetch_all(self.db.pool())
                .await?
        )
        .pop()
        .ok_or(Error::RequestNotFound(args.name))?;

        let sets = value_sets(&req.input_variables(), values)?;
        let client = reqwest::Client::builder().timeout(TIMEOUT).build()?;
        for set in sets {
            let texts = set
                .iter()
                .map(|(name, v)| (name.clone(), v.text.clone()))
                .collect();
            let request = req.to_reqwest(&client, &texts).build()?;
            let secrets: Vec<Secret> = set
                .values()
                .filter_map(|v| {
                    let id = v.secret.clone()?;
                    Some(Secret {
                        text: v.text.clone(),
                        id,
                    })
                })
                .collect();
            let sent = masked_sent(&req, &client, &set)?;
            let resp = client.execute(request).await?;
            on_exchange(Exchange {
                sent,
                secrets,
                status: resp.status(),
                headers: header_pairs(resp.headers()),
                body: resp.bytes().await?.to_vec(),
            });
        }
        Ok(())
    }

    /// Save a value of `args.name` for each environment. A secret's tag,
    /// `[f38ec0]`, is swapped for the secret's value, and the copy is
    /// secret too. Nothing is saved if a tag isn't a secret's.
    pub(crate) async fn create_variable(&self, args: CreateVariableArgs) -> Result<()> {
        let mut vars = Vec::new();
        for (env, val) in args.env_vals {
            let (value, is_secret) = match secret::parse_tag(&val) {
                Some(id) => match secret::value_of(self.db.pool(), id).await? {
                    Some(value) => (value, true),
                    None => return Err(Error::SecretNotFound(val)),
                },
                None => (val, args.is_secret),
            };
            vars.push(Variable::new(
                &args.name,
                env,
                value,
                is_secret,
                &args.source,
            ));
        }
        for var in vars {
            var.save(self.db.pool()).await?;
        }
        Ok(())
    }

    pub(crate) async fn delete_requests(&self, args: DeleteRequestsArgs) -> Result<()> {
        for name in args.names {
            let deleted = sqlx::query("DELETE FROM requests WHERE name = ?")
                .bind(&name)
                .execute(self.db.pool())
                .await?
                .rows_affected();
            if deleted == 0 {
                eprintln!("[!] No request with name: '{}'", name);
            }
        }
        Ok(())
    }

    /// Delete each variable named or numbered in `args`, only from `env`
    /// when there is one.
    pub(crate) async fn delete_variables(
        &self,
        args: DeleteVariablesArgs,
        env: Option<&Environment>,
    ) -> Result<()> {
        // TODO: display deleted variables
        let env = env.map(|e| e.name.as_str());
        for name_or_id in args.name_or_ids.iter() {
            let vars: Vec<i32> = sqlx::query_scalar(
                "SELECT id FROM variables
                    WHERE (name = ?1 OR id = ?1) AND (?2 IS NULL OR env = ?2)",
            )
            .bind(name_or_id)
            .bind(env)
            .fetch_all(self.db.pool())
            .await?;
            if vars.is_empty() {
                match env {
                    Some(env) => eprintln!(
                        "[!] No variable with name or ID in environment '{env}': '{name_or_id}'"
                    ),
                    None => eprintln!("[!] No variable with name or ID: '{name_or_id}'"),
                }
                continue;
            }
            sqlx::query(&format!(
                "DELETE FROM variables WHERE id IN ({})",
                vars.into_iter()
                    .map(|i| i.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            ))
            .execute(self.db.pool())
            .await?;
        }
        // A secret goes with the last variable that had it.
        secret::prune(self.db.pool()).await?;
        Ok(())
    }

    pub(crate) async fn get_requests(&self, args: GetRequestsArgs) -> Result<Vec<Request>> {
        let reqs = db::query_as_request!(
            sqlx::query_as("SELECT * FROM requests")
                .fetch_all(self.db.pool())
                .await?
        );
        Ok(reqs
            .into_iter()
            .filter(|r| matches_any(&args.filters, &r.name))
            .collect())
    }

    pub(crate) async fn get_variables(&self, args: GetVariablesArgs) -> Result<Vec<Variable>> {
        let vars = db::query_as_variable!(
            sqlx::query_as(
                "SELECT v.*, s.id AS secret_id FROM variables v
                    LEFT JOIN secrets s ON v.is_secret AND s.value = v.value
                    ORDER BY v.id"
            )
            .fetch_all(self.db.pool())
            .await?
        );
        Ok(vars
            .into_iter()
            .filter(|v| matches_any(&args.filters, &v.name))
            .collect())
    }

    pub(crate) async fn get_environments(&self, args: GetEnvironmentsArgs) -> Result<Vec<String>> {
        let envs: Vec<String> = sqlx::query_scalar("SELECT DISTINCT env FROM variables")
            .fetch_all(self.db.pool())
            .await?;
        Ok(envs
            .into_iter()
            .filter(|e| matches_any(&args.filters, e))
            .collect())
    }
}

/// How long to wait for a response before giving up.
const TIMEOUT: Duration = Duration::from_secs(30);

/// A request that was sent, and its response.
#[derive(Debug)]
pub(crate) struct Exchange {
    /// With each secret masked where it was used.
    pub sent: Sent,
    /// The secret values that went out, to mask if the response echoes
    /// them.
    pub secrets: Vec<Secret>,
    pub status: StatusCode,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// What went out, after variables were replaced.
#[derive(Debug)]
pub(crate) struct Sent {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

impl From<&reqwest::Request> for Sent {
    fn from(request: &reqwest::Request) -> Self {
        Self {
            method: request.method().clone(),
            url: request.url().to_string(),
            headers: header_pairs(request.headers()),
        }
    }
}

/// One value of a variable.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Value {
    pub text: String,
    /// The secret's ID, shown as its tag instead of `text`.
    pub secret: Option<String>,
}

/// A secret value that went out, and its ID.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Secret {
    pub text: String,
    pub id: String,
}

/// `req` as sent with `set`, each secret shown as its tag where it was
/// used. Secrets are filled in as markers that URL and header encoding
/// leave alone, then the markers are swapped for tags, so a secret is
/// hidden in whatever form it went out in, and other text is left alone.
/// A marker can't stand in for URL structure, like a secret `{base}` of
/// `https://host`: when the URL doesn't parse with the markers, it shows
/// as the tags of the secrets it uses.
fn masked_sent(
    req: &Request,
    client: &reqwest::Client,
    set: &HashMap<String, Value>,
) -> Result<Sent> {
    let mut markers = Vec::new();
    let mut values = HashMap::new();
    for (name, value) in set {
        let text = match &value.secret {
            Some(id) => {
                let marker = format!("zzrepostsecret{}zz", markers.len());
                markers.push((marker.clone(), secret::colored_tag(id)));
                marker
            }
            None => value.text.clone(),
        };
        values.insert(name.clone(), text);
    }
    let unmark = |s: String| {
        markers
            .iter()
            .fold(s, |s, (marker, tag)| s.replace(marker.as_str(), tag))
    };
    let (sent, url) = match req.to_reqwest(client, &values).build() {
        Ok(request) => {
            let sent = Sent::from(&request);
            let url = unmark(sent.url.clone());
            (sent, url)
        }
        Err(_) => {
            // Markers are valid in headers, so only the URL can fail
            // here. Build the rest on a stand-in URL.
            let mut ids: Vec<_> = req
                .url
                .variables()
                .into_iter()
                .filter_map(|name| set.get(name)?.secret.as_deref())
                .collect();
            ids.sort_unstable();
            ids.dedup();
            let url = ids
                .into_iter()
                .map(secret::colored_tag)
                .collect::<Vec<_>>()
                .join(" ");
            let req = Request {
                url: "http://masked/".into(),
                ..req.clone()
            };
            let sent = Sent::from(&req.to_reqwest(client, &values).build()?);
            (sent, url)
        }
    };
    Ok(Sent {
        url,
        headers: sent
            .headers
            .into_iter()
            .map(|(k, v)| (unmark(k), unmark(v)))
            .collect(),
        ..sent
    })
}

/// `text` with each of `secrets` replaced by its tag, longest first so a
/// secret inside another is masked whole.
pub(crate) fn mask_secrets(mut text: String, secrets: &[Secret]) -> String {
    let mut secrets: Vec<_> = secrets.iter().filter(|s| !s.text.is_empty()).collect();
    secrets.sort_by_key(|s| std::cmp::Reverse(s.text.len()));
    for s in secrets {
        text = text.replace(s.text.as_str(), &secret::colored_tag(&s.id));
    }
    text
}

/// One value per name in `names` for each request to send. A name may
/// have several values: there are as many requests as the longest list,
/// the i-th taking each name's i-th value, with shorter lists starting
/// over. Every name needs at least one value.
fn value_sets<T: Clone>(
    names: &HashSet<&str>,
    values: &HashMap<String, Vec<T>>,
) -> Result<Vec<HashMap<String, T>>> {
    let mut missing: Vec<_> = names
        .iter()
        .filter(|name| values.get(**name).is_none_or(Vec::is_empty))
        .copied()
        .collect();
    if !missing.is_empty() {
        missing.sort_unstable();
        return Err(Error::MissingVariables(missing.join(", ")));
    }
    let lists: Vec<(&str, &Vec<T>)> = names.iter().map(|n| (*n, &values[*n])).collect();
    let count = lists.iter().map(|(_, vs)| vs.len()).max().unwrap_or(1);
    Ok((0..count)
        .map(|i| {
            lists
                .iter()
                .map(|(name, vs)| (name.to_string(), vs[i % vs.len()].clone()))
                .collect()
        })
        .collect())
}

fn header_pairs(headers: &reqwest::header::HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(k, v)| {
            (
                k.to_string(),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect()
}

/// Whether `name` contains any of `filters`. No filters matches everything.
pub(crate) fn matches_any(filters: &[String], name: &str) -> bool {
    filters.is_empty() || filters.iter().any(|f| name.contains(f.as_str()))
}

#[derive(Debug)]
pub(crate) struct CreateRequestArgs {
    pub name: String,
    pub url: String,
    pub method: Method,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

#[derive(Debug)]
pub(crate) struct CreateVariableArgs {
    pub name: String,
    pub env_vals: Vec<(String, String)>,
    pub is_secret: bool,
    pub source: String,
}

#[derive(Debug)]
pub(crate) struct GetRequestsArgs {
    pub filters: Vec<String>,
}

#[derive(Debug)]
pub(crate) struct GetVariablesArgs {
    pub filters: Vec<String>,
}

#[derive(Debug)]
pub(crate) struct GetEnvironmentsArgs {
    pub filters: Vec<String>,
}

#[derive(Debug)]
pub(crate) struct DeleteVariablesArgs {
    pub name_or_ids: Vec<String>,
}

#[derive(Debug)]
pub(crate) struct RunRequestArgs {
    pub name: String,
}

#[derive(Debug)]
pub(crate) struct DeleteRequestsArgs {
    pub names: Vec<String>,
}

#[cfg(test)]
mod test {
    use super::*;

    #[tokio::test]
    async fn print_filters() {
        let db = Db::new_isolated().await;
        let cmd = Cmd::new(&db);
        for name in ["get-user", "create-user", "get-team"] {
            Request::new(name, Method::GET, "http://x")
                .save(db.pool())
                .await
                .expect("save request");
        }
        for (name, env) in [("token", "dev"), ("user_id", "prod")] {
            Variable::new(name, env, "1", false, "user")
                .save(db.pool())
                .await
                .expect("save variable");
        }
        let filters = |fs: &[&str]| fs.iter().map(|f| f.to_string()).collect::<Vec<_>>();

        let reqs = cmd
            .get_requests(GetRequestsArgs {
                filters: filters(&["team", "create"]),
            })
            .await
            .expect("get requests");
        let mut names: Vec<_> = reqs.into_iter().map(|r| r.name).collect();
        names.sort();
        assert_eq!(names, ["create-user", "get-team"]);

        let all = GetRequestsArgs { filters: vec![] };
        assert_eq!(cmd.get_requests(all).await.expect("all").len(), 3);

        let vars = cmd
            .get_variables(GetVariablesArgs {
                filters: filters(&["user"]),
            })
            .await
            .expect("get variables");
        assert_eq!(vars.len(), 1);
        assert_eq!(vars[0].name, "user_id");

        let envs = cmd
            .get_environments(GetEnvironmentsArgs {
                filters: filters(&["pr"]),
            })
            .await
            .expect("get environments");
        assert_eq!(envs, ["prod"]);
    }

    #[tokio::test]
    async fn create_variable_from_a_tag() {
        let db = Db::new_isolated().await;
        let cmd = Cmd::new(&db);
        Variable::new("token", "dev", "hunter2", true, "user")
            .save(db.pool())
            .await
            .expect("save secret");
        let id = secret::register(db.pool(), "hunter2")
            .await
            .expect("secret id");
        let create = |name: &str, pairs: &[(&str, &str)]| CreateVariableArgs {
            name: name.to_string(),
            env_vals: pairs
                .iter()
                .map(|(e, v)| (e.to_string(), v.to_string()))
                .collect(),
            is_secret: false,
            source: String::from("user"),
        };
        let rows = || async {
            let rows: Vec<(String, String, String, bool)> =
                sqlx::query_as("SELECT name, env, value, is_secret FROM variables ORDER BY id")
                    .fetch_all(db.pool())
                    .await
                    .expect("select");
            rows
        };

        // Any variable can use any secret of the workspace.
        let tag = secret::tag(&id);
        cmd.create_variable(create("key", &[("prod", &tag)]))
            .await
            .expect("copy the secret");
        let copied = rows().await.pop().expect("a row");
        assert_eq!(
            copied,
            ("key".into(), "prod".into(), "hunter2".into(), true)
        );

        // A tag no secret has: nothing saved.
        let other = if id == "000000" {
            "[000001]"
        } else {
            "[000000]"
        };
        let err = cmd
            .create_variable(create("key", &[("qa", "x"), ("stage", other)]))
            .await;
        assert!(matches!(err, Err(Error::SecretNotFound(t)) if t == other));
        assert_eq!(rows().await.len(), 2);
    }

    #[tokio::test]
    async fn a_secret_goes_with_its_last_variable() {
        let db = Db::new_isolated().await;
        Variable::new("token", "dev", "hunter2", true, "user")
            .save(db.pool())
            .await
            .expect("save secret");
        let id = secret::register(db.pool(), "hunter2")
            .await
            .expect("secret id");
        let args = DeleteVariablesArgs {
            name_or_ids: vec![String::from("token")],
        };
        Cmd::new(&db)
            .delete_variables(args, None)
            .await
            .expect("delete");
        let left = secret::value_of(db.pool(), &id).await.expect("lookup");
        assert_eq!(left, None);
    }

    #[tokio::test]
    async fn delete_variables_reports_db_errors() {
        let db = Db::new_isolated().await;
        db.pool().close().await;
        let args = DeleteVariablesArgs {
            name_or_ids: vec![String::from("token")],
        };
        let err = Cmd::new(&db).delete_variables(args, None).await;
        assert!(matches!(err, Err(Error::Db(_))), "{err:?}");
    }

    #[tokio::test]
    async fn delete_variables_in_the_environment() {
        let db = Db::new_isolated().await;
        let cmd = Cmd::new(&db);
        for (name, env) in [("token", "dev"), ("token", "prod"), ("id", "prod")] {
            Variable::new(name, env, "1", false, "user")
                .save(db.pool())
                .await
                .expect("save variable");
        }
        let remaining = || async {
            let rows: Vec<(String, String)> =
                sqlx::query_as("SELECT name, env FROM variables ORDER BY id")
                    .fetch_all(db.pool())
                    .await
                    .expect("select");
            rows
        };
        let delete = |names: &[&str]| DeleteVariablesArgs {
            name_or_ids: names.iter().map(|n| n.to_string()).collect(),
        };
        let row = |n: &str, e: &str| (n.to_string(), e.to_string());

        // id 3 is in prod, so dev leaves it alone.
        let dev = Environment::from("dev");
        cmd.delete_variables(delete(&["token", "3"]), Some(&dev))
            .await
            .expect("delete in dev");
        assert_eq!(remaining().await, [row("token", "prod"), row("id", "prod")]);

        cmd.delete_variables(delete(&["token"]), None)
            .await
            .expect("delete everywhere");
        assert_eq!(remaining().await, [row("id", "prod")]);
    }

    /// Serve one HTTP exchange on a local port: return the request it got
    /// and answer with `response`.
    async fn serve_once(response: &'static str) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local addr");
        let handle = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("accept");
            let mut got = Vec::new();
            let mut buf = [0; 1024];
            loop {
                let n = sock.read(&mut buf).await.expect("read");
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_string();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let len = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: "))
                        .map_or(0, |l| l.parse().expect("content length"));
                    if n == 0 || body.len() >= len {
                        break;
                    }
                }
            }
            sock.write_all(response.as_bytes()).await.expect("write");
            String::from_utf8(got).expect("utf-8 request")
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn run_request_substitutes_and_sends() {
        let (base, server) =
            serve_once("HTTP/1.1 201 Created\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok")
                .await;
        let db = Db::new_isolated().await;
        Request::new("create-user", Method::POST, format!("{base}/users/{{id}}"))
            .header("x-token", "{token}")
            .body("{\"name\": \"{name}\"}")
            .save(db.pool())
            .await
            .expect("save request");
        let values = plain(values(&[
            ("id", &["7"]),
            ("token", &["abc"]),
            ("name", &["ann"]),
        ]));

        let args = RunRequestArgs {
            name: String::from("create-user"),
        };
        let mut got = Vec::new();
        Cmd::new(&db)
            .run_request(args, &values, |x| got.push(x))
            .await
            .expect("run request");
        let [x] = &got[..] else {
            panic!("one exchange: {got:?}");
        };
        assert_eq!(x.status, StatusCode::CREATED);
        assert_eq!(x.body, b"ok");
        assert_eq!(x.sent.url, format!("{base}/users/7"));

        let got = server.await.expect("server");
        assert!(got.starts_with("POST /users/7 HTTP/1.1\r\n"), "{got}");
        assert!(got.contains("x-token: abc\r\n"), "{got}");
        assert!(got.ends_with("{\"name\": \"ann\"}"), "{got}");
    }

    #[tokio::test]
    async fn run_request_failures() {
        let db = Db::new_isolated().await;
        let cmd = Cmd::new(&db);
        Request::new("get-user", Method::GET, "http://localhost/{id}/{b}")
            .save(db.pool())
            .await
            .expect("save request");
        let run = |name: &str| RunRequestArgs {
            name: name.to_string(),
        };

        let none = HashMap::new();
        let err = cmd.run_request(run("nope"), &none, drop).await;
        assert!(matches!(err, Err(Error::RequestNotFound(n)) if n == "nope"));
        let err = cmd.run_request(run("get-user"), &none, drop).await;
        assert!(matches!(err, Err(Error::MissingVariables(v)) if v == "b, id"));
    }

    fn values(pairs: &[(&str, &[&str])]) -> HashMap<String, Vec<String>> {
        pairs
            .iter()
            .map(|(k, vs)| (k.to_string(), vs.iter().map(|v| v.to_string()).collect()))
            .collect()
    }

    /// `values` as variables that aren't secret.
    fn plain(values: HashMap<String, Vec<String>>) -> HashMap<String, Vec<Value>> {
        values
            .into_iter()
            .map(|(k, vs)| {
                let vs = vs.into_iter().map(|text| Value { text, secret: None });
                (k, vs.collect())
            })
            .collect()
    }

    #[tokio::test]
    async fn a_secret_that_shapes_the_url_masks_all_of_it() {
        let (base, server) =
            serve_once("HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await;
        let db = Db::new_isolated().await;
        Request::new("get-user", Method::GET, "{base}/u")
            .header("x-token", "{base}")
            .save(db.pool())
            .await
            .expect("save request");
        // Sent as http://…, so its text isn't in the URL that went out.
        let base = base.replacen("http", "HTTP", 1);
        let values = HashMap::from([(
            "base".to_string(),
            vec![Value {
                text: base,
                secret: Some(String::from("f38ec0")),
            }],
        )]);

        let mut got = Vec::new();
        Cmd::new(&db)
            .run_request(
                RunRequestArgs {
                    name: String::from("get-user"),
                },
                &values,
                |x| got.push(x),
            )
            .await
            .expect("run request");
        server.await.expect("server");
        let [x] = &got[..] else {
            panic!("one exchange: {got:?}");
        };
        assert_eq!(x.sent.url, "[f38ec0]");
        let header = x.sent.headers.iter().find(|(h, _)| h == "x-token");
        assert_eq!(header.map(|(_, v)| &**v), Some("[f38ec0]"));
    }

    #[tokio::test]
    async fn secrets_are_masked_where_they_were_used() {
        let (base, server) = serve_once(
            "HTTP/1.1 200 OK\r\ncontent-length: 17\r\nconnection: close\r\n\r\nadmin a b x-y-zzz",
        )
        .await;
        let db = Db::new_isolated().await;
        Request::new(
            "get-user",
            Method::GET,
            format!("{base}/u/{{token}}?who=admin"),
        )
        .header("x-token", "{token}")
        .header("x-plain", "{plain}")
        .save(db.pool())
        .await
        .expect("save request");
        let value = |text: &str, secret: Option<&str>| Value {
            text: text.to_string(),
            secret: secret.map(String::from),
        };
        let values = HashMap::from([
            ("token".to_string(), vec![value("a b", Some("f38ec0"))]),
            ("plain".to_string(), vec![value("admin", None)]),
            ("other".to_string(), vec![value("x-y", Some("0a0f12"))]),
        ]);

        let mut got = Vec::new();
        Cmd::new(&db)
            .run_request(
                RunRequestArgs {
                    name: String::from("get-user"),
                },
                &values,
                |x| got.push(x),
            )
            .await
            .expect("run request");
        server.await.expect("server");
        let [x] = &got[..] else {
            panic!("one exchange: {got:?}");
        };

        // Percent-encoded in the URL, and still masked; admin isn't.
        assert_eq!(x.sent.url, format!("{base}/u/[f38ec0]?who=admin"));
        let header = |k: &str| {
            x.sent
                .headers
                .iter()
                .find(|(h, _)| h == k)
                .map(|(_, v)| &**v)
        };
        assert_eq!(header("x-token"), Some("[f38ec0]"));
        assert_eq!(header("x-plain"), Some("admin"));
        // Only the secret that was sent is masked in the response.
        let body = mask_secrets(String::from_utf8_lossy(&x.body).into(), &x.secrets);
        assert_eq!(body, "admin [f38ec0] x-y-zzz");
    }

    #[test]
    fn masks_secrets() {
        let secret = |text: &str, id: &str| Secret {
            text: text.to_string(),
            id: id.to_string(),
        };
        let secrets = [
            secret("abc", "aaaaaa"),
            secret("abcdef", "bbbbbb"),
            secret("", "cccccc"),
        ];
        assert_eq!(
            mask_secrets("> x-token: abcdef, abc".into(), &secrets),
            "> x-token: [bbbbbb], [aaaaaa]"
        );
        assert_eq!(mask_secrets("nothing".into(), &secrets), "nothing");
    }

    #[test]
    fn value_sets_pair_values_and_start_over() {
        let all = values(&[("a", &["1", "2", "3"]), ("b", &["x", "y"]), ("c", &["k"])]);
        let names = HashSet::from(["a", "b"]);
        let sets = value_sets(&names, &all).expect("value sets");
        let got: Vec<_> = sets.iter().map(|s| (&*s["a"], &*s["b"])).collect();
        assert_eq!(got, [("1", "x"), ("2", "y"), ("3", "x")]);
        assert!(sets.iter().all(|s| s.len() == 2), "only the names asked");

        let sets = value_sets(&HashSet::new(), &all).expect("no names");
        assert_eq!(sets, [HashMap::new()], "one request with no variables");

        let empty = values(&[("a", &[])]);
        let err = value_sets(&HashSet::from(["a"]), &empty);
        assert!(matches!(err, Err(Error::MissingVariables(v)) if v == "a"));
    }
}
