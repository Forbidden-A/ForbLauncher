//! How busy this computer is, at the top of the window.

use std::time::Duration;

use forb_core::ComputerLoad;
use gpui_kit::{
    assets::IconName,
    component::{Icon, Sizable, tooltip::Tooltip},
    *,
};

use crate::{
    store::Store,
    texts::texts,
    theme::{RADIUS, look, text_size},
    ui, widgets,
};

/// How long to wait until the next look.
const PAUSE: Duration = Duration::from_secs(2);
/// How long the first two looks are apart.
const FIRST_PAUSE: Duration = Duration::from_millis(500);
const GB: f64 = 1024. * 1024. * 1024.;

/// The box with the load of the processor and the memory in use.
#[derive(Default)]
pub(crate) struct LoadChip {
    /// `None` until the first look, or if the OS doesn't say.
    load: Option<ComputerLoad>,
    /// The next look, which drawing the chip starts.
    looking: Option<Task<()>>,
}

impl LoadChip {
    /// Looks again after a pause, for as long as the window is drawn.
    fn look_again(&mut self, cx: &mut Context<Self>) {
        let forb = Store::forb(cx);
        let executor = cx.background_executor().clone();
        let is_first = self.load.is_none();
        let look = async move {
            if is_first {
                // The processor's load is what happened between two looks.
                forb.computer_load().await;
            }
            executor
                .timer(if is_first { FIRST_PAUSE } else { PAUSE })
                .await;
            forb.computer_load().await
        };
        self.looking = Some(ui::run(cx, look, |this, load, _| {
            this.load = load;
            this.looking = None;
        }));
    }
}

impl Render for LoadChip {
    /// Draws the load of the processor and the memory in use.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.looking.is_none() {
            self.look_again(cx);
        }
        let Some(load) = self.load else {
            return div().into_any_element();
        };
        let texts = texts(cx);
        let cpu = texts.share(load.cpu.into());
        let used = texts.number(load.used_memory as f64 / GB, 1);
        let total = texts.number(load.total_memory as f64 / GB, 0);
        let memory = (texts.window.memory_of)(&used, &total);
        let name = SharedString::from((texts.window.computer_load)(&cpu, &memory));
        // Otherwise, every new number would move the tabs.
        let part = |icon: IconName, text: String, letters: f32| {
            widgets::row(cx)
                .gap(px(6.))
                .child(Icon::new(icon).with_size(px(16.)))
                .child(div().min_w(text_size(letters * 7.)).child(text))
        };
        widgets::row(cx)
            .id("computer-load")
            .flex_none()
            .h(px(34.))
            .px(px(14.))
            .gap(px(14.))
            .rounded(RADIUS)
            .bg(look(cx).panel)
            .text_size(text_size(12.))
            .role(Role::Label)
            .aria_label(name.clone())
            .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
            .child(part(IconName::Cpu, cpu, 4.))
            .child(part(IconName::MemoryStick, memory, 10.))
            .into_any_element()
    }
}
