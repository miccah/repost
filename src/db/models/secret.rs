//! Secret values and their IDs. Every distinct secret value in a
//! workspace has a random 6-hex ID, shown as `[f38ec0]` on the ID's own
//! color wherever the value would be.

use sqlx::SqlitePool;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::time::{SystemTime, UNIX_EPOCH};

/// The ID of secret `value`, registering it with a new random ID if it
/// has none yet.
pub(crate) async fn register(pool: &SqlitePool, value: &str) -> Result<String, sqlx::Error> {
    loop {
        if let Some(id) = id_of(pool, value).await? {
            return Ok(id);
        }
        // A taken ID is ignored, and the next turn tries another.
        sqlx::query("INSERT OR IGNORE INTO secrets (id, value) VALUES (?, ?)")
            .bind(random_id())
            .bind(value)
            .execute(pool)
            .await?;
    }
}

async fn id_of(pool: &SqlitePool, value: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM secrets WHERE value = ?")
        .bind(value)
        .fetch_optional(pool)
        .await
}

/// The value of secret `id`, if the workspace has one.
pub(crate) async fn value_of(pool: &SqlitePool, id: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT value FROM secrets WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
}

/// Give every secret variable's value an ID, as for a workspace made
/// before secrets had them.
pub(crate) async fn register_all(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    let values: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT value FROM variables WHERE is_secret AND value IS NOT NULL
            AND value NOT IN (SELECT value FROM secrets)",
    )
    .fetch_all(pool)
    .await?;
    for value in values {
        register(pool, &value).await?;
    }
    Ok(())
}

/// Forget secrets no variable has anymore, so deleting a variable
/// deletes its value from the workspace.
pub(crate) async fn prune(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DELETE FROM secrets WHERE value NOT IN
            (SELECT value FROM variables WHERE is_secret AND value IS NOT NULL)",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// 6 random hex digits. Random rather than derived from the value, so
/// the ID says nothing about the secret.
fn random_id() -> String {
    let mut hasher = RandomState::new().build_hasher();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    hasher.write_u128(now.as_nanos());
    format!("{:06x}", hasher.finish() & 0xff_ffff)
}

/// `[id]`, as it's typed and printed.
pub(crate) fn tag(id: &str) -> String {
    format!("[{id}]")
}

/// The ID in `text` if all of it is a tag: `[` 6 lowercase hex `]`.
pub(crate) fn parse_tag(text: &str) -> Option<&str> {
    let id = text.strip_prefix('[')?.strip_suffix(']')?;
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    (id.len() == 6 && id.bytes().all(hex)).then_some(id)
}

/// Every tag in `text`, by byte range.
pub(crate) fn find_tags(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut tags = Vec::new();
    for (start, _) in text.match_indices('[') {
        if let Some(word) = text.get(start..start + 8) {
            if parse_tag(word).is_some() {
                tags.push(start..start + 8);
            }
        }
    }
    tags
}

/// The ID as a color.
pub(crate) fn rgb(id: &str) -> (u8, u8, u8) {
    let n = u32::from_str_radix(id, 16).unwrap_or(0);
    ((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

/// Whether black text reads better than white on `rgb`.
pub(crate) fn dark_text((r, g, b): (u8, u8, u8)) -> bool {
    // Relative luminance, roughly, in 0..=255.
    let y = (299 * r as u32 + 587 * g as u32 + 114 * b as u32) / 1000;
    y > 140
}

/// Whether the terminal says it shows 24-bit color.
pub(crate) fn truecolor() -> bool {
    std::env::var("COLORTERM").is_ok_and(|c| c == "truecolor" || c == "24bit")
}

/// The nearest of the 256 terminal colors to `rgb`.
pub(crate) fn ansi256((r, g, b): (u8, u8, u8)) -> u8 {
    let level = |c: u8| ((c as u16 * 5 + 127) / 255) as u8;
    16 + 36 * level(r) + 6 * level(g) + level(b)
}

/// `[id]` on the ID's color, with black or white text, when the output
/// is colored at all.
pub(crate) fn colored_tag(id: &str) -> String {
    let tag = tag(id);
    if !colored::control::SHOULD_COLORIZE.should_colorize() {
        return tag;
    }
    let rgb = rgb(id);
    let fg = if dark_text(rgb) { 30 } else { 97 };
    let (r, g, b) = rgb;
    let bg = if truecolor() {
        format!("48;2;{r};{g};{b}")
    } else {
        format!("48;5;{}", ansi256(rgb))
    };
    format!("\x1b[{fg};{bg}m{tag}\x1b[0m")
}

/// A table cell for secret `id`, colored the same way.
pub(crate) fn tag_cell(id: &str) -> comfy_table::Cell {
    use comfy_table::Color;
    let rgb = rgb(id);
    let (r, g, b) = rgb;
    let bg = if truecolor() {
        Color::Rgb { r, g, b }
    } else {
        Color::AnsiValue(ansi256(rgb))
    };
    let fg = if dark_text(rgb) {
        Color::Black
    } else {
        Color::White
    };
    comfy_table::Cell::new(tag(id)).bg(bg).fg(fg)
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::db::models::Variable;
    use crate::db::Db;

    #[test]
    fn tags() {
        assert_eq!(tag("f38ec0"), "[f38ec0]");
        assert_eq!(parse_tag("[f38ec0]"), Some("f38ec0"));
        for text in [
            "f38ec0",
            "[f38ec]",
            "[F38EC0]",
            "[f38ec0",
            "[f38ec0] ",
            "[g38ec0]",
        ] {
            assert_eq!(parse_tag(text), None, "{text}");
        }
        assert_eq!(find_tags("a [f38ec0] [x] [000000]"), [2..10, 15..23]);
        assert_eq!(find_tags("é[000000"), []);
    }

    #[test]
    fn colors() {
        assert_eq!(rgb("f38ec0"), (0xf3, 0x8e, 0xc0));
        assert!(dark_text(rgb("f3e8c0")));
        assert!(!dark_text(rgb("0a0f12")));
        assert_eq!(ansi256((0, 0, 0)), 16);
        assert_eq!(ansi256((255, 255, 255)), 231);
    }

    #[test]
    fn random_ids_are_tags() {
        for _ in 0..100 {
            let id = random_id();
            assert!(parse_tag(&tag(&id)).is_some(), "{id}");
        }
    }

    #[tokio::test]
    async fn one_id_per_value_until_unused() {
        let db = Db::new_isolated().await;
        let pool = db.pool();
        for env in ["dev", "prod"] {
            Variable::new("token", env, "hunter2", true, "user")
                .save(pool)
                .await
                .expect("save");
        }
        let id = register(pool, "hunter2").await.expect("register");
        assert_eq!(register(pool, "hunter2").await.expect("again"), id);
        assert_eq!(
            value_of(pool, &id).await.expect("value").as_deref(),
            Some("hunter2")
        );

        sqlx::query("DELETE FROM variables WHERE env = 'dev'")
            .execute(pool)
            .await
            .expect("delete");
        prune(pool).await.expect("prune");
        assert!(
            value_of(pool, &id).await.expect("value").is_some(),
            "prod has it"
        );

        sqlx::query("DELETE FROM variables")
            .execute(pool)
            .await
            .expect("delete");
        prune(pool).await.expect("prune");
        assert_eq!(value_of(pool, &id).await.expect("value"), None);
    }

    #[tokio::test]
    async fn register_all_covers_old_workspaces() {
        let db = Db::new_isolated().await;
        let pool = db.pool();
        Variable::new("token", "dev", "hunter2", true, "user")
            .save(pool)
            .await
            .expect("save");
        sqlx::query("DELETE FROM secrets")
            .execute(pool)
            .await
            .expect("forget");
        register_all(pool).await.expect("register all");
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM secrets")
            .fetch_all(pool)
            .await
            .expect("ids");
        assert_eq!(ids.len(), 1);
    }
}
