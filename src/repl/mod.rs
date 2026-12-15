mod config;
mod line_reader;
mod parser;
mod state;

pub use config::ReplConfig;

use crate::cmd::{self, Cmd};
use crate::db::models::Environment;
use crate::db::{Db, DisplayTable};
use crate::error::{Error, ParseError, Result};
use colored::Colorize;
use line_reader::LineReader;
use parser::Command;
use state::ReplState;
use std::ops::Range;

/// Repl object for handling readline editing, a database,
/// and executing commands.
pub struct Repl {
    editor: LineReader,
    state: ReplState,
}

impl Repl {
    /// Create a new Repl struct with a Db and LineReader struct.
    pub async fn new(conf: ReplConfig) -> Result<Self> {
        // start with an in-memory database
        let state = ReplState {
            db: Db::new_playground().await?,
            conf,
            env: None,
        };

        Ok(Self {
            editor: LineReader::new()?,
            state,
        })
    }

    /// Read stdin into input using the LineReader.
    /// Returns None on EOF or error.
    pub fn get_input(&mut self, input: &mut String) -> Option<()> {
        // TODO: use a read-only reference to self.state
        self.editor.set_completer(self.state.clone());
        self.editor.read_line(input, self.state.prompt().as_ref())
    }

    /// Execute a command line. On a parse error, print a caret under the
    /// offending word of the line the user just typed.
    pub async fn execute(&mut self, input: &str) -> Result<()> {
        let indent = self.state.prompt_width();
        let result = self.run(input).await;
        if let Err(Error::Parse(ParseError {
            span: Some(span), ..
        })) = &result
        {
            eprintln!("{}", caret(indent, input, span));
        }
        result
    }

    async fn run(&mut self, input: &str) -> Result<()> {
        let cmd = Cmd::new(&self.state.db);
        match parser::parse_command(input)? {
            Command::CreateRequest(args) => cmd.create_request(args.try_into()?).await?,
            Command::CreateVariable(args) => cmd.create_variable(args.try_into()?).await?,
            Command::DeleteRequests(args) => cmd.delete_requests(args.into()).await?,
            Command::DeleteVariables(args) => {
                let deleted = cmd
                    .delete_variables(args.into(), self.state.env.as_ref())
                    .await;
                self.state.forget_missing_environment().await?;
                deleted?
            }
            Command::RunRequest(args) => {
                let values = self.state.variable_values().await?;
                let secrets = self.state.secret_values().await?;
                let mut first = true;
                cmd.run_request(args.into(), &values, |exchange| {
                    if !std::mem::take(&mut first) {
                        println!();
                    }
                    print_exchange(&exchange, &secrets);
                })
                .await?;
            }
            Command::PrintRequests(args) => {
                let existing_variables = self.state.variables().await?;
                let existing_variables = existing_variables.iter().map(|s| s.as_str()).collect();
                RowHighlighter::new(cmd.get_requests(args.into()).await?, |r| {
                    r.input_variables().is_subset(&existing_variables)
                })
                .print()
            }
            Command::PrintVariables(args) => cmd.get_variables(args.into()).await?.print(),
            Command::PrintEnvironments(args) => RowHighlighter::new(
                cmd.get_environments(args.into()).await?,
                |e| matches!(&self.state.env, Some(env) if &env.name == e),
            )
            .print_with_header(&["environment"]),
            Command::PrintWorkspaces(args) => {
                let workspaces = self
                    .state
                    .workspaces()?
                    .into_iter()
                    .filter(|w| cmd::matches_any(&args.filters, w))
                    .collect();
                RowHighlighter::new(workspaces, |w| self.state.db.name() == w)
                    .print_with_header(&["workspaces"])
            }
            Command::SetEnvironment(args) => {
                self.state
                    .set_environment(args.environment.map(Environment::from))
                    .await?
            }
            Command::SetWorkspace(args) => self.state.set_workspace(args.workspace).await?,
            Command::Help(None) => println!("{}", parser::help(None)),
            Command::Help(Some(kind)) => {
                println!("{}", parser::help(Some(&kind)));
                self.editor.set_line(String::from(
                    input.trim_end_matches("--help").trim_end_matches("-h"),
                ));
            }
        }
        Ok(())
    }
}

struct RowHighlighter<T: DisplayTable, F: Fn(&T) -> bool> {
    rows: Vec<T>,
    color: comfy_table::Color,
    column_index: usize,
    predicate: F,
}

impl<T: DisplayTable, F: Fn(&T) -> bool> DisplayTable for RowHighlighter<T, F> {
    const HEADER: &'static [&'static str] = T::HEADER;
    fn build(&self, table: &mut comfy_table::Table) {
        for (i, item) in self.rows.iter().enumerate() {
            item.build(table);
            if !(self.predicate)(item) {
                continue;
            }
            if let Some(row) = table.get_row_mut(i) {
                *row = row
                    .cell_iter()
                    .enumerate()
                    .map(|(i, cell)| {
                        let cell = cell.to_owned();
                        if i == self.column_index {
                            cell.fg(self.color)
                        } else {
                            cell
                        }
                    })
                    .fold(comfy_table::Row::new(), |mut row, cell| {
                        row.add_cell(cell);
                        row
                    });
            }
        }
    }
}

/// Print what was sent and the response, curl -v style. A JSON body is
/// pretty-printed. Every occurrence of a `secrets` value is masked.
fn print_exchange(x: &cmd::Exchange, secrets: &[String]) {
    let mask = |line: String| mask_secrets(line, secrets);
    let dim = |line: String| println!("{}", mask(line).bright_black());
    dim(format!("> {} {}", x.sent.method, x.sent.url));
    for (k, v) in &x.sent.headers {
        dim(format!("> {k}: {v}"));
    }
    println!();
    dim(format!("< {}", x.status));
    for (k, v) in &x.headers {
        dim(format!("< {k}: {v}"));
    }
    println!();
    let body = match serde_json::from_slice::<serde_json::Value>(&x.body) {
        Ok(json) => format!("{json:#}"),
        Err(_) => String::from_utf8_lossy(&x.body).into_owned(),
    };
    println!("{}", mask(body));
}

/// `text` with each of `secrets` replaced by `*****`, longest first so a
/// secret inside another is masked whole.
fn mask_secrets(mut text: String, secrets: &[String]) -> String {
    let mut secrets: Vec<_> = secrets.iter().filter(|s| !s.is_empty()).collect();
    secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for secret in secrets {
        text = text.replace(secret.as_str(), "*****");
    }
    text
}

/// A line of `^` under `span` of `input`, shifted right by `indent` columns.
fn caret(indent: usize, input: &str, span: &Range<usize>) -> String {
    let start = input.get(..span.start).map_or(0, |s| s.chars().count());
    let len = input.get(span.clone()).map_or(0, |s| s.chars().count());
    format!("{}{}", " ".repeat(indent + start), "^".repeat(len.max(1)))
}

impl<T: DisplayTable, F: Fn(&T) -> bool> RowHighlighter<T, F> {
    fn new(rows: Vec<T>, predicate: F) -> Self {
        let column_index = T::HEADER.iter().position(|&s| s == "name").unwrap_or(0);
        Self {
            rows,
            column_index,
            color: comfy_table::Color::Green,
            predicate,
        }
    }
}

#[cfg(test)]
mod test {
    use super::{caret, mask_secrets};

    #[test]
    fn masks_secrets() {
        let secrets = ["abc".to_string(), "abcdef".to_string(), String::new()];
        assert_eq!(
            mask_secrets("> x-token: abcdef, abc".into(), &secrets),
            "> x-token: *****, *****"
        );
        assert_eq!(mask_secrets("nothing".into(), &secrets), "nothing");
    }

    #[test]
    fn caret_under_span() {
        assert_eq!(caret(4, "c r foo --x", &(8..11)), "            ^^^");
        assert_eq!(caret(0, "c r", &(3..3)), "   ^");
        assert_eq!(caret(0, "é --x", &(3..6)), "  ^^^");
    }
}
