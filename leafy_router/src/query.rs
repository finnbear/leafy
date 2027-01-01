//! Queries from and to Rust types: by default, as `serde_urlencoded` does any
//! that serde can; others by their own [`ToQuery`] and [`FromQuery`].

use std::borrow::Cow;
use std::convert::Infallible;
use std::fmt;

use serde::de::DeserializeOwned;
use serde::Serialize;

/// A query that couldn't be made or parsed.
#[derive(Debug)]
pub enum HistoryError {
    QuerySer(serde_urlencoded::ser::Error),
    QueryDe(serde_urlencoded::de::Error),
}

pub type HistoryResult<T, E = HistoryError> = Result<T, E>;

impl fmt::Display for HistoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::QuerySer(_) => "failed to serialize query.",
            Self::QueryDe(_) => "failed to deserialize query.",
        })
    }
}

impl std::error::Error for HistoryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::QuerySer(error) => Some(error),
            Self::QueryDe(error) => Some(error),
        }
    }
}

impl From<serde_urlencoded::ser::Error> for HistoryError {
    fn from(error: serde_urlencoded::ser::Error) -> Self {
        Self::QuerySer(error)
    }
}

impl From<serde_urlencoded::de::Error> for HistoryError {
    fn from(error: serde_urlencoded::de::Error) -> Self {
        Self::QueryDe(error)
    }
}

/// What can be a query.
pub trait ToQuery {
    type Error;

    /// Without the `?`.
    fn to_query(&self) -> Result<Cow<'_, str>, Self::Error>;
}

/// What a query can be parsed as.
pub trait FromQuery {
    type Target;
    type Error;

    /// Of a query without its `?`.
    fn from_query(query: &str) -> Result<Self::Target, Self::Error>;
}

impl<T: Serialize> ToQuery for T {
    type Error = HistoryError;

    fn to_query(&self) -> Result<Cow<'_, str>, Self::Error> {
        Ok(serde_urlencoded::to_string(self)?.into())
    }
}

impl<T: DeserializeOwned> FromQuery for T {
    type Target = T;
    type Error = HistoryError;

    fn from_query(query: &str) -> Result<Self::Target, Self::Error> {
        Ok(serde_urlencoded::from_str(query)?)
    }
}

/// A query as it is, with what it may not have already escaped.
#[derive(Debug, Clone)]
pub struct Raw<T>(pub T);

impl<T: AsRef<str>> ToQuery for Raw<T> {
    type Error = Infallible;

    fn to_query(&self) -> Result<Cow<'_, str>, Self::Error> {
        Ok(self.0.as_ref().into())
    }
}

impl<T: for<'a> From<&'a str>> FromQuery for Raw<T> {
    type Target = T;
    type Error = Infallible;

    fn from_query(query: &str) -> Result<Self::Target, Self::Error> {
        Ok(query.into())
    }
}

/// `route` with its query `query`, as `URL.search` sets it: `query` may have
/// its `?`, and is in place of what query the route has.
pub(crate) fn with_query(route: &str, query: &str) -> String {
    let (route, hash) = route.split_at(route.find('#').unwrap_or(route.len()));
    let path = route.split('?').next().unwrap_or_default();
    let query = query.strip_prefix('?').unwrap_or(query);
    let mark = if query.is_empty() { "" } else { "?" };
    format!("{path}{mark}{}{hash}", query.replace('#', "%23"))
}
