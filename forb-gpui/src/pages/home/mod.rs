//! Home, with every instance.

mod card;
mod side;

use std::{collections::HashMap, sync::Arc};

use forb_core::{BrokenInstance, ForbError, LastPlace, LibrarySort};
use gpui_kit::{
    assets,
    base::LogicalStyledExt,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputState},
        menu::{ContextMenuExt, DropdownMenu},
    },
    prelude::FluentBuilder,
    *,
};

use crate::{
    full_text::full_text,
    store::{NewFrom, Page, Store},
    texts::texts,
    theme::{RADIUS, look},
    ui::{self, on_store},
    widgets,
};
use card::{CARD, card, row};
use side::PLACES;

/// The least width of what's next to the cards.
const SIDE_WIDTH: Pixels = px(284.);
/// How high buttons and fields next to the title are.
const BUTTON: Pixels = px(42.);
/// The empty space below the title and its buttons.
const BELOW_HEADER: Pixels = px(11.);

/// Every instance as a window, with the last worlds and servers next to them.
pub(crate) struct HomePage {
    store: Entity<Store>,
    search: Entity<InputState>,
    /// The folder of the player whose instances are shown.
    folder: Option<String>,
    places: Vec<LastPlace>,
    /// The pictures of worlds and servers, by their place in `places`.
    pictures: HashMap<usize, Arc<RenderImage>>,
    /// `Store::file_changes` and the running games when the places were read last.
    read_at: Option<(u64, usize, usize)>,
    _reading: Task<()>,
    _subscriptions: [Subscription; 2],
}

impl HomePage {
    /// Creates the page.
    pub(crate) fn new(store: &Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(texts(cx).search));
        let subscriptions = [
            cx.observe(store, |this, _, cx| {
                this.read_changed_places(cx);
                cx.notify();
            }),
            cx.observe(&search, |_, _, cx| cx.notify()),
        ];
        Self {
            store: store.clone(),
            search,
            folder: None,
            places: Vec::new(),
            pictures: HashMap::new(),
            read_at: None,
            _reading: Task::ready(()),
            _subscriptions: subscriptions,
        }
    }

    /// Looks where the player was last, if that can have changed.
    fn read_changed_places(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let state = (
            store.file_changes,
            store.instances.instances.len(),
            store.games.games.len(),
        );
        if self.read_at.replace(state) == Some(state) {
            return;
        }
        let forb = store.forb.clone();
        let read = async move {
            let places = forb.last_places(PLACES).await?;
            let pictures = places.iter().enumerate();
            let pictures = pictures.filter_map(|(index, it)| Some((index, side::picture(it)?)));
            let pictures = pictures.collect();
            Ok((places, pictures))
        };
        self._reading = ui::run(cx, read, |this, read, cx| match read {
            Ok((places, pictures)) => {
                this.places = places;
                for (_, old) in std::mem::replace(&mut this.pictures, pictures) {
                    cx.drop_image(old, None);
                }
            }
            Err(error) => ui::show_problem(error, cx),
        });
    }

    /// Lets the player type what to search for.
    pub(crate) fn find(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.store.read(cx).instances.instances.is_empty() {
            ui::focus(&self.search, window, cx);
        }
    }

    /// The title, the search and the buttons next to it.
    fn header(&self, is_wide: bool, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let chips = self.chips(cx);
        let store = self.store.read(cx);
        let title = widgets::title(texts.home, cx).flex_none().ps(px(6.), cx);
        let search = widgets::row(cx)
            .h(BUTTON)
            .w(px(200.))
            .when(!is_wide, |it| it.flex_1())
            .px(px(4.))
            .rounded(RADIUS)
            .bg(look(cx).panel)
            .child(
                Input::new(&self.search)
                    .appearance(false)
                    .cleanable(true)
                    .prefix(
                        Icon::new(IconName::Search)
                            .with_size(px(16.))
                            .text_color(cx.theme().muted_foreground),
                    ),
            );
        let has_instances = !store.instances.instances.is_empty();
        let updates = widgets::icon_button(
            "home-updates",
            assets::IconName::Download,
            texts.all_updates,
            BUTTON,
        )
        .bg(look(cx).panel)
        .on_click(ui::open(Page::Updates));
        let new = Button::new("new-instance")
            .icon(IconName::Plus)
            .label(texts.new_instance)
            .on_click(ui::open(Page::NewInstance));
        let tools = widgets::row(cx)
            .gap(px(10.))
            .when(!is_wide, |it| it.w_full())
            .children(has_instances.then_some(search))
            .children(has_instances.then(|| sort_button(store, cx)))
            .children(has_instances.then(|| list_button(store, cx)))
            .children(has_instances.then_some(updates))
            .children(has_instances.then(|| widgets::main_button(new, cx)));
        let chips = widgets::row(cx)
            .id("folders")
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .gap(px(6.))
            .children(chips);
        let header = div()
            .flex_none()
            .pt(px(19.))
            .pb(BELOW_HEADER)
            .px(widgets::MARGIN)
            .flex()
            .gap(px(14.));
        if is_wide {
            return header
                .flex_row_dir(cx)
                .items_center()
                .child(title)
                .child(chips)
                .child(tools);
        }
        let first = widgets::row(cx).gap(px(14.)).child(title).child(chips);
        header.flex_col().child(first).child(tools)
    }

    /// One for every folder, if there's any.
    fn chips(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let store = self.store.read(cx);
        let folders = store.instances.folders();
        if folders.is_empty() {
            return Vec::new();
        }
        let all = store.instances.instances.len();
        let chips = folders.into_iter().map(|(name, count)| (Some(name), count));
        let chips: Vec<_> = [(None, all)].into_iter().chain(chips).collect();
        let chips = chips.into_iter().enumerate();
        chips
            .map(|(index, (folder, count))| self.chip(index, folder, count, cx))
            .collect()
    }

    /// The button that shows only one folder.
    fn chip(
        &self,
        index: usize,
        folder: Option<String>,
        count: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx);
        let is_current = self.folder == folder;
        let name = folder.clone().unwrap_or_else(|| texts(cx).show_all.into());
        let shown = folder.clone();
        let chip = Button::new(("folder", index))
            .h(px(34.))
            .px(px(13.))
            .flex_none()
            .border_0()
            .bg(if is_current { look.current } else { look.panel })
            .font_weight(FontWeight::SEMIBOLD)
            .accessibility_label((texts(cx).folder_count)(&name, count))
            .child(name)
            .child(
                div()
                    .font_weight(FontWeight::NORMAL)
                    .child(count.to_string()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.folder.clone_from(&shown);
                cx.notify();
            }));
        let Some(folder) = folder else {
            return chip.into_any_element();
        };
        let view = cx.weak_entity();
        div()
            .id(("folder-menu", index))
            .flex_none()
            .child(chip)
            .context_menu(move |menu, _, cx| {
                let (view, folder) = (view.clone(), folder.clone());
                menu.item(ui::item(texts(cx).rename, move |window, cx| {
                    rename_folder(&view, &folder, window, cx);
                }))
            })
            .into_any_element()
    }
}

/// Asks for the new name of a folder.
fn rename_folder(view: &WeakEntity<HomePage>, old: &str, window: &mut Window, cx: &mut App) {
    let texts = texts(cx);
    let (view, from) = (view.clone(), old.to_owned());
    ui::ask_text(
        texts.rename,
        None,
        old,
        texts.save,
        move |name, _, cx| {
            let _ = view.update(cx, |this, _| {
                if this.folder.as_ref() == Some(&from) {
                    this.folder = Some(name.clone());
                }
            });
            let from = from.clone();
            ui::run_command(cx, move |forb| async move {
                forb.rename_group(&from, &name).await
            });
        },
        window,
        cx,
    );
}

/// The order of the cards, which a click changes.
fn sort_button(store: &Store, cx: &App) -> impl IntoElement + use<> {
    let sort = store.settings.appearance.sort.unwrap_or_default();
    Button::new("sort")
        .h(BUTTON)
        .px(px(14.))
        .flex_none()
        .border_0()
        .bg(look(cx).panel)
        .font_weight(FontWeight::SEMIBOLD)
        .icon(Icon::new(assets::IconName::ArrowUpDown).with_size(px(16.)))
        .label(texts(cx).library_sort(sort))
        .tooltip(texts(cx).sort_by)
        .dropdown_menu(move |menu, _, cx| {
            LibrarySort::ALL.into_iter().fold(menu, |menu, choice| {
                let name = texts(cx).library_sort(choice);
                let item = ui::store_item(name, move |store, cx| {
                    store.change_settings(cx, |it| it.appearance.sort = Some(choice));
                });
                menu.item(item.checked(choice == sort))
            })
        })
}

/// Switches between cards and a list.
fn list_button(store: &Store, cx: &App) -> Button {
    let is_list = store.settings.appearance.shows_list();
    let (icon, name) = if is_list {
        (assets::IconName::LayoutGrid, texts(cx).show_as_cards)
    } else {
        (assets::IconName::List, texts(cx).show_as_list)
    };
    widgets::icon_button("home-list", icon, name, BUTTON)
        .bg(look(cx).panel)
        .on_click(on_store(move |store, cx| {
            store.change_settings(cx, |it| it.appearance.list = Some(!is_list));
        }))
}

/// The instance that was deleted last, with a way to get it back.
fn deleted(store: &Store, cx: &App) -> Option<Div> {
    let name = store.instances.deleted.as_ref()?;
    if store.hides_deleted(name) {
        return None;
    }
    let undo = Button::new("undo-delete")
        .small()
        .label(texts(cx).undo)
        .on_click(on_store(|store, cx| {
            store.run_command(cx, |forb| async move { forb.undo_delete().await });
        }));
    let close = Button::new("hide-deleted")
        .ghost()
        .xsmall()
        .icon(IconName::Close)
        .tooltip(texts(cx).close)
        .accessibility_label(texts(cx).close)
        .on_click(on_store(Store::hide_deleted));
    let text = div()
        .flex_1()
        .min_w_0()
        .truncate()
        .child(full_text((texts(cx).was_deleted)(name)));
    Some(
        widgets::strip(look(cx).panel, cx)
            .child(text)
            .child(undo)
            .child(close),
    )
}

/// An instance whose file can't be read.
fn broken(index: usize, broken: &BrokenInstance, cx: &App) -> Div {
    let (file, shown) = (broken.file.clone(), broken.file.clone());
    let open = Button::new(("open-broken", index))
        .small()
        .label(texts(cx).open_file)
        .on_click(move |_, _, cx| ui::open_text(file.clone(), cx));
    let show = Button::new(("show-broken", index))
        .small()
        .label(texts(cx).show_file)
        .on_click(move |_, _, cx| cx.reveal_path(&shown));
    let is_copy = matches!(broken.error, ForbError::RepeatedInstance(_));
    let copied = broken.clone();
    let split = Button::new(("split-broken", index))
        .small()
        .label(texts(cx).own_instance)
        .on_click(on_store(move |store, cx| {
            let broken = copied.clone();
            store.run_command(cx, |forb| async move { forb.give_new_id(&broken).await });
        }));
    let text = div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(broken.folder.clone()),
        )
        .child(widgets::hint(texts(cx).error(&broken.error), cx));
    widgets::strip(look(cx).panel, cx)
        .child(Icon::new(IconName::TriangleAlert).text_color(look(cx).coral))
        .child(text)
        .children(is_copy.then_some(split))
        .child(open)
        .child(show)
}

/// The start, before there's any instance.
fn empty(store: &Store, cx: &App) -> impl IntoElement + use<> {
    let texts = texts(cx);
    let new = Button::new("first-instance")
        .icon(IconName::Plus)
        .label(texts.new_instance)
        .on_click(ui::open(Page::NewInstance));
    let import = Button::new("first-import")
        .h(BUTTON)
        .px(px(16.))
        .label(texts.import)
        .on_click(on_store(|store, cx| {
            store.make_instance(NewFrom::Launchers, cx);
        }));
    let can_import = !store.importable.is_empty();
    let card = widgets::card(cx).child(
        div()
            .relative()
            .p(px(28.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(widgets::heading(21., texts.library_empty))
            .child(widgets::quiet(texts.library_empty_hint, cx))
            .child(
                widgets::row(cx)
                    .pt(px(12.))
                    .gap(px(10.))
                    .child(widgets::main_button(new, cx))
                    .children(can_import.then_some(import)),
            ),
    );
    div()
        .mx(widgets::MARGIN)
        .child(widgets::narrow(px(560.), card, cx))
}

impl HomePage {
    /// The instances that match the search and the folder, as cards or a list.
    fn instances(&self, search: &str, store: &Store, cx: &App) -> Div {
        let is_known = |folder: &String| store.instances.folders().contains_key(folder);
        let folder = self.folder.as_ref().filter(|it| is_known(it));
        let mut shown = store.sorted();
        shown.retain(|it| it.matches(search));
        shown.retain(|it| folder.is_none() || it.group.as_ref() == folder);
        let last = store.instances.last_played().map(|it| &it.id);
        let nothing = shown
            .is_empty()
            .then(|| widgets::strip(look(cx).panel, cx).child(texts(cx).no_matches));
        let is_list = store.settings.appearance.shows_list();
        let part = if is_list { row } else { card };
        let parts: Vec<_> = shown
            .into_iter()
            .enumerate()
            .map(|(index, it)| part(index, it, last == Some(&it.id), store, cx))
            .collect();
        if is_list {
            let list = (!parts.is_empty()).then(|| widgets::card(cx).py(px(6.)).children(parts));
            div().w_full().children(nothing).children(list)
        } else {
            widgets::row(cx)
                .items_start()
                .flex_wrap()
                .gap(widgets::GAP)
                .children(nothing)
                .children(parts)
        }
    }
}

/// The messages above the instances, if there are any.
fn strips(store: &Store, cx: &App) -> Option<Div> {
    let strips = deleted(store, cx).into_iter();
    let strips = strips.chain(
        store
            .instances
            .broken
            .iter()
            .enumerate()
            .map(|(index, it)| broken(index, it, cx)),
    );
    let strips: Vec<_> = strips.collect();
    (!strips.is_empty()).then(|| {
        div()
            .flex_none()
            .pb(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(strips)
    })
}

impl Render for HomePage {
    /// Draws the instances, and what's next to them if there's space.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_wide = widgets::is_wide(window);
        let header = self.header(is_wide, cx);
        let search = ui::text_of(&self.search, cx);
        let store = self.store.read(cx);
        let page = div().size_full().flex().flex_col().child(header);
        let strips = strips(store, cx);
        if store.instances.instances.is_empty() {
            return page
                .children(strips.map(|it| it.mx(widgets::MARGIN)))
                .child(empty(store, cx));
        }

        let cards = self.instances(&search, store, cx);
        let side = self.side(store, cx);

        let scrolling = div()
            .id("home")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            // Enough for the light of a running instance, which can reach up to the header.
            .mt(-BELOW_HEADER)
            .pt(BELOW_HEADER + px(10.))
            .pb(px(16.))
            .px(widgets::MARGIN);
        if !is_wide {
            return page.child(
                scrolling
                    .flex()
                    .flex_col()
                    .gap(widgets::GAP)
                    .children(strips)
                    .child(cards)
                    .child(side),
            );
        }

        // The side gets what's left next to as many cards as fit, also next to a list, so that
        // it stays in its place.
        let room = widgets::content_size(window).width - widgets::MARGIN * 2. - SIDE_WIDTH;
        let columns = (room / (CARD.width + widgets::GAP)).floor().max(1.);
        let cards = cards
            .flex_none()
            .w((CARD.width + widgets::GAP) * columns - widgets::GAP);
        page.child(
            scrolling.children(strips).child(
                div()
                    .flex()
                    .flex_row_dir(cx)
                    .items_start()
                    .gap(widgets::GAP)
                    .child(cards)
                    .child(side.flex_1().min_w_0()),
            ),
        )
    }
}
