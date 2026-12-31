//! Changing files that players can edit, without touching their comments and layout.

use std::path::{Path, PathBuf};

use kdl::{
    KdlDocument, KdlDocumentFormat, KdlEntry, KdlEntryFormat, KdlIdentifier, KdlNode, KdlNodeFormat,
};

use crate::{ForbResult, settings::reader};

/// The document in `text`, which was read successfully before.
pub(crate) fn open(text: &str, newest: i128) -> ForbResult<KdlDocument> {
    reader::parse(text, Path::new(""), newest, |it| Ok(it.clone()))
}

/// `text` as a value in quotes, with Rust's escapes for invisible characters that KDL
/// forbids.
pub(crate) fn quoted(text: &str) -> KdlEntry {
    entry(KdlEntry::new(text), format!("{text:?}"))
}

/// `number` as a value.
pub(crate) fn number(number: u32) -> KdlEntry {
    entry(KdlEntry::new(i128::from(number)), number.to_string())
}

/// `value` as `#true` or `#false`.
pub(crate) fn boolean(value: bool) -> KdlEntry {
    entry(KdlEntry::new(value), format!("#{value}"))
}

/// Writes `entry` as exactly `value_repr`, after a space.
fn entry(mut entry: KdlEntry, value_repr: String) -> KdlEntry {
    entry.set_format(KdlEntryFormat {
        value_repr,
        leading: " ".into(),
        ..KdlEntryFormat::default()
    });
    entry
}

/// Gives the node `name` these values, or removes it for `None`, leaving comments and
/// everything else as they are.
pub(crate) fn set(
    document: &mut KdlDocument,
    name: &str,
    values: Option<Vec<KdlEntry>>,
    indent: usize,
) {
    let Some(values) = values else {
        document
            .nodes_mut()
            .retain(|node| node.name().value() != name);
        return;
    };

    if let Some(node) = document.get_mut(name) {
        let old = node.entries().first().and_then(KdlEntry::format);
        let leading = old.map(|format| format.leading.clone());
        *node.entries_mut() = values;
        let first = node.entries_mut().first_mut();
        if let (Some(format), Some(leading)) = (first.and_then(KdlEntry::format_mut), leading) {
            format.leading = leading;
        }
        return;
    }

    let mut node = KdlNode::new(name_of(name));
    *node.entries_mut() = values;
    add(document, node, " ".repeat(indent));
}

/// Settings between the braces of a node, where `None` goes away.
pub(crate) struct Section<'a> {
    pub(crate) nodes: &'a mut KdlDocument,
}

impl<'a> Section<'a> {
    /// How far its nodes are from the left.
    const INDENT: usize = 4;

    /// The section `name`, which is added if it's missing, or `None` if `is_unset` says
    /// that there's nothing to write, and it's missing.
    pub(crate) fn open(document: &'a mut KdlDocument, name: &str, is_unset: bool) -> Option<Self> {
        if document.get(name).is_none() {
            if is_unset {
                return None;
            }
            let mut children = KdlDocument::new();
            children.set_format(KdlDocumentFormat {
                leading: "\n".into(),
                trailing: String::new(),
            });
            let mut node = KdlNode::new(name);
            node.set_children(children);
            let gap = if document.is_empty() { "" } else { "\n" };
            add(document, node, gap.into());
        }
        let nodes = document.get_mut(name)?.ensure_children();
        Some(Self { nodes })
    }

    /// The section `name` for `settings`, or `None` if it's missing and nothing in them is set.
    pub(crate) fn of<T: Default + PartialEq>(
        document: &'a mut KdlDocument,
        name: &str,
        settings: &T,
    ) -> Option<Self> {
        Self::open(document, name, *settings == T::default())
    }

    /// Sets or removes a value that's on or off.
    pub(crate) fn boolean(&mut self, name: &str, value: Option<bool>) {
        self.set(name, value.map(|it| vec![boolean(it)]));
    }

    /// Sets or removes a number.
    pub(crate) fn number(&mut self, name: &str, value: Option<u32>) {
        self.set(name, value.map(|it| vec![number(it)]));
    }

    /// Sets or removes a text.
    pub(crate) fn text(&mut self, name: &str, value: Option<&str>) {
        self.set(name, value.map(|it| vec![quoted(it)]));
    }

    /// Sets or removes a path.
    pub(crate) fn path(&mut self, name: &str, value: Option<&PathBuf>) {
        self.text(name, value.map(|it| it.to_string_lossy()).as_deref());
    }

    /// Sets a list of paths, or removes an empty one.
    pub(crate) fn paths(&mut self, name: &str, paths: &[PathBuf]) {
        let texts = paths.iter().map(|it| quoted(&it.to_string_lossy()));
        self.set(name, (!paths.is_empty()).then(|| texts.collect()));
    }

    /// Sets the values of a node in this section, or removes it.
    pub(crate) fn set(&mut self, name: &str, values: Option<Vec<KdlEntry>>) {
        set(self.nodes, name, values, Self::INDENT);
    }
}

/// Adds `node` on a line of its own.
fn add(document: &mut KdlDocument, mut node: KdlNode, leading: String) {
    if let Some(format) = document
        .nodes_mut()
        .last_mut()
        .and_then(KdlNode::format_mut)
        && format.terminator.is_empty()
    {
        format.terminator = "\n".into();
    }
    // Whitespace after the last node belongs before the closing brace.
    node.set_format(KdlNodeFormat {
        leading,
        before_children: " ".into(),
        terminator: "\n".into(),
        ..KdlNodeFormat::default()
    });
    document.nodes_mut().push(node);
}

/// `name` as a node's name, in quotes if it needs them.
fn name_of(name: &str) -> KdlIdentifier {
    let mut identifier = KdlIdentifier::from(name);
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if !name.chars().all(plain) || name.starts_with(|c: char| !c.is_ascii_alphabetic()) {
        identifier.set_repr(format!("{name:?}"));
    }
    identifier
}
