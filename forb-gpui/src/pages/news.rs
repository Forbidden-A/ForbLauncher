//! The page with Mojang's news.

use forb_core::{Day, ForbResult, News, PageText, ReleaseNotes};
use gpui_kit::{
    base::LogicalStyledExt,
    component::{spinner::Spinner, switch::Switch},
    prelude::FluentBuilder,
    *,
};

use crate::{
    full_text::full_text,
    store::Store,
    texts::texts,
    theme::{RADIUS, look},
    ui,
    website_text::website_text,
    widgets,
};

/// The two parts of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    News,
    Versions,
}

/// Articles from Mojang, and the release notes of each version of Minecraft.
pub(crate) struct NewsPage {
    store: Entity<Store>,
    part: Part,
    news: Option<ForbResult<Vec<News>>>,
    notes: Option<ForbResult<Vec<ReleaseNotes>>>,
    only_releases: bool,
    /// The version whose notes are shown.
    open: Option<ReleaseNotes>,
    /// The text of `open`, or `None` while it loads.
    text: Option<ForbResult<PageText>>,
    _reading: Task<()>,
}

impl NewsPage {
    /// Creates the page and loads the news.
    pub(crate) fn new(store: &Entity<Store>, cx: &mut Context<Self>) -> Self {
        let mut page = Self {
            store: store.clone(),
            part: Part::News,
            news: None,
            notes: None,
            only_releases: true,
            open: None,
            text: None,
            _reading: Task::ready(()),
        };
        page.load(cx);
        page
    }

    /// Loads the news and release notes again.
    fn load(&mut self, cx: &mut Context<Self>) {
        (self.news, self.notes) = (None, None);
        let forb = self.store.read(cx).forb.clone();
        let found = async move {
            let news = forb.news().await;
            (news, forb.release_notes().await)
        };
        ui::run(cx, found, |this, (news, notes), cx| {
            (this.news, this.notes) = (Some(news), Some(notes));
            this.read_newest(cx);
        })
        .detach();
        cx.notify();
    }

    /// Opens the notes of one version.
    fn read(&mut self, notes: ReleaseNotes, cx: &mut Context<Self>) {
        let forb = self.store.read(cx).forb.clone();
        self.text = None;
        self.open = Some(notes.clone());
        self._reading = ui::run(
            cx,
            async move { forb.read_release_notes(&notes).await },
            |this, text, _| this.text = Some(text),
        );
        cx.notify();
    }

    /// Opens the notes of the newest version if the player looks at none.
    fn read_newest(&mut self, cx: &mut Context<Self>) {
        if self.part != Part::Versions || self.open.is_some() {
            return;
        }
        let Some(Ok(notes)) = &self.notes else { return };
        let mut shown = notes.iter();
        let newest = shown.find(|it| it.is_release || !self.only_releases);
        if let Some(newest) = newest.cloned() {
            self.read(newest, cx);
        }
    }

    /// One article, which opens on Mojang's website.
    fn article(index: usize, news: &News, cx: &App) -> impl IntoElement + use<> {
        let link = news.link.clone();
        let article = div().id(("article", index));
        widgets::pressable(article, news.title.clone(), cx)
            .p(px(12.))
            .cursor_pointer()
            .hover(|it| it.bg(look(cx).card))
            .on_click(move |_, _, cx| cx.open_url(&link))
            .flex()
            .flex_row_dir(cx)
            .gap(px(18.))
            .child(
                div()
                    .flex_none()
                    .w(px(168.))
                    .h(px(95.))
                    .rounded(RADIUS)
                    .overflow_hidden()
                    .bg(look(cx).card)
                    .children(news.picture.clone().map(|picture| {
                        img(picture)
                            .size_full()
                            .rounded(RADIUS)
                            .object_fit(ObjectFit::Cover)
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(widgets::heading(17., news.title.clone()))
                    .child(div().child(news.text.clone()))
                    .child(widgets::note(
                        (texts(cx).common.day)(Day::date(news.date)),
                        cx,
                    )),
            )
    }

    /// The versions, with the notes of the open one.
    fn versions(&self, notes: &[ReleaseNotes], cx: &mut Context<Self>) -> Div {
        let shown = notes
            .iter()
            .filter(|it| it.is_release || !self.only_releases)
            .enumerate();
        let open = self.open.as_ref().map(|it| &it.version_id);
        let rows: Vec<_> = shown
            .map(|(index, notes)| {
                let is_open = open == Some(&notes.version_id);
                let read = notes.clone();
                let ago = notes
                    .date
                    .map(|it| (texts(cx).common.ago)(widgets::since(it)));
                div()
                    .id(("release-notes", index))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(RADIUS)
                    .cursor_pointer()
                    .map(|it| {
                        if is_open {
                            it.bg(look(cx).selected)
                        } else {
                            it.hover(|it| it.bg(look(cx).card))
                        }
                    })
                    .tab_index(0)
                    .role(Role::Button)
                    .aria_label(SharedString::from(&notes.version_id))
                    .aria_selected(is_open)
                    .on_click(cx.listener(move |this, _, _, cx| this.read(read.clone(), cx)))
                    .child(div().truncate().child(full_text(notes.version_id.clone())))
                    .children(ago.map(|it| widgets::note(it, cx)))
            })
            .collect();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_row_dir(cx)
            .gap(px(24.))
            .child(
                div()
                    .id("all-notes")
                    .w(px(190.))
                    .flex_none()
                    .h_full()
                    .overflow_y_scroll()
                    .children(rows),
            )
            .child(
                div()
                    .id("notes-text")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .pb(px(28.))
                    .child(self.open_notes(cx)),
            )
    }

    /// The text of the open notes, or what the player has to do or wait for instead.
    fn open_notes(&self, cx: &mut Context<Self>) -> AnyElement {
        match (&self.open, &self.text) {
            (None, _) => widgets::note(texts(cx).news.choose_version, cx).into_any_element(),
            (Some(_), None) => Spinner::new().into_any_element(),
            (Some(notes), Some(Ok(text))) => div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(widgets::heading(20., notes.title.clone()))
                .child(website_text(format!("notes-{}", notes.version_id), text))
                .into_any_element(),
            (Some(notes), Some(Err(error))) => {
                let notes = notes.clone();
                let again = cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.read(notes.clone(), cx);
                });
                widgets::failed(texts(cx).error(error), again, cx).into_any_element()
            }
        }
    }
}

impl Render for NewsPage {
    /// Draws the news or the versions.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let parts = [
            (Part::News, texts.common.news.into()),
            (Part::Versions, texts.news.release_notes.into()),
        ];
        let choose = ui::on_choice(cx, |this: &mut Self, part, _, cx| {
            this.part = part;
            this.read_newest(cx);
        });
        let only_releases = (self.part == Part::Versions).then(|| {
            Switch::new("only-releases")
                .checked(self.only_releases)
                .label(texts.news.only_releases)
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    this.only_releases = *on;
                    cx.notify();
                }))
        });
        let body = match (self.part, &self.news, &self.notes) {
            (Part::News, None, _) | (Part::Versions, _, None) => {
                div().child(Spinner::new()).into_any_element()
            }
            (Part::News, Some(Err(error)), _) | (Part::Versions, _, Some(Err(error))) => {
                let again = cx.listener(|this, _: &ClickEvent, _, cx| this.load(cx));
                widgets::failed(texts.error(error), again, cx).into_any_element()
            }
            (Part::News, Some(Ok(news)), _) => {
                let articles = news
                    .iter()
                    .enumerate()
                    .map(|(index, news)| Self::article(index, news, cx));
                div()
                    .id("articles")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pb(px(28.))
                    .children(articles)
                    .into_any_element()
            }
            (Part::Versions, _, Some(Ok(notes))) => {
                let notes = notes.clone();
                self.versions(&notes, cx).into_any_element()
            }
        };
        let header = widgets::header(texts.common.news, cx)
            .children(only_releases.map(|it| div().text_color(look(cx).title).child(it)))
            .child(widgets::choices("news-part", parts, self.part, choose, cx));
        let body = div().size_full().flex().flex_col().child(body);
        widgets::fixed_page(header).child(
            widgets::card(cx)
                .flex_1()
                .min_h_0()
                .px(widgets::PAGE_MARGIN)
                .pt(px(20.))
                .child(body),
        )
    }
}
