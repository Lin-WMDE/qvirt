// SPDX-License-Identifier: GPL-3.0-only

//! wmde-qvirt, the QVirt window for WMDE. A client of the daemon like every front end; for
//! now an empty window.

mod localize;

use cosmic::ApplicationExt;
use cosmic::app::{Core, Settings, Task};
use cosmic::iced::{Length, Limits, Size};
use cosmic::prelude::*;
use cosmic::widget;

/// Matches the basename of `res/fun.wmde.QVirt.desktop` and its `Icon=`: the toolkit hands
/// this out as the Wayland app id, and that is the only thing tying the running window to its
/// entry and icon.
const APP_ID: &str = "fun.wmde.QVirt";

struct App {
    core: Core,
}

#[derive(Clone, Debug)]
enum Message {}

impl cosmic::Application for App {
    type Executor = cosmic::executor::Default;
    type Flags = ();
    type Message = Message;

    const APP_ID: &'static str = APP_ID;

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(mut core: Core, (): Self::Flags) -> (Self, Task<Self::Message>) {
        core.window.title_bar = cosmic::app::TitleBar::Normal;
        let mut app = App { core };
        let title = match app.core.main_window_id() {
            Some(id) => app.set_window_title(fl!("app-title"), id),
            None => Task::none(),
        };
        (app, title)
    }

    fn update(&mut self, message: Self::Message) -> Task<Self::Message> {
        match message {}
    }

    fn view(&self) -> Element<'_, Self::Message> {
        widget::container(widget::text::body(fl!("no-machines")))
            .center(Length::Fill)
            .into()
    }
}

fn main() -> cosmic::iced::Result {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    localize::localize();

    let settings = Settings::default()
        .size(Size::new(900.0, 600.0))
        .size_limits(Limits::NONE.min_width(480.0).min_height(320.0));
    cosmic::app::run::<App>(settings, ())
}
