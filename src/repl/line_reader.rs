use rustyline::completion::{Completer, Pair};
use rustyline::config::OutputStreamType;
use rustyline::{
    error::ReadlineError, CompletionType, Config, Context, EditMode, Editor,
    Result as ReadlineResult,
};
use rustyline_derive::{Helper, Highlighter, Hinter, Validator};

use super::state::ReplState;
use crate::db;
use crate::error::Result;
use crate::repl::parser::{self, ArgKey, CommandKind, Expect, Matches, OptKey};
use std::collections::HashSet;
use std::iter;
use tokio::runtime::Handle;

pub(super) struct LineReader {
    reader: Editor<CommandCompleter>,
    line: Option<String>,
}

impl LineReader {
    pub(super) fn new() -> Self {
        let config = Config::builder()
            .completion_type(CompletionType::List)
            .edit_mode(EditMode::Vi)
            .output_stream(OutputStreamType::Stdout)
            .build();

        Self {
            reader: Editor::with_config(config),
            line: None,
        }
    }

    pub(super) fn set_completer(&mut self, state: ReplState) {
        self.reader.set_helper(Some(CommandCompleter { state }));
    }

    pub(super) fn read_line(&mut self, input: &mut String, prompt: &str) -> Option<()> {
        input.clear();
        let readline = match self.line.take() {
            Some(line) => self.reader.readline_with_initial(prompt, (&line, "")),
            None => self.reader.readline(prompt),
        };
        match readline {
            Ok(line) => {
                self.reader.add_history_entry(line.as_str());
                *input = line;
                Some(())
            }
            Err(ReadlineError::Interrupted) => Some(()),
            Err(ReadlineError::Eof) => {
                // TODO: save history
                // self.reader
                //     .save_history(&self.history_filepath())
                //     .unwrap_or(());
                None
            }
            Err(_) => {
                // TODO: save history
                // self.reader
                //     .save_history(&self.history_filepath())
                //     .unwrap_or(());
                None
            }
        }
    }

    pub(super) fn set_line(&mut self, line: String) {
        self.line = Some(line);
    }
}

#[derive(Helper, Validator, Highlighter, Hinter)]
struct CommandCompleter {
    state: ReplState,
}
impl Completer for CommandCompleter {
    type Candidate = Pair;

    fn complete(
        &self,
        line: &str,
        pos: usize,
        _ctx: &Context<'_>,
    ) -> ReadlineResult<(usize, Vec<Self::Candidate>)> {
        let line = &line[..pos];
        let parsed = parser::parse_completion(line);
        // Complete the unquoted word, then put back a quote the user opened.
        let token = parsed.cursor_token.as_ref();
        let start = token.map_or(pos, |t| t.span.start);
        let prefix = token.map_or("", |t| t.value.as_ref());
        let delim = token
            .and_then(|t| t.raw.chars().next())
            .filter(|c| *c == '\'' || *c == '"');
        let candidates = match (parsed.kind, parsed.cursor) {
            (_, Some(Expect::Command(cmds))) => cmds
                .iter()
                .filter_map(|aliases| aliases.iter().find(|cand| cand.starts_with(prefix)))
                .copied()
                .map(SmartCompletion::default)
                .map(Pair::from)
                .collect(),
            (Some(kind), Some(Expect::OptKey)) => kind
                .options()
                .iter()
                .flat_map(|opt| opt.completions())
                .copied()
                .filter(|cand| cand.starts_with(prefix))
                .map(SmartCompletion::default)
                .map(Pair::from)
                .collect(),
            (Some(kind), Some(cursor)) => {
                let matches = parsed.matches;
                let candidates = tokio::task::block_in_place(|| {
                    Handle::current().block_on(async {
                        self.smart_complete(prefix, delim, kind, cursor, matches)
                            .await
                    })
                })
                .unwrap_or_default();
                return Ok((start, candidates));
            }
            _ => vec![],
        };

        Ok((start, candidates))
    }
}

impl CommandCompleter {
    #[rustfmt::skip]
    const COMMON_HEADERS: &'static [&'static str] = &[
        "A-IM", "Accept", "Accept-Charset", "Accept-Datetime", "Accept-Encoding",
        "Accept-Language", "Access-Control-Request-Method", "Access-Control-Request-Headers",
        "Authorization", "Cache-Control", "Connection", "Permanent", "Content-Encoding",
        "Content-Length", "Content-MD5", "Content-Type", "Cookie", "Date", "Expect",
        "Forwarded", "From", "Host", "HTTP2-Settings", "If-Match", "If-Modified-Since",
        "If-None-Match", "If-Range", "If-Unmodified-Since", "Max-Forwards", "Origin",
        "Pragma", "Prefer", "Proxy-Authorization", "Range", "Referer", "TE", "Trailer",
        "Transfer-Encoding", "User-Agent", "Upgrade", "Via", "Warning",
    ];
    const COMMON_METHODS: &'static [&'static str] = &[
        "GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE", "CONNECT",
    ];
    async fn smart_complete(
        &self,
        prefix: &str,
        delim: Option<char>,
        kind: CommandKind,
        cursor: Expect,
        matches: Matches,
    ) -> Result<Vec<Pair>> {
        Ok(match kind {
            CommandKind::SetEnvironment => self.set_environment(cursor).await,
            CommandKind::SetWorkspace => self.set_workspace(cursor).await,
            CommandKind::CreateRequest => self.create_request(prefix, cursor).await,
            CommandKind::CreateVariable => self.create_variable(prefix, matches, cursor).await,
            CommandKind::DeleteRequests => self.delete_requests(matches).await,
            CommandKind::DeleteVariables => self.delete_variables(matches).await,
            _ => return Ok(vec![]),
        }?
        .into_iter()
        .filter(|cand| cand.starts_with(prefix))
        .map(|cand| cand.with_delim(delim))
        .map(Pair::from)
        .collect())
    }

    async fn create_request(&self, prefix: &str, cursor: Expect) -> Result<Vec<SmartCompletion>> {
        match cursor {
            Expect::Arg(ArgKey::Name) => {
                if let Some((prefix, _)) = prefix.split_once('-') {
                    let existing_requests: HashSet<_> = sqlx::query_scalar::<_, String>(
                        "SELECT name FROM requests WHERE name LIKE '%-%'",
                    )
                    .fetch_all(self.state.db.pool())
                    .await?
                    .into_iter()
                    .collect();
                    let requests: HashSet<_> = existing_requests
                        .iter()
                        .filter_map(|s| s.split_once('-'))
                        .map(|(_, name)| format!("{prefix}-{name}"))
                        .filter(|name| !existing_requests.contains(name))
                        .collect();
                    Ok(requests.into_iter().map(SmartCompletion::default).collect())
                } else {
                    // TODO: should this find all names and generate all {prefix}-{name} combos
                    // that are missing?
                    Ok([
                        "get-", "create-", "update-", "delete-", "post-", "put-", "patch-", "head-",
                    ]
                    .iter()
                    .map(SmartCompletion::partial)
                    .collect())
                }
            }
            Expect::Arg(ArgKey::Url) => {
                // TODO
                Ok(vec![])
            }
            Expect::Arg(_) => Ok(vec![]),
            Expect::OptValue(OptKey::Header) => Ok(Self::COMMON_HEADERS
                .iter()
                .map(SmartCompletion::header_key)
                .collect()),
            Expect::OptValue(OptKey::Method) => Ok(Self::COMMON_METHODS
                .iter()
                .map(SmartCompletion::method)
                .collect()),
            _ => Ok(vec![]),
        }
    }

    async fn create_variable(
        &self,
        prefix: &str,
        matches: Matches,
        cursor: Expect,
    ) -> Result<Vec<SmartCompletion>> {
        match cursor {
            Expect::Arg(ArgKey::Name) => {
                // Name will probably come from request variables.
                let requests = db::query_as_request!(
                    sqlx::query_as("SELECT * FROM requests")
                        .fetch_all(self.state.db.pool())
                        .await?
                );
                let variables: Vec<_> = requests.iter().map(|r| r.input_variables()).collect();
                let variables: HashSet<_> = variables.iter().flat_map(|v| v.iter()).collect();
                Ok(variables.iter().map(SmartCompletion::default).collect())
            }
            Expect::Arg(_) => {
                // environment=value completion
                // If ArgKey::Name is not the completion, the name was given.
                let Some(name) = matches.arg(ArgKey::Name) else {
                    return Ok(vec![]);
                };
                match prefix.split_once('=') {
                    None => {
                        // Environment part of the environment=value completion.
                        let env_vals = matches.arg_values(ArgKey::EnvVal);
                        let existing_envs: HashSet<_> = env_vals
                            .iter()
                            .filter_map(|ev| ev.split_once('=').map(|(e, _v)| e))
                            .collect();
                        // Return environments that exist but don't have a variable associated with
                        // name.
                        Ok(sqlx::query_scalar(
                            "SELECT DISTINCT env FROM variables WHERE name != ?1 AND
                            (env NOT IN (SELECT DISTINCT env FROM variables WHERE name = ?1))",
                        )
                        .bind(name)
                        .fetch_all(self.state.db.pool())
                        .await?
                        .into_iter()
                        .chain(self.state.env.iter().map(|e| e.name.clone()))
                        .filter(|cand: &String| !existing_envs.contains(cand.as_str()))
                        .map(SmartCompletion::env_val_key)
                        .collect())
                    }
                    Some((env, _)) => {
                        // Values other environments give this name, keeping
                        // the env= already typed so the replacement and the
                        // prefix filter both see the whole word.
                        Ok(sqlx::query_scalar::<_, String>(
                            "SELECT DISTINCT value FROM variables WHERE name = ?1 AND env != ?2",
                        )
                        .bind(name)
                        .bind(env)
                        .fetch_all(self.state.db.pool())
                        .await?
                        .into_iter()
                        .map(|value| SmartCompletion::default(format!("{env}={value}")))
                        .collect())
                    }
                }
            }
            _ => Ok(vec![]),
        }
    }

    async fn delete_requests(&self, matches: Matches) -> Result<Vec<SmartCompletion>> {
        let existing_names: HashSet<_> = matches.arg_values(ArgKey::Name).into_iter().collect();
        Ok(sqlx::query_scalar::<_, String>("SELECT name FROM requests")
            .fetch_all(self.state.db.pool())
            .await?
            .into_iter()
            .filter(|s| !existing_names.contains(s))
            .map(SmartCompletion::default)
            .collect())
    }

    async fn delete_variables(&self, matches: Matches) -> Result<Vec<SmartCompletion>> {
        // TODO: complete IDs
        let existing_names: HashSet<_> = matches.arg_values(ArgKey::Name).into_iter().collect();
        Ok(
            sqlx::query_scalar::<_, String>("SELECT DISTINCT name FROM variables")
                .fetch_all(self.state.db.pool())
                .await?
                .into_iter()
                .filter(|s| !existing_names.contains(s))
                .map(SmartCompletion::default)
                .collect(),
        )
    }

    async fn set_workspace(&self, cursor: Expect) -> Result<Vec<SmartCompletion>> {
        let candidates = match cursor {
            Expect::Arg(ArgKey::Name) => self.state.workspaces()?,
            _ => return Ok(vec![]),
        };
        Ok(candidates
            .into_iter()
            .chain(iter::once(String::from("playground")))
            .filter(|ws| ws != self.state.db.name())
            .map(SmartCompletion::default)
            .collect())
    }

    async fn set_environment(&self, cursor: Expect) -> Result<Vec<SmartCompletion>> {
        Ok(match cursor {
            Expect::Arg(ArgKey::Name) => {
                sqlx::query_scalar::<_, String>("SELECT DISTINCT env FROM variables")
                    .fetch_all(self.state.db.pool())
                    .await?
            }
            _ => return Ok(vec![]),
        }
        .into_iter()
        .filter(|e| {
            if let Some(env) = &self.state.env {
                e != env.as_ref()
            } else {
                true
            }
        })
        .map(SmartCompletion::default)
        .collect())
    }
}

struct SmartCompletion {
    display: String,
    kind: CompletionKind,
    delim: Option<char>,
}

enum CompletionKind {
    Default,
    Partial,
    HeaderKey,
    Method,
    EnvValKey,
}

impl SmartCompletion {
    fn new(kind: CompletionKind, value: impl AsRef<str>) -> Self {
        Self {
            kind,
            display: value.as_ref().to_string(),
            delim: None,
        }
    }
    fn default(s: impl AsRef<str>) -> Self {
        Self::new(CompletionKind::Default, s)
    }
    fn partial(s: impl AsRef<str>) -> Self {
        Self::new(CompletionKind::Partial, s)
    }
    fn header_key(s: impl AsRef<str>) -> Self {
        Self::new(CompletionKind::HeaderKey, s)
    }
    fn method(s: impl AsRef<str>) -> Self {
        Self::new(CompletionKind::Method, s)
    }
    fn env_val_key(s: impl AsRef<str>) -> Self {
        Self::new(CompletionKind::EnvValKey, s)
    }
    fn with_delim(mut self, delim: Option<char>) -> Self {
        self.delim = delim;
        self
    }
    fn starts_with(&self, prefix: impl AsRef<str>) -> bool {
        let prefix = prefix.as_ref();
        match self.kind {
            CompletionKind::Default | CompletionKind::Partial | CompletionKind::EnvValKey => {
                self.display.starts_with(prefix)
            }
            CompletionKind::Method | CompletionKind::HeaderKey => self
                .display
                .to_ascii_lowercase()
                .starts_with(&prefix.to_ascii_lowercase()),
        }
    }
}

impl From<SmartCompletion> for Pair {
    fn from(completion: SmartCompletion) -> Self {
        let replacement = match (completion.kind, completion.delim) {
            (CompletionKind::Default, None) => format!("{} ", completion.display),
            (CompletionKind::Default, Some(c)) => format!("{c}{}{c} ", completion.display),
            (CompletionKind::Partial, None) => completion.display.clone(),
            (CompletionKind::Partial, Some(c)) => format!("{c}{}", completion.display),
            (CompletionKind::HeaderKey, None) => format!("{}:", completion.display),
            (CompletionKind::HeaderKey, Some(c)) => format!("{c}{}: ", completion.display),
            (CompletionKind::Method, _) => format!("{} ", completion.display.to_ascii_uppercase()),
            (CompletionKind::EnvValKey, None) => format!("{}=", completion.display),
            (CompletionKind::EnvValKey, Some(c)) => format!("{c}{}=", completion.display),
        };
        Self {
            display: completion.display,
            replacement,
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::db::models::Variable;
    use crate::db::Db;
    use crate::repl::ReplConfig;
    use rustyline::history::History;

    async fn completer() -> CommandCompleter {
        let state = ReplState {
            db: Db::new_playground().await.expect("playground db"),
            conf: ReplConfig {
                data_dir: std::env::temp_dir(),
            },
            env: None,
        };
        CommandCompleter { state }
    }

    async fn add_var(c: &CommandCompleter, name: &str, env: &str, value: &str) {
        Variable::new(name, env, value, false, "user")
            .save(c.state.db.pool())
            .await
            .expect("save variable");
    }

    /// The replacements Tab would offer at the end of `line`.
    fn complete(c: &CommandCompleter, line: &str) -> Vec<String> {
        let history = History::new();
        let ctx = Context::new(&history);
        let (_, pairs) = c.complete(line, line.len(), &ctx).expect("complete");
        let mut out: Vec<_> = pairs.into_iter().map(|p| p.replacement).collect();
        out.sort();
        out
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn env_value_from_other_envs() {
        let c = completer().await;
        add_var(&c, "api_key", "dev", "abc").await;
        add_var(&c, "api_key", "stage", "xyz").await;
        assert_eq!(
            complete(&c, "c var api_key prod="),
            ["prod=abc ", "prod=xyz "]
        );
        assert_eq!(complete(&c, "c var api_key prod=x"), ["prod=xyz "]);
        assert_eq!(complete(&c, "c var api_key dev="), ["dev=xyz "]);
    }
}
