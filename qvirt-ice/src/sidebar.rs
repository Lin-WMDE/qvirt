// SPDX-License-Identifier: GPL-3.0-only

//! The machine list, drawn like the sidebar of Files: bold group headers instead of divider
//! lines, full-colour icons, one row per machine.
//!
//! `header`, `label`, `entry` and the selected style are a copy of the stack's shared rows,
//! `cosmic::wmde_sidebar` (`forks/libcosmic/src/wmde_sidebar.rs`), which Files and the file
//! chooser use. The copy stays until that module has a mark at the end of a row (the running
//! machine's) and the 1 px rule; then this module goes and the window takes the shared one.

use cosmic::iced::{Alignment, Length};
use cosmic::widget::{self, icon};
use cosmic::{Element, cosmic_theme, theme};

/// The width of the list, as in Files.
pub const WIDTH: f32 = 208.0;

/// A full-colour icon by name. `prefer_svg` picks the theme's scalable art over its 16 px
/// mono outline, as Files does for its sidebar.
pub fn named(name: &'static str) -> icon::Handle {
    icon::from_name(name).prefer_svg(true).size(16).handle()
}

/// A group header - bold, no icon, and indented less than the rows below it, so it reads as
/// the separator between groups. The machines without a group come first and have none.
pub fn header<M: 'static>(name: String) -> Element<'static, M> {
    let cosmic_theme::Spacing {
        space_xxxs,
        space_xxs,
        space_xs,
        ..
    } = theme::spacing();
    widget::container(widget::text::heading(name))
        // The gap that separates the groups rides above the header.
        .padding([space_xs, space_xxs, space_xxxs, space_xxs])
        .into()
}

/// Ellipsized rather than wrapped: a long name must not push a row onto a second line.
fn label(name: String) -> widget::Text<'static, cosmic::Theme, cosmic::Renderer> {
    use cosmic::iced::advanced::text::{Ellipsize, EllipsizeHeightLimit, Wrapping};
    widget::text(name)
        .wrapping(Wrapping::None)
        .ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)))
        .width(Length::Fill)
}

/// One row: the icon, the name and, for a running machine, the play mark at the end.
pub fn entry<M: Clone + 'static>(
    icon_handle: icon::Handle,
    name: String,
    running: bool,
    selected: bool,
    on_press: M,
) -> Element<'static, M> {
    let cosmic_theme::Spacing {
        space_xxxs,
        space_xxs,
        space_xs,
        ..
    } = theme::spacing();
    let mut row = vec![
        icon::icon(icon_handle).size(16).into(),
        label(name).into(),
    ];
    if running {
        row.push(
            icon::icon(icon::from_name("media-playback-start-symbolic").handle())
                .size(16)
                .into(),
        );
    }
    widget::button::custom(
        widget::row::with_children(row)
            .spacing(space_xxs)
            .align_y(Alignment::Center),
    )
    .on_press(on_press)
    .padding([space_xxxs, space_xs])
    .class(if selected {
        selected_style()
    } else {
        theme::Button::ListItem([2.0; 4])
    })
    .width(Length::Fill)
    .into()
}

/// The selected row looks the same in every state, hover and press included.
fn selected_style() -> theme::Button {
    theme::Button::Custom {
        active: Box::new(|_focused, theme| selected_appearance(theme)),
        disabled: Box::new(selected_appearance),
        hovered: Box::new(|_focused, theme| selected_appearance(theme)),
        pressed: Box::new(|_focused, theme| selected_appearance(theme)),
    }
}

fn selected_appearance(theme: &theme::Theme) -> widget::button::Style {
    let cosmic = theme.cosmic();
    let mut appearance = widget::button::Style::new();
    appearance.background =
        Some(cosmic::iced::Color::from(cosmic.primary(false).component.hover).into());
    appearance.text_color = Some(cosmic::iced::Color::from(cosmic.on_bg_color()));
    appearance.icon_color = Some(cosmic::iced::Color::from(cosmic.on_bg_color()));
    appearance.border_radius = [2.0_f32; 4].into();
    appearance
}

/// The 1 px rule between the list and the rest of the window, as in Files.
pub fn rule<M: 'static>() -> Element<'static, M> {
    widget::container(widget::space::vertical())
        .width(Length::Fixed(1.0))
        .height(Length::Fill)
        .class(theme::Container::custom(|theme| widget::container::Style {
            background: Some(cosmic::iced::Background::Color(cosmic::iced::Color::from(
                theme.cosmic().background(false).divider,
            ))),
            // A 1 px rule has to land on one pixel row; unsnapped it smears across two.
            snap: true,
            ..Default::default()
        }))
        .into()
}
