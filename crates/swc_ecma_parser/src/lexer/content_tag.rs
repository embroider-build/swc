//! Lets the caller describe its content tags.
//!
//! A content tag is a tag such as `<template>...</template>` inside
//! JavaScript, whose content is in a different language. The lexer reads
//! content tags only when a [`ContentTagParser`] is set with
//! [`Lexer::with_content_tag_parser`](super::Lexer::with_content_tag_parser).

/// Describes one ecosystem's content tags: which tag names they use, and
/// where each one's content ends.
pub trait ContentTagParser {
    /// The names of the content tags, such as `template` for
    /// `<template>...</template>`. The opening tag must be exactly `<name>`.
    fn tags(&self) -> &[String];

    /// Returns the byte offset of the `<` of the tag that closes `open`.
    /// `source` is the whole input.
    ///
    /// The default ends the content at the first closing tag. A parser for
    /// the content's own language can do better: it can skip a closing tag
    /// inside a comment or a string, and match nested tags with the same
    /// name.
    fn find_end(&self, source: &str, open: &OpenTag) -> Result<usize, ContentTagError> {
        find_first_closing_tag(source, open)
    }
}

/// An opening content tag that the lexer has read.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct OpenTag {
    /// The tag's name, such as `template`.
    pub name: String,
    /// The byte offset of the `<` of the opening tag.
    pub start: usize,
    /// The byte offset just after the opening tag, where the content starts.
    pub content_start: usize,
}

impl OpenTag {
    pub fn new(name: impl Into<String>, start: usize, content_start: usize) -> Self {
        Self {
            name: name.into(),
            start,
            content_start,
        }
    }
}

/// A [`ContentTagParser`] could not read a content tag.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContentTagError {
    /// The byte offset in the source that the error is about. It is not used
    /// when the closing tag is missing, because that error is reported on the
    /// opening tag.
    pub offset: usize,
    pub message: String,
    /// Whether the content tag has no closing tag. Otherwise the error is in
    /// the content, such as a comment that is not closed.
    pub missing_closing_tag: bool,
}

impl ContentTagError {
    /// An error in the content of a content tag, at `offset`.
    pub fn new(offset: usize, message: impl Into<String>) -> Self {
        Self {
            offset,
            message: message.into(),
            missing_closing_tag: false,
        }
    }

    /// The content tag has no closing tag.
    pub fn missing_closing_tag(message: impl Into<String>) -> Self {
        Self {
            offset: 0,
            message: message.into(),
            missing_closing_tag: true,
        }
    }
}

/// Returns the byte offset of the first closing tag for `open`. This is what
/// [`ContentTagParser::find_end`] does unless a parser changes it.
pub fn find_first_closing_tag(source: &str, open: &OpenTag) -> Result<usize, ContentTagError> {
    let close = format!("</{}>", open.name);
    source[open.content_start..]
        .find(&close)
        .map(|i| open.content_start + i)
        .ok_or_else(|| {
            ContentTagError::missing_closing_tag(format!("The closing `{close}` tag is missing"))
        })
}
