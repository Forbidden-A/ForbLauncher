//! Reading files that players can edit, with the line of every mistake.

use std::{ops::RangeInclusive, path::Path};

use kdl::{KdlDocument, KdlNode, KdlValue};

use crate::{ForbError, ForbResult};

/// Why a file that players can edit can't be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingsProblem {
    #[error("not valid KDL: {0}")]
    Syntax(String),
    #[error("made by a newer Forb, format version {0}")]
    TooNew(i128),
    #[error("'{0}' is missing")]
    Missing(String),
    #[error("'{0}' isn't a setting")]
    Unknown(String),
    #[error("'{0}' is set twice")]
    Repeated(String),
    #[error("'{0}' needs quotes around its value")]
    NeedsQuotes(String),
    #[error("'{0}' doesn't have the right kind of value")]
    WrongValue(String),
    #[error("'{0}' is a second mod loader, only one works at a time")]
    SecondLoader(String),
}

/// A value, or a problem and where it is in the text.
pub(crate) type Found<T> = Result<T, (usize, SettingsProblem)>;

/// The 1-based line that `offset` is on.
fn line_of(text: &str, offset: usize) -> usize {
    let before = text.as_bytes().iter().take(offset);
    before.filter(|&&byte| byte == b'\n').count() + 1
}

/// Reads `text` from the file at `path` with `read`, whose newest format version is
/// `newest`.
pub(crate) fn parse<T>(
    text: &str,
    path: &Path,
    newest: i128,
    read: impl FnOnce(&KdlDocument) -> Found<T>,
) -> ForbResult<T> {
    let failed = |(offset, problem): (usize, SettingsProblem)| ForbError::InvalidSettings {
        path: path.display().to_string(),
        line: line_of(text, offset),
        problem,
    };

    let document = KdlDocument::parse(text).map_err(|error| {
        let first = error.diagnostics.first();
        let message = first.and_then(|it| it.message.clone().or_else(|| it.label.clone()));
        failed((
            first.map_or(0, |it| it.span.offset()),
            SettingsProblem::Syntax(message.unwrap_or_else(|| error.to_string())),
        ))
    })?;

    // A newer format may have settings this Forb doesn't know.
    check_version(&document, newest)
        .and_then(|()| read(&document))
        .map_err(failed)
}

/// Fails if the file is from a newer Forb than `newest`.
fn check_version(document: &KdlDocument, newest: i128) -> Found<()> {
    let Some(node) = document.get("version") else {
        return Ok(());
    };

    match values(node)?.as_slice() {
        [KdlValue::Integer(version)] if *version > newest => {
            Err((node.span().offset(), SettingsProblem::TooNew(*version)))
        }
        [KdlValue::Integer(1..)] => Ok(()),
        _ => wrong(node, SettingsProblem::WrongValue),
    }
}

/// Fails with `problem`, pointing at `node`.
pub(crate) fn wrong<T>(node: &KdlNode, problem: fn(String) -> SettingsProblem) -> Found<T> {
    Err((node.span().offset(), problem(name(node))))
}

/// `value`, or a problem with `node` if Forb doesn't know what it says.
pub(crate) fn known<T>(node: &KdlNode, value: Option<T>) -> Found<T> {
    value.map_or_else(|| wrong(node, SettingsProblem::WrongValue), Ok)
}

/// The name of `node`.
pub(crate) fn name(node: &KdlNode) -> String {
    node.name().value().to_owned()
}

/// The nodes of `document`, failing if a name repeats.
pub(crate) fn once_each(document: &KdlDocument) -> Found<&[KdlNode]> {
    let nodes = document.nodes();
    for (index, node) in nodes.iter().enumerate() {
        if nodes[..index].iter().any(|it| it.name() == node.name()) {
            return wrong(node, SettingsProblem::Repeated);
        }
    }

    Ok(nodes)
}

/// The nodes between the braces of `node`, failing if it has values too.
pub(crate) fn section(node: &KdlNode) -> Found<&[KdlNode]> {
    if !node.entries().is_empty() {
        return wrong(node, SettingsProblem::WrongValue);
    }

    node.children().map_or(Ok(&[]), once_each)
}

/// The values after the name of `node`.
fn values(node: &KdlNode) -> Found<Vec<KdlValue>> {
    if node.children().is_some() {
        return wrong(node, SettingsProblem::WrongValue);
    }
    // KDL reads an unquoted `-Dname=value` as a property.
    if node.entries().iter().any(|entry| entry.name().is_some()) {
        return wrong(node, SettingsProblem::NeedsQuotes);
    }

    Ok(node
        .entries()
        .iter()
        .map(|entry| entry.value().clone())
        .collect())
}

/// Like `values`, as text, where whole numbers count too.
pub(crate) fn texts(node: &KdlNode) -> Found<Vec<String>> {
    values(node)?
        .into_iter()
        .map(|value| match value {
            KdlValue::String(text) if !text.contains('\0') => Ok(text),
            KdlValue::Integer(number) => Ok(number.to_string()),
            // 1.20 would become 1.2.
            KdlValue::Float(_) => wrong(node, SettingsProblem::NeedsQuotes),
            _ => wrong(node, SettingsProblem::WrongValue),
        })
        .collect()
}

/// The values of `node`, as numbers in `range`.
pub(crate) fn numbers(node: &KdlNode, range: RangeInclusive<u32>) -> Found<Vec<u32>> {
    let numbers = values(node)?.into_iter().map(|value| match value {
        KdlValue::Integer(number) => match u32::try_from(number) {
            Ok(number) if range.contains(&number) => Ok(number),
            _ => wrong(node, SettingsProblem::WrongValue),
        },
        _ => wrong(node, SettingsProblem::WrongValue),
    });
    numbers.collect()
}

/// The only value of `node`, as a number in `range`.
pub(crate) fn number(node: &KdlNode, range: RangeInclusive<u32>) -> Found<u32> {
    match numbers(node, range)?.as_slice() {
        [number] => Ok(*number),
        _ => wrong(node, SettingsProblem::WrongValue),
    }
}

/// The only value of `node`, as `#true` or `#false`.
pub(crate) fn boolean(node: &KdlNode) -> Found<bool> {
    match values(node)?.as_slice() {
        [KdlValue::Bool(value)] => Ok(*value),
        _ => wrong(node, SettingsProblem::WrongValue),
    }
}

/// The only value of `node`, as text.
pub(crate) fn text(node: &KdlNode) -> Found<String> {
    let [text] = <[String; 1]>::try_from(texts(node)?)
        .or_else(|_| wrong(node, SettingsProblem::WrongValue))?;

    Ok(text)
}
