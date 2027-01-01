//! What Mojang writes about Minecraft, like in their own launcher.

use std::time::SystemTime;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, de::DeserializeOwned};

use crate::{Forb, ForbResult, PageText, http::ApiBody};

/// Where Mojang's launcher gets its news.
const ROOT: &str = "https://launchercontent.mojang.com";

/// An article about Minecraft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct News {
    pub title: String,
    pub text: String,
    pub date: NaiveDate,
    /// The address of its picture.
    pub picture: Option<String>,
    pub link: String,
}

/// What's new in a version of Minecraft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseNotes {
    pub version_id: String,
    pub title: String,
    pub is_release: bool,
    pub date: Option<SystemTime>,
    pub picture: Option<String>,
    /// The start of the text.
    pub summary: String,
    path: String,
}

#[derive(Deserialize)]
struct Entries<T> {
    entries: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewsEntry {
    title: String,
    category: String,
    date: NaiveDate,
    #[serde(default)]
    text: String,
    news_page_image: Option<Image>,
    read_more_link: String,
}

#[derive(Deserialize)]
struct Image {
    url: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotesEntry {
    title: String,
    version: String,
    #[serde(rename = "type")]
    kind: String,
    image: Option<Image>,
    content_path: String,
    date: Option<DateTime<Utc>>,
    #[serde(default)]
    short_text: String,
}

#[derive(Deserialize)]
struct Notes {
    body: String,
}

impl Forb {
    /// Gets a JSON file with news.
    async fn ask_mojang<T: DeserializeOwned>(&self, path: &str) -> ForbResult<T> {
        let origin = format!("{ROOT}/v2/{path}");
        self.inner.network.ask_json(origin, ApiBody::None).await
    }

    /// The newest articles about Java Edition.
    pub async fn news(&self) -> ForbResult<Vec<News>> {
        let found: Entries<NewsEntry> = self.ask_mojang("news.json").await?;
        let ours = found
            .entries
            .into_iter()
            .filter(|it| it.category.contains("Java"));
        let news = ours.map(|article| News {
            title: article.title,
            text: article.text,
            date: article.date,
            picture: article
                .news_page_image
                .map(|it| format!("{ROOT}{}", it.url)),
            link: article.read_more_link,
        });
        Ok(news.collect())
    }

    /// What's new in each version of Minecraft, the newest first.
    pub async fn release_notes(&self) -> ForbResult<Vec<ReleaseNotes>> {
        let found: Entries<NotesEntry> = self.ask_mojang("javaPatchNotes.json").await?;
        let notes = found.entries.into_iter().map(|entry| ReleaseNotes {
            version_id: entry.version,
            title: entry.title,
            is_release: entry.kind == "release",
            date: entry.date.map(Into::into),
            picture: entry.image.map(|it| format!("{ROOT}{}", it.url)),
            summary: entry.short_text,
            path: entry.content_path,
        });
        Ok(notes.collect())
    }

    /// Loads the text of some release notes.
    pub async fn read_release_notes(&self, notes: &ReleaseNotes) -> ForbResult<PageText> {
        let found: Notes = self.ask_mojang(&notes.path).await?;
        Ok(PageText::Html(found.body))
    }
}

#[cfg(test)]
mod test_news {
    use crate::testing::forb;
    use futures::executor::block_on;

    use crate::PageText;

    #[test]
    #[ignore = "needs the internet"]
    fn reads_the_real_news() {
        let (_root, forb) = forb();
        assert!(!block_on(forb.news()).unwrap().is_empty());
        let notes = block_on(forb.release_notes()).unwrap();
        let PageText::Html(text) = block_on(forb.read_release_notes(&notes[0])).unwrap() else {
            panic!("Mojang writes HTML");
        };
        assert!(!text.is_empty());
    }
}
