use super::Environment;
use chrono::{DateTime, Local};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sqlx::{Error, FromRow, SqlitePool};
use std::collections::{HashMap, HashSet};
use std::fmt::{self, Display, Formatter};
use std::sync::LazyLock;

#[derive(Debug, FromRow, PartialEq)]
pub(crate) struct DbVariable {
    pub id: i32,
    pub name: String,
    pub env: String,
    pub value: Option<String>,
    pub is_secret: bool,
    pub source: String,
    pub timestamp: DateTime<Local>,
    /// The secret's ID, when the query joins `secrets` for it.
    #[sqlx(default)]
    pub secret_id: Option<String>,
}

impl From<Variable> for DbVariable {
    fn from(var: Variable) -> Self {
        Self {
            id: var.id.unwrap_or(0),
            name: var.name,
            env: var.env.name,
            value: var.value,
            is_secret: var.is_secret,
            source: var.source,
            timestamp: var.timestamp,
            secret_id: var.secret_id,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct Variable {
    pub id: Option<i32>,
    pub name: String,
    pub env: Environment,
    pub value: Option<String>,
    pub is_secret: bool,
    pub source: String,
    pub timestamp: DateTime<Local>,
    /// The ID of a secret's value, where it was looked up.
    pub secret_id: Option<String>,
}

impl Variable {
    pub(crate) fn new<N, E, V, S>(name: N, env: E, value: V, is_secret: bool, source: S) -> Self
    where
        N: Into<String>,
        E: Into<Environment>,
        V: Into<String>,
        S: Into<String>,
    {
        Self {
            id: None,
            name: name.into(),
            env: env.into(),
            value: Some(value.into()),
            is_secret,
            source: source.into(),
            timestamp: Local::now(),
            secret_id: None,
        }
    }

    /// Insert or update the row. A secret's value gets an ID if it has
    /// none yet.
    pub(crate) async fn save(self, pool: &SqlitePool) -> Result<(), Error> {
        if let (true, Some(value)) = (self.is_secret, &self.value) {
            super::secret::register(pool, value).await?;
        }
        match self.id {
            Some(id) => self.update(id, pool).await?,
            None => self.create(pool).await?,
        };
        Ok(())
    }

    async fn create(self, pool: &SqlitePool) -> Result<(), Error> {
        sqlx::query(
            "INSERT INTO variables
                (name, env, value, is_secret, source, timestamp)
                VALUES (?, ?, ?, ?, ?, ?);",
        )
        .bind(self.name.as_str())
        .bind(self.env.as_ref())
        .bind(self.value.as_ref())
        .bind(self.is_secret)
        .bind(self.source.as_str())
        .bind(self.timestamp)
        .execute(pool)
        .await?;
        Ok(())
    }

    async fn update(self, id: i32, pool: &SqlitePool) -> Result<(), Error> {
        sqlx::query(
            "UPDATE variables SET
                (name, env, value, is_secret, source, timestamp) = (?, ?, ?, ?, ?, ?)
                WHERE id = ?;",
        )
        .bind(self.name.as_str())
        .bind(self.env.as_ref())
        .bind(self.value.as_ref())
        .bind(self.is_secret)
        .bind(self.source.as_str())
        .bind(self.timestamp)
        .bind(id)
        .execute(pool)
        .await?;
        Ok(())
    }
}

impl From<DbVariable> for Variable {
    fn from(var: DbVariable) -> Self {
        Self {
            id: Some(var.id),
            name: var.name,
            env: var.env.into(),
            value: var.value,
            is_secret: var.is_secret,
            source: var.source,
            timestamp: var.timestamp,
            secret_id: var.secret_id,
        }
    }
}

/// A {variable} in a VarString.
static VAR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{(\w[\w\d-]*)\}").expect("variable regex is valid"));

/// Whether `name` can be used as a {variable}: the whole of it is what
/// `VAR_RE` finds between the braces.
pub(crate) fn is_variable_name(name: &str) -> bool {
    let braced = format!("{{{name}}}");
    VAR_RE.find(&braced).is_some_and(|m| m.as_str() == braced)
}

/// A string that contains {variables}.
/// Variables may not be nested, and variable names begin with an alphanumeric character and
/// contains alphanumeric, and `-` characters.
#[derive(Debug, PartialEq, Eq, Clone, Serialize, Deserialize)]
pub(crate) struct VarString {
    /// Source string containing variables
    source: String,

    /// Set of variables found in source
    vars: HashSet<String>,
}

impl VarString {
    pub(crate) fn as_str(&self) -> &str {
        self.source.as_str()
    }

    /// The source with each {variable} replaced by its value in `values`.
    /// Variables without a value are left as they are.
    pub(crate) fn substitute(&self, values: &HashMap<String, String>) -> String {
        VAR_RE
            .replace_all(&self.source, |cap: &regex::Captures<'_>| {
                values
                    .get(&cap[1])
                    .cloned()
                    .unwrap_or_else(|| cap[0].to_string())
            })
            .into_owned()
    }

    pub(crate) fn variables(&self) -> HashSet<&str> {
        let mut vars = HashSet::new();
        for var in &self.vars {
            vars.insert(var.as_str());
        }
        vars
    }
}

impl<T> From<T> for VarString
where
    T: Into<String>,
{
    fn from(source: T) -> Self {
        let source = source.into();
        let mut vars = HashSet::new();
        for cap in VAR_RE.captures_iter(&source) {
            vars.insert(cap[1].to_string());
        }

        Self { source, vars }
    }
}

use std::convert::Infallible;
use std::str::FromStr;
impl FromStr for VarString {
    type Err = Infallible;
    fn from_str(s: &str) -> Result<Self, <Self as FromStr>::Err> {
        Ok(s.into())
    }
}

impl Display for VarString {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), fmt::Error> {
        write!(f, "{}", self.source)
    }
}

#[cfg(test)]
mod test {
    use super::{is_variable_name, VarString};

    #[test]
    fn var_string() {
        let test = |s: &str, expected: Vec<&str>| {
            let vs: VarString = s.into();
            assert_eq!(vs.source, s);
            assert_eq!(
                vs.vars.len(),
                expected.len(),
                "{}: parsed {:?}, expected {:?}",
                vs.source,
                vs.vars,
                expected
            );
            for var in expected {
                assert!(vs.vars.contains(var));
            }
        };
        test("foo{bar}{bar}", vec!["bar"]);
        test("foo{bar{baz}}", vec!["baz"]);
        test("foo{bar", vec![]);
        test("foo {} bar", vec![]);
        test("foo {-} bar", vec![]);
        test("foo {bar-3} baz", vec!["bar-3"]);
        test("{foo}{bar} {baz}", vec!["foo", "bar", "baz"]);
        test("{foo{bar}", vec!["bar"]);
        test("{9}", vec!["9"]);
        test("{foo_bar}{_bar}", vec!["foo_bar", "_bar"]);
    }

    #[test]
    fn variable_names() {
        for name in ["token", "host-name", "_x", "9", "a-1_b"] {
            assert!(is_variable_name(name), "{name}");
        }
        for name in ["", "my.token", "-x", "a b", "{x}", "x}"] {
            assert!(!is_variable_name(name), "{name}");
        }
    }

    #[test]
    fn substitute() {
        let values = [("id", "7"), ("host-name", "api")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let vs: VarString = "http://{host-name}/u/{id}?q={missing}".into();
        assert_eq!(vs.substitute(&values), "http://api/u/7?q={missing}");
    }
}
