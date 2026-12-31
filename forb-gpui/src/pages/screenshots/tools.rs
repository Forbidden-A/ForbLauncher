//! The buttons above the screenshots, and the menu of each.

use std::{fs, path::Path};

use forb_core::{InstanceId, Scenery, ScreenshotSort};
use gpui_kit::{
    assets,
    component::{
        Icon, Sizable,
        button::{Button, ButtonVariants},
        menu::DropdownMenu,
        slider::Slider,
        tooltip::Tooltip,
    },
    *,
};

use super::{ScreenshotsPage, name_of};
use crate::{
    store::Store,
    texts::texts,
    theme::look,
    ui,
    widgets::{self, CONTROL_HEIGHT},
};

impl ScreenshotsPage {
    /// The search, the order and the size, or what can be done with the chosen ones.
    pub(crate) fn tools(&self, cx: &mut Context<Self>) -> Option<Div> {
        // Otherwise, a search could hide a chosen one before it's deleted.
        if let Some(chosen) = self.chosen_bar(cx) {
            return Some(chosen);
        }
        if self.count().unwrap_or_default() == 0 {
            return None;
        }
        let texts = texts(cx);
        let look = look(cx);
        let background = if self.only.is_some() {
            look.card
        } else {
            look.panel
        };
        let search = widgets::search_field(&self.search, background, cx)
            .h(CONTROL_HEIGHT)
            .w(px(190.));
        let appearance = &self.store.read(cx).settings.appearance;
        let sort = appearance.screenshot_sort.unwrap_or_default();
        let is_grouped = appearance.groups_screenshots();
        let can_group = self.only.is_none();
        let sort = Button::new("sort-screenshots")
            .h(CONTROL_HEIGHT)
            .px(px(12.))
            .border_0()
            .bg(background)
            .font_weight(FontWeight::SEMIBOLD)
            .icon(Icon::new(assets::IconName::ArrowUpDown).with_size(px(16.)))
            .label(texts.screenshot_sort(sort))
            .tooltip(texts.common.sort_by)
            .dropdown_menu(move |menu, _, _| {
                let menu = ScreenshotSort::ALL.into_iter().fold(menu, |menu, choice| {
                    let item = ui::store_item(texts.screenshot_sort(choice), move |store, cx| {
                        store.change_settings(cx, |settings| {
                            settings.appearance.screenshot_sort = Some(choice);
                        });
                    });
                    menu.item(item.checked(choice == sort))
                });
                if !can_group {
                    return menu;
                }
                let group =
                    ui::store_item(texts.screenshots.group_by_instance, move |store, cx| {
                        store.change_settings(cx, |settings| {
                            settings.appearance.screenshot_groups = Some(!is_grouped);
                        });
                    });
                menu.separator().item(group.checked(is_grouped))
            });
        let size = div()
            .id("screenshot-size")
            .flex_none()
            .w(px(110.))
            .tooltip(move |window, cx| {
                Tooltip::new(texts.screenshots.picture_size).build(window, cx)
            })
            .child(Slider::new(&self.size).accessibility_label(texts.screenshots.picture_size));
        Some(
            widgets::row(cx)
                .flex_none()
                .gap(px(10.))
                .child(size)
                .child(sort)
                .child(search),
        )
    }

    /// What can be done with the chosen screenshots.
    fn chosen_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.chosen.is_empty() {
            return None;
        }
        let texts = texts(cx);
        let clear = Button::new("choose-none")
            .ghost()
            .small()
            .label(texts.common.cancel)
            .on_click(cx.listener(|this, _, _, cx| {
                this.chosen.clear();
                cx.notify();
            }));
        let delete = Button::new("delete-screenshots")
            .small()
            .label(texts.common.move_to_trash)
            .on_click(cx.listener(|this, _, window, cx| {
                let names: Vec<_> = this.chosen.iter().map(|it| name_of(it)).collect();
                let view = cx.weak_entity();
                let work = move |_: &mut Window, cx: &mut App| {
                    let _ = view.update(cx, |this: &mut Self, cx| {
                        let paths = this.chosen.drain().collect();
                        this.store.update(cx, |store, cx| {
                            store.run_file_command(cx, move |forb| async move {
                                forb.delete_screenshots(paths).await
                            });
                        });
                    });
                };
                ui::ask_to_trash(&names, work, window, cx);
            }));
        Some(
            widgets::row(cx)
                .gap(px(8.))
                .child(widgets::note(
                    (texts.screenshots.chosen)(self.chosen.len()),
                    cx,
                ))
                .child(clear)
                .child(delete),
        )
    }
}

/// Puts a screenshot into the window of its instance.
pub(super) fn show_in_window(id: &InstanceId, path: &Path, cx: &mut App) {
    let id = id.clone();
    let scenery = Scenery::Screenshot(name_of(path));
    ui::run_command(cx, move |forb| async move {
        forb.set_scenery(&id, &scenery).await
    });
}

/// What can be done with a screenshot of the instance `of`.
pub(super) fn screenshot_menu(
    id: impl Into<ElementId>,
    of: &InstanceId,
    path: &Path,
    cx: &App,
) -> impl IntoElement {
    let (of, name, path) = (of.clone(), name_of(path), path.to_path_buf());
    ui::more_menu(id, Some(&name), cx, move |menu, _, cx| {
        let texts = texts(cx);
        let own = || path.clone();
        let (copied, renamed, uploaded, shown, deleted) = (own(), own(), own(), own(), own());
        let (of, used) = (of.clone(), own());
        menu.item(ui::item(texts.screenshots.show_in_window, move |_, cx| {
            show_in_window(&of, &used, cx);
        }))
        .item(ui::item(
            texts.screenshots.copy_picture,
            move |_, cx| match fs::read(&copied) {
                Ok(bytes) => {
                    let picture = Image::from_bytes(ImageFormat::Png, bytes);
                    ui::copy(ClipboardItem::new_image(&picture), cx);
                }
                Err(error) => ui::show_problem(error.into(), cx),
            },
        ))
        .item(ui::item(texts.common.rename, move |window, cx| {
            let path = renamed.clone();
            let name = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            ui::ask_text(
                texts.common.rename,
                None,
                &name,
                texts.common.save,
                move |name, _, cx| {
                    let path = path.clone();
                    Store::global(cx).update(cx, |store, cx| {
                        store.run_file_command(cx, move |forb| async move {
                            forb.rename_screenshot(&path, &name).await
                        });
                    });
                },
                window,
                cx,
            );
        }))
        .item(ui::item(
            texts.screenshots.upload_picture,
            move |window, cx| {
                let path = uploaded.clone();
                ui::confirm(
                    texts.screenshots.upload_picture,
                    texts.screenshots.upload_picture_details,
                    texts.common.upload,
                    ui::Risk::Harmless,
                    move |_, cx| {
                        let path = path.clone();
                        Store::global(cx).update(cx, |store, cx| {
                            store.upload(cx, move |forb| async move {
                                forb.upload_screenshot(&path).await
                            });
                        });
                    },
                    window,
                    cx,
                );
            },
        ))
        .item(ui::item(texts.common.show_file, move |_, cx| {
            cx.reveal_path(&shown);
        }))
        .separator()
        .item(
            ui::item(texts.common.move_to_trash, move |window, cx| {
                let name = name_of(&deleted);
                let deleted = deleted.clone();
                let work = move |_: &mut Window, cx: &mut App| {
                    let paths = vec![deleted.clone()];
                    Store::global(cx).update(cx, |store, cx| {
                        store.run_file_command(cx, move |forb| async move {
                            forb.delete_screenshots(paths).await
                        });
                    });
                };
                ui::ask_to_trash(&[name], work, window, cx);
            })
            .danger(),
        )
    })
}
