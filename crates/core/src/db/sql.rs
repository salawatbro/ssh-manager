//! Conversions between SQL values and the model's types, and the errors that
//! come out of them.

use anyhow::anyhow;
use rusqlite::types::{Assign, FromSql, FromSqlResult, ToSql, Type, ValueRef};
use rusqlite::{ErrorCode, Row};

use crate::model::{Color, GroupId, Icon, ServerId, SetId, TunnelId};

/// Ids are stored as plain integers.
macro_rules! sql_id {
    ($name:ident) => {
        impl ToSql for $name {
            fn to_sql(&self, a: Assign) -> rusqlite::Result<()> {
                a.assign_int(self.0)
            }
        }

        impl FromSql for $name {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                i64::column_result(value).map($name)
            }
        }
    };
}

sql_id!(ServerId);
sql_id!(TunnelId);
sql_id!(GroupId);
sql_id!(SetId);

/// A stored value the model does not accept.
pub(super) fn bad_value(col: usize, what: &str, value: String) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        col,
        Type::Text,
        format!("unknown {what} {value:?}").into(),
    )
}

/// A port column (the schema keeps it in range; this keeps it a `u16`).
pub(super) fn port(r: &Row, col: usize) -> rusqlite::Result<u16> {
    let v: i64 = r.get(col)?;
    u16::try_from(v).map_err(|_| bad_value(col, "port", v.to_string()))
}

/// Turns a name clash into a sentence; other errors pass through.
pub(super) fn friendly(e: rusqlite::Error, what: &str, name: &str) -> anyhow::Error {
    if let rusqlite::Error::SqliteFailure(f, Some(msg)) = &e
        && f.code == ErrorCode::ConstraintViolation
        && msg.contains("UNIQUE")
        && msg.contains(".name")
    {
        return anyhow!("A {what} named {name:?} already exists.");
    }
    e.into()
}

/// An icon column; a name this build does not know reads as `default`.
pub(super) fn icon(r: &Row, col: usize, default: Icon) -> rusqlite::Result<Icon> {
    let v: String = r.get(col)?;
    Ok(Icon::parse(&v).unwrap_or(default))
}

/// A colour column; a name this build does not know reads as `default`.
pub(super) fn color(r: &Row, col: usize, default: Color) -> rusqlite::Result<Color> {
    let v: String = r.get(col)?;
    Ok(Color::parse(&v).unwrap_or(default))
}
