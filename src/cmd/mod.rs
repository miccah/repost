use crate::db::{
    self,
    models::{Request, Variable},
    Db,
};
use crate::error::Result;
use reqwest::Method;

pub(crate) struct Cmd<'db> {
    db: &'db Db,
}

impl<'db> Cmd<'db> {
    pub(crate) fn new(db: &'db Db) -> Self {
        Self { db }
    }

    pub(crate) async fn create_request(&self, args: CreateRequestArgs) -> Result<()> {
        let req = Request::new(args.name, args.method, args.url).headers(args.headers);
        let req = match args.body {
            Some(body) => req.body(body),
            None => req,
        };

        req.save(self.db.pool()).await?;
        Ok(())
    }

    pub(crate) async fn create_variable(&self, args: CreateVariableArgs) -> Result<()> {
        for (env, val) in args.env_vals {
            let var = Variable::new(&args.name, env, val, args.is_secret, &args.source);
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

    pub(crate) async fn delete_variables(&self, args: DeleteVariablesArgs) -> Result<()> {
        // TODO: display deleted variables
        for name_or_id in args.name_or_ids.iter() {
            let vars: Vec<i32> =
                sqlx::query_scalar("SELECT id FROM variables WHERE name = ?1 OR id = ?1")
                    .bind(name_or_id)
                    .fetch_all(self.db.pool())
                    .await
                    .unwrap_or_else(|_| Vec::new());
            if vars.is_empty() {
                eprintln!("[!] No variable with name or ID: '{}'", name_or_id);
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
            sqlx::query_as("SELECT * FROM variables")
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
    pub body: Option<String>,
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
}
