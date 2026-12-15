use super::ReplConfig;
use crate::db::models::Environment;
use crate::db::Db;
use crate::error::Result;
use colored::Colorize;
use std::collections::{HashMap, HashSet};

/// Session state shared by command execution and tab completion: the
/// current workspace database and environment.
#[derive(Clone)]
pub(super) struct ReplState {
    pub(super) db: Db,
    pub(super) conf: ReplConfig,
    pub(super) env: Option<Environment>,
}

impl ReplState {
    pub(super) fn prompt(&self) -> String {
        let db = self.db.name().yellow();
        match &self.env {
            Some(env) => format!("[{}][{}] > ", db, env.name.cyan().bold()),
            None => format!("[{}] > ", db),
        }
    }

    /// Width of the prompt on screen, without color codes.
    pub(super) fn prompt_width(&self) -> usize {
        let mut width = 0;
        let prompt = self.prompt();
        let mut chars = prompt.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                chars.by_ref().find(|c| c.is_ascii_alphabetic());
            } else {
                width += 1;
            }
        }
        width
    }

    pub(super) async fn set_workspace(&mut self, workspace: Option<String>) -> Result<()> {
        let workspace = workspace.unwrap_or_else(|| String::from("playground"));
        if self.db.name() == workspace {
            return Ok(());
        }
        self.db = match workspace.as_ref() {
            "playground" => Db::new_playground().await?,
            workspace => {
                let path = self.conf.data_dir.join(workspace).with_extension("db");
                Db::new(path.to_string_lossy()).await?
            }
        };
        Ok(())
    }

    pub(super) async fn set_environment(&mut self, env: Option<Environment>) -> Result<()> {
        let Some(cand) = env.as_ref() else {
            self.env = None;
            return Ok(());
        };
        let _: bool = sqlx::query_scalar("SELECT 1 FROM variables WHERE env = ? LIMIT 1")
            .bind(cand.as_ref())
            .fetch_one(self.db.pool())
            .await?;
        self.env = env;
        Ok(())
    }

    pub(super) async fn variables(&self) -> Result<HashSet<String>> {
        Ok(match &self.env {
            None => HashSet::new(),
            Some(env) => {
                let vars: Vec<String> =
                    sqlx::query_scalar("SELECT DISTINCT name FROM variables WHERE env = ?")
                        .bind(&env.name)
                        .fetch_all(self.db.pool())
                        .await?;
                vars.into_iter().collect()
            }
        })
    }

    /// Values of the variables in the current environment, by name. The
    /// newest wins when a name has several. Empty with no environment.
    pub(super) async fn variable_values(&self) -> Result<HashMap<String, String>> {
        let Some(env) = &self.env else {
            return Ok(HashMap::new());
        };
        let rows: Vec<(String, Option<String>)> =
            sqlx::query_as("SELECT name, value FROM variables WHERE env = ? ORDER BY id")
                .bind(&env.name)
                .fetch_all(self.db.pool())
                .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(name, value)| Some((name, value?)))
            .collect())
    }

    /// Values of the secret variables in the current environment, to keep
    /// off the screen. Empty with no environment.
    pub(super) async fn secret_values(&self) -> Result<Vec<String>> {
        let Some(env) = &self.env else {
            return Ok(Vec::new());
        };
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT value FROM variables
                WHERE env = ? AND is_secret AND value IS NOT NULL AND value != ''",
        )
        .bind(&env.name)
        .fetch_all(self.db.pool())
        .await?)
    }

    pub(super) fn workspaces(&self) -> Result<Vec<String>> {
        Ok(self
            .conf
            .dbs()?
            .into_iter()
            .map(|db| Db::name_of(&db.to_string_lossy()).to_owned())
            .collect())
    }
}
