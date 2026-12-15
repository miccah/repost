use super::ReplConfig;
use crate::db::models::Environment;
use crate::db::Db;
use crate::error::{Error, Result};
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
        self.forget_missing_environment().await
    }

    /// Unset the environment if no variable has it anymore, as after
    /// deleting its last one or switching to a workspace without it.
    pub(super) async fn forget_missing_environment(&mut self) -> Result<()> {
        if let Some(env) = &self.env {
            if !self.has_environment(env).await? {
                self.env = None;
            }
        }
        Ok(())
    }

    pub(super) async fn set_environment(&mut self, env: Option<Environment>) -> Result<()> {
        let Some(cand) = env.as_ref() else {
            self.env = None;
            return Ok(());
        };
        if !self.has_environment(cand).await? {
            return Err(Error::EnvironmentNotFound(cand.name.clone()));
        }
        self.env = env;
        Ok(())
    }

    /// Whether some variable in the workspace has `env`, which is what
    /// makes an environment exist.
    async fn has_environment(&self, env: &Environment) -> Result<bool> {
        let found: Option<bool> =
            sqlx::query_scalar("SELECT 1 FROM variables WHERE env = ? LIMIT 1")
                .bind(env.as_ref())
                .fetch_optional(self.db.pool())
                .await?;
        Ok(found.is_some())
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

    /// Every value of each variable in the current environment, oldest
    /// first. Empty with no environment.
    pub(super) async fn variable_values(&self) -> Result<HashMap<String, Vec<String>>> {
        let Some(env) = &self.env else {
            return Ok(HashMap::new());
        };
        let rows: Vec<(String, Option<String>)> =
            sqlx::query_as("SELECT name, value FROM variables WHERE env = ? ORDER BY id")
                .bind(&env.name)
                .fetch_all(self.db.pool())
                .await?;
        let mut values: HashMap<String, Vec<String>> = HashMap::new();
        for (name, value) in rows {
            if let Some(value) = value {
                values.entry(name).or_default().push(value);
            }
        }
        Ok(values)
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

#[cfg(test)]
mod test {
    use super::*;
    use crate::db::models::Variable;

    async fn state() -> ReplState {
        ReplState {
            db: Db::new_isolated().await,
            conf: ReplConfig {
                data_dir: std::env::temp_dir(),
            },
            env: None,
        }
    }

    #[tokio::test]
    async fn set_environment_needs_a_variable() {
        let mut state = state().await;
        Variable::new("token", "dev", "abc", false, "user")
            .save(state.db.pool())
            .await
            .expect("save variable");

        let err = state.set_environment(Some("nope".into())).await;
        assert!(matches!(err, Err(Error::EnvironmentNotFound(e)) if e == "nope"));
        assert_eq!(state.env, None);

        state
            .set_environment(Some("dev".into()))
            .await
            .expect("set dev");
        assert_eq!(state.env, Some("dev".into()));
        let err = state.set_environment(Some("nope".into())).await;
        assert!(err.is_err());
        assert_eq!(state.env, Some("dev".into()), "unchanged on error");
    }

    #[tokio::test]
    async fn environment_goes_with_its_last_variable() {
        let mut state = state().await;
        for env in ["dev", "prod"] {
            Variable::new("token", env, "abc", false, "user")
                .save(state.db.pool())
                .await
                .expect("save variable");
        }
        state.env = Some("dev".into());
        state.forget_missing_environment().await.expect("check");
        assert_eq!(state.env, Some("dev".into()));

        sqlx::query("DELETE FROM variables WHERE env = 'dev'")
            .execute(state.db.pool())
            .await
            .expect("delete");
        state.forget_missing_environment().await.expect("check");
        assert_eq!(state.env, None);
    }

    #[tokio::test]
    async fn environment_goes_with_the_workspace() {
        let dir = std::env::temp_dir().join(format!("repost-ws-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("make dir");
        let mut state = state().await;
        state.conf.data_dir = dir.clone();
        Variable::new("token", "dev", "abc", false, "user")
            .save(state.db.pool())
            .await
            .expect("save variable");
        state.env = Some("dev".into());

        let switched = state.set_workspace(Some("empty".into())).await;
        std::fs::remove_dir_all(&dir).expect("remove dir");
        switched.expect("set workspace");
        assert_eq!(state.env, None);
    }
}
