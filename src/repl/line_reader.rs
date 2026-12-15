use rustyline::completion::{Completer, Pair};
use rustyline::highlight::{CmdKind, Highlighter};
use rustyline::history::DefaultHistory;
use rustyline::{
    error::ReadlineError, CompletionType, Config, Context, EditMode, Editor, ExternalPrinter,
    Helper, Hinter, Result as ReadlineResult, Validator,
};

use super::state::ReplState;
use crate::db;
use crate::db::models::secret;
use crate::error::Result;
use crate::repl::parser::{self, ArgKey, CommandKind, Expect, Matches, OptKey};
use std::borrow::Cow;
use std::collections::HashSet;
use std::fs;
use std::iter;
use std::sync::{Arc, Mutex};
use tokio::runtime::Handle;

/// Prints above the prompt and redraws it, so it's safe to use while a
/// line is being edited.
type Printer = Arc<Mutex<dyn ExternalPrinter + Send>>;

pub(super) struct LineReader {
    reader: Editor<CommandCompleter, DefaultHistory>,
    line: Option<String>,
    printer: Printer,
}

impl LineReader {
    pub(super) fn new() -> Result<Self> {
        let config = Config::builder()
            .completion_type(CompletionType::List)
            .edit_mode(EditMode::Vi)
            .build();
        let mut reader = Editor::with_config(config)?;
        let printer: Printer = match reader.create_external_printer() {
            Ok(printer) => Arc::new(Mutex::new(printer)),
            Err(_) => Arc::new(Mutex::new(StderrPrinter)),
        };
        Ok(Self {
            reader,
            line: None,
            printer,
        })
    }

    pub(super) fn set_completer(&mut self, state: ReplState) {
        self.reader.set_helper(Some(CommandCompleter {
            state,
            printer: Arc::clone(&self.printer),
        }));
    }

    pub(super) fn read_line(&mut self, input: &mut String, prompt: &str) -> Option<()> {
        input.clear();
        let readline = match self.line.take() {
            Some(line) => self.reader.readline_with_initial(prompt, (&line, "")),
            None => self.reader.readline(prompt),
        };
        match readline {
            Ok(line) => {
                // Failing to remember a line isn't worth losing it over.
                let _ = self.reader.add_history_entry(line.as_str());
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

#[derive(Helper, Validator, Hinter)]
struct CommandCompleter {
    state: ReplState,
    /// Reports a failed smart completion as soon as Tab is pressed.
    printer: Printer,
}

impl Highlighter for CommandCompleter {
    /// Color the secret tags in the line being typed, those that are a
    /// secret's in this workspace.
    fn highlight<'l>(&self, line: &'l str, _pos: usize) -> Cow<'l, str> {
        if secret::find_tags(line).is_empty() {
            return Cow::Borrowed(line);
        }
        // Without the IDs, leave the line plain rather than guess.
        let ids: HashSet<String> = tokio::task::block_in_place(|| {
            Handle::current().block_on(
                sqlx::query_scalar("SELECT id FROM secrets").fetch_all(self.state.db.pool()),
            )
        })
        .map(|ids: Vec<String>| ids.into_iter().collect())
        .unwrap_or_default();
        color_tags(line, |id| ids.contains(id))
    }

    /// The tags in the list come from the workspace, so all are secrets'.
    fn highlight_candidate<'c>(
        &self,
        candidate: &'c str,
        _completion: CompletionType,
    ) -> Cow<'c, str> {
        color_tags(candidate, |_| true)
    }

    /// Redraw while typing if the line may hold a tag.
    fn highlight_char(&self, line: &str, _pos: usize, _kind: CmdKind) -> bool {
        line.contains('[')
    }
}

/// `text` with each tag `is_secret` says is a secret's on its color.
fn color_tags<'t>(text: &'t str, is_secret: impl Fn(&str) -> bool) -> Cow<'t, str> {
    let tags: Vec<_> = secret::find_tags(text)
        .into_iter()
        .filter(|tag| is_secret(&text[tag.start + 1..tag.end - 1]))
        .collect();
    if tags.is_empty() {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + tags.len() * 24);
    let mut last = 0;
    for tag in tags {
        out.push_str(&text[last..tag.start]);
        out.push_str(&secret::colored_tag(&text[tag.start + 1..tag.end - 1]));
        last = tag.end;
    }
    out.push_str(&text[last..]);
    Cow::Owned(out)
}

/// For a terminal rustyline can't make an external printer for. Output may
/// land on the prompt, but the error is still seen.
struct StderrPrinter;

impl ExternalPrinter for StderrPrinter {
    fn print(&mut self, msg: String) -> ReadlineResult<()> {
        eprintln!("{msg}");
        Ok(())
    }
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
                .unwrap_or_else(|err| {
                    if let Ok(mut printer) = self.printer.lock() {
                        // Nowhere left to report a failure to report.
                        let _ = printer.print(format!("[!] tab completion failed: {err}"));
                    }
                    vec![]
                });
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
            CommandKind::DeleteRequests => self.delete_requests(prefix, matches).await,
            CommandKind::DeleteVariables => self.delete_variables(prefix, matches).await,
            CommandKind::RunRequest => self.run_request(cursor).await,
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
                // Existing requests' origins to keep typing after, and
                // their whole URLs.
                let urls: HashSet<String> =
                    sqlx::query_scalar::<_, String>("SELECT DISTINCT url FROM requests")
                        .fetch_all(self.state.db.pool())
                        .await?
                        .into_iter()
                        .collect();
                let origins: HashSet<String> = urls
                    .iter()
                    .filter_map(|url| origin(url))
                    .filter(|o| !urls.contains(o))
                    .collect();
                Ok(origins
                    .iter()
                    .map(SmartCompletion::partial)
                    .chain(urls.iter().map(SmartCompletion::default))
                    .collect())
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
            Expect::OptValue(OptKey::Data) => {
                Ok(prefix.strip_prefix('@').map(body_files).unwrap_or_default())
            }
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
                        // prefix filter both see the whole word. A secret
                        // is offered as its tag, never as its text.
                        Ok(sqlx::query_scalar::<_, String>(
                            "SELECT DISTINCT CASE WHEN v.is_secret
                                    THEN '[' || s.id || ']' ELSE v.value END
                                FROM variables v
                                LEFT JOIN secrets s ON v.is_secret AND s.value = v.value
                                WHERE v.name = ?1 AND v.env != ?2 AND v.value IS NOT NULL
                                    AND (NOT v.is_secret OR s.id IS NOT NULL)",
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

    async fn delete_requests(
        &self,
        prefix: &str,
        matches: Matches,
    ) -> Result<Vec<SmartCompletion>> {
        let existing_names = typed_names(&matches, prefix);
        Ok(sqlx::query_scalar::<_, String>("SELECT name FROM requests")
            .fetch_all(self.state.db.pool())
            .await?
            .into_iter()
            .filter(|s| !existing_names.contains(s))
            .map(SmartCompletion::default)
            .collect())
    }

    async fn run_request(&self, cursor: Expect) -> Result<Vec<SmartCompletion>> {
        match cursor {
            Expect::Arg(ArgKey::Name) => {
                Ok(sqlx::query_scalar::<_, String>("SELECT name FROM requests")
                    .fetch_all(self.state.db.pool())
                    .await?
                    .into_iter()
                    .map(SmartCompletion::default)
                    .collect())
            }
            _ => Ok(vec![]),
        }
    }

    async fn delete_variables(
        &self,
        prefix: &str,
        matches: Matches,
    ) -> Result<Vec<SmartCompletion>> {
        let existing_names = typed_names(&matches, prefix);
        // Only what delete variables would find: the current environment's.
        let env = self.state.env.as_ref().map(|e| e.name.as_str());
        // A number is an ID: offer IDs, noting which variable each one is.
        if !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_digit()) {
            return Ok(sqlx::query_as::<_, (i64, String, String)>(
                "SELECT id, name, env FROM variables WHERE ?1 IS NULL OR env = ?1 ORDER BY id",
            )
            .bind(env)
            .fetch_all(self.state.db.pool())
            .await?
            .into_iter()
            .filter(|(id, ..)| !existing_names.contains(&id.to_string()))
            .map(|(id, name, env)| {
                SmartCompletion::default(id.to_string()).with_note(format!("{name} ({env})"))
            })
            .collect());
        }
        Ok(sqlx::query_scalar::<_, String>(
            "SELECT DISTINCT name FROM variables WHERE ?1 IS NULL OR env = ?1",
        )
        .bind(env)
        .fetch_all(self.state.db.pool())
        .await?
        .into_iter()
        .filter(|s| !existing_names.contains(s))
        .map(SmartCompletion::default)
        .collect())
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
    /// Shown next to the candidate in the list, never inserted.
    note: Option<String>,
}

/// Names already given before the word being typed, which is in `matches`
/// too when it's non-empty.
fn typed_names(matches: &Matches, prefix: &str) -> HashSet<String> {
    let mut names = matches.arg_values(ArgKey::Name);
    if !prefix.is_empty() {
        names.pop();
    }
    names.into_iter().collect()
}

/// Files for `-d @<path>`, with the `@` kept. Directories are partial so
/// Tab keeps descending, and dotfiles show only once a `.` is typed. A
/// name with whitespace is quoted.
fn body_files(typed: &str) -> Vec<SmartCompletion> {
    let (dir, name) = typed.split_at(typed.rfind('/').map_or(0, |i| i + 1));
    let Ok(entries) = fs::read_dir(if dir.is_empty() { "." } else { dir }) else {
        return vec![];
    };
    let mut files: Vec<_> = entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let file = entry.file_name().into_string().ok()?;
            if file.starts_with('.') && !name.starts_with('.') {
                return None;
            }
            let path = format!("@{dir}{file}");
            // Follows symlinks, so a link to a directory descends too.
            let cand = match fs::metadata(entry.path()) {
                Ok(meta) if meta.is_dir() => SmartCompletion::partial(path + "/"),
                _ => SmartCompletion::default(path),
            };
            let quote = file.contains(char::is_whitespace).then_some('\'');
            Some(cand.with_delim(quote))
        })
        .collect();
    files.sort_by(|a, b| a.display.cmp(&b.display));
    files
}

/// `scheme://host/` of `url`, if it has a scheme.
fn origin(url: &str) -> Option<String> {
    let host = url.find("://")? + 3;
    let end = url[host..].find('/').map_or(url.len(), |i| host + i);
    Some(format!("{}/", &url[..end]))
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
            note: None,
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
    /// Quote with `delim`, keeping a quote the candidate already has.
    fn with_delim(mut self, delim: Option<char>) -> Self {
        self.delim = delim.or(self.delim);
        self
    }
    fn with_note(mut self, note: String) -> Self {
        self.note = Some(note);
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
        let display = match completion.note {
            Some(note) => format!("{}  {note}", completion.display),
            None => completion.display,
        };
        Self {
            display,
            replacement,
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::db::models::{Request, Variable};
    use crate::db::Db;
    use crate::repl::ReplConfig;

    /// Keeps what the completer printed.
    #[derive(Clone, Default)]
    struct Recorder(Arc<Mutex<Vec<String>>>);

    impl ExternalPrinter for Recorder {
        fn print(&mut self, msg: String) -> ReadlineResult<()> {
            self.0.lock().expect("lock").push(msg);
            Ok(())
        }
    }

    async fn completer() -> (CommandCompleter, Recorder) {
        let state = ReplState {
            db: Db::new_isolated().await,
            conf: ReplConfig {
                data_dir: std::env::temp_dir(),
            },
            env: None,
        };
        let printed = Recorder::default();
        let c = CommandCompleter {
            state,
            printer: Arc::new(Mutex::new(printed.clone())),
        };
        (c, printed)
    }

    async fn add_var(c: &CommandCompleter, name: &str, env: &str, value: &str) {
        Variable::new(name, env, value, false, "user")
            .save(c.state.db.pool())
            .await
            .expect("save variable");
    }

    /// The replacements Tab would offer at the end of `line`.
    fn complete(c: &CommandCompleter, line: &str) -> Vec<String> {
        let history = DefaultHistory::new();
        let ctx = Context::new(&history);
        let (_, pairs) = c.complete(line, line.len(), &ctx).expect("complete");
        let mut out: Vec<_> = pairs.into_iter().map(|p| p.replacement).collect();
        out.sort();
        out
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn env_value_from_other_envs() {
        let (c, _) = completer().await;
        add_var(&c, "api_key", "dev", "abc").await;
        add_var(&c, "api_key", "stage", "xyz").await;
        assert_eq!(
            complete(&c, "c var api_key prod="),
            ["prod=abc ", "prod=xyz "]
        );
        assert_eq!(complete(&c, "c var api_key prod=x"), ["prod=xyz "]);
        assert_eq!(complete(&c, "c var api_key dev="), ["dev=xyz "]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn secret_values_complete_as_tags() {
        let (c, _) = completer().await;
        add_var(&c, "token", "dev", "plain").await;
        for env in ["stage", "qa"] {
            Variable::new("token", env, "hunter2", true, "user")
                .save(c.state.db.pool())
                .await
                .expect("save variable");
        }
        let id = secret::register(c.state.db.pool(), "hunter2")
            .await
            .expect("secret id");
        // One tag for the same secret in two environments.
        let mut want = vec![format!("prod=[{id}] "), String::from("prod=plain ")];
        want.sort();
        assert_eq!(complete(&c, "c var token prod="), want);

        // Color is off without a terminal, so compare with the same call.
        let line = format!("c var key prod=[{id}] [abcdeg] x");
        let colored = format!("c var key prod={} [abcdeg] x", secret::colored_tag(&id));
        assert_eq!(c.highlight(&line, 0), colored);
        assert_eq!(c.highlight("prod=plain", 0), "prod=plain");
    }

    #[test]
    fn only_known_tags_are_colored() {
        let line = "[aaaaaa] [bbbbbb]";
        let got = color_tags(line, |id| id == "bbbbbb");
        assert_eq!(got, format!("[aaaaaa] {}", secret::colored_tag("bbbbbb")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn body_files_after_at() {
        let (c, _) = completer().await;
        let dir = std::env::temp_dir().join(format!("repost-files-{}", std::process::id()));
        fs::create_dir_all(dir.join("sub")).expect("make dirs");
        for file in ["a.json", "a b.txt", ".hidden", "sub/x"] {
            fs::write(dir.join(file), "").expect("write file");
        }
        let d = dir.display();
        let got = |line: &str| complete(&c, &line.replace("DIR", &d.to_string()));
        let want = |cands: &[&str]| -> Vec<String> {
            cands
                .iter()
                .map(|s| s.replace("DIR", &d.to_string()))
                .collect()
        };

        let all = got("c req -d @DIR/");
        let some = got("c req -d @DIR/a.");
        let dots = got("c req -d @DIR/.");
        let eq = got("c req --data=@DIR/s");
        let quoted = got("c req -d '@DIR/a ");
        let plain = got("c req -d foo");
        fs::remove_dir_all(&dir).expect("remove dir");

        assert_eq!(all, want(&["'@DIR/a b.txt' ", "@DIR/a.json ", "@DIR/sub/"]));
        assert_eq!(some, want(&["@DIR/a.json "]));
        assert_eq!(dots, want(&["@DIR/.hidden "]));
        assert_eq!(eq, want(&["@DIR/sub/"]));
        assert_eq!(quoted, want(&["'@DIR/a b.txt' "]));
        assert!(plain.is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn url_from_existing_requests() {
        let (c, _) = completer().await;
        for (name, url) in [
            ("get-user", "http://localhost:8080/user/{id}"),
            ("get-team", "http://localhost:8080/team"),
            ("get-root", "https://api.example.com"),
        ] {
            Request::new(name, "GET", url)
                .save(c.state.db.pool())
                .await
                .expect("save request");
        }
        assert_eq!(
            complete(&c, "c req foo http://"),
            [
                "http://localhost:8080/",
                "http://localhost:8080/team ",
                "http://localhost:8080/user/{id} ",
            ]
        );
        assert_eq!(
            complete(&c, "c req foo https"),
            ["https://api.example.com ", "https://api.example.com/"]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn variable_ids_when_typing_a_number() {
        let (c, _) = completer().await;
        add_var(&c, "token", "dev", "a").await;
        add_var(&c, "token", "prod", "b").await;
        assert_eq!(complete(&c, "rm v "), ["token "]);
        assert_eq!(complete(&c, "rm v 1 "), ["token "]);
        assert_eq!(complete(&c, "rm v 1 2"), ["2 "]);
        let history = DefaultHistory::new();
        let (_, pairs) = c
            .complete("rm v 1", 6, &Context::new(&history))
            .expect("complete");
        assert_eq!(pairs[0].display, "1  token (dev)");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn delete_variables_in_the_environment() {
        let (mut c, _) = completer().await;
        add_var(&c, "token", "dev", "a").await;
        add_var(&c, "id", "prod", "b").await;
        c.state.env = Some("prod".into());
        assert_eq!(complete(&c, "rm v "), ["id "]);
        assert_eq!(complete(&c, "rm v 1"), Vec::<String>::new());
        assert_eq!(complete(&c, "rm v 2"), ["2 "]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn failures_are_printed_at_tab() {
        let (c, printed) = completer().await;
        complete(&c, "rm req ");
        assert!(printed.0.lock().expect("lock").is_empty());
        c.state.db.pool().close().await;
        assert!(complete(&c, "rm req ").is_empty());
        let printed = printed.0.lock().expect("lock");
        assert_eq!(printed.len(), 1);
        assert!(
            printed[0].starts_with("[!] tab completion failed: "),
            "{printed:?}"
        );
    }
}
