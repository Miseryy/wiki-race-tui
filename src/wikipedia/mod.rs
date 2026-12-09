mod article;
mod cache;
mod client;
mod parser;

pub use article::{Article, Page};
#[cfg(test)]
pub(crate) use article::{BodyLine, BodySpan};
pub use cache::ArticleCache;
pub use client::{Wikipedia, WikipediaError};
