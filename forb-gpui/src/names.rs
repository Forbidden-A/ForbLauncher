//! Lists of names that the player can search.

use gpui_kit::{
    base::IndexPath,
    component::searchable_list::{SearchableListDelegate, SearchableListItem},
    *,
};

/// A list of names where the ones that fit best come first in a search.
#[derive(Debug, Clone, Default)]
pub(crate) struct Names {
    all: Vec<SharedString>,
    shown: Vec<SharedString>,
}

impl Names {
    /// A list that shows every name.
    pub(crate) fn new(all: Vec<SharedString>) -> Self {
        Self {
            shown: all.clone(),
            all,
        }
    }

    /// Shows the names with `text`, those that start with it first.
    fn search(&mut self, text: &str) {
        let text = text.trim().to_lowercase();
        let fits = |name: &SharedString| {
            let name = name.to_lowercase();
            // "1.21.1" is also in "1.21.11".
            let rank = [name == text, name.starts_with(&text), name.contains(&text)];
            rank.iter().position(|it| *it)
        };
        let mut found: Vec<_> = self
            .all
            .iter()
            .filter_map(|it| Some((fits(it)?, it.clone())))
            .collect();
        if !text.is_empty() {
            found.sort_by_key(|it| it.0);
            self.shown = found.into_iter().map(|it| it.1).collect();
        } else {
            self.shown.clone_from(&self.all);
        }
    }
}

impl SearchableListDelegate for Names {
    type Item = SharedString;

    /// How many names are shown.
    fn items_count(&self, _: usize) -> usize {
        self.shown.len()
    }

    /// The name in a row.
    fn item(&self, index: IndexPath) -> Option<&SharedString> {
        self.shown.get(index.row)
    }

    /// The row of a name, if it's shown.
    fn position<V>(&self, value: &V) -> Option<IndexPath>
    where
        Self::Item: SearchableListItem<Value = V>,
        V: PartialEq,
    {
        let index = self.shown.iter().position(|it| it.value() == value)?;
        Some(IndexPath::new(index))
    }

    /// Searches right away.
    fn perform_search(&mut self, text: &str, _: &mut Window, _: &mut App) -> Task<()> {
        self.search(text);
        Task::ready(())
    }
}

#[cfg(test)]
mod test_names {
    use super::Names;

    #[test]
    fn what_was_typed_comes_first() {
        let all = ["1.21.11", "1.21.10", "1.21.1", "1.21", "11.21.1"];
        let mut names = Names::new(all.map(Into::into).to_vec());
        names.search("1.21.1");
        assert_eq!(names.shown, ["1.21.1", "1.21.11", "1.21.10", "11.21.1"]);
        names.search("");
        assert_eq!(names.shown, all);
    }
}
