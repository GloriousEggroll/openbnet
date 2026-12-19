// SPDX-License-Identifier: GPL-3.0-or-later
//! GIFs: the list to choose from above the box to write in, the one chosen
//! in the box, those under messages, and one shown large. As the official
//! client's `.giphy` and `.item-unfurl.naked`; the sizes are its CSS pixels
//! at five sixths, as it draws them.

use iced::widget::{
    Space, button, center, column, container, image, mouse_area, opaque, responsive, row,
    scrollable, stack, svg, text, text_input,
};
use iced::{Alignment, Color, ContentFit, Element, Fill, Padding, Radians, border};

use super::bold;
use super::icons::{Icon, icon};
use crate::app::{App, Message};
use crate::chat::{Line, Room};
use crate::giphy::{
    self, Attached, CARD_GAP, CARD_HEIGHT, CARD_MIN_WIDTH, Event, Gif, Key, Picker, Showing, Shown,
};
use crate::theme;

/// `.giphy`: `--blz-grey-500`.
const BACK: Color = Color::from_rgb8(0x1a, 0x1c, 0x23);
/// `.giphy` and `.giphy-controls`: `border: 1px solid #ffffff1f`.
const EDGE: Color = Color::from_rgba8(0xff, 0xff, 0xff, 0x1f as f32 / 255.0);
/// `.giphy-logo`: `rgba(255,255,255,0.5)`.
const LOGO: Color = Color::from_rgba8(0xff, 0xff, 0xff, 0.5);
/// `.giphy-total-count`: `#ffffff26`.
const COUNT: Color = Color::from_rgba8(0xff, 0xff, 0xff, 0x26 as f32 / 255.0);
/// `.not-found-orc-words`: `--blz-white-opacity-24`.
const NOT_FOUND: Color = Color::from_rgba8(0xff, 0xff, 0xff, 0x3d as f32 / 255.0);
/// `.giphy-card`: `background: #0003`.
const CARD: Color = Color::from_rgba8(0, 0, 0, 0.2);
/// `.giphy-card:hover:before`: `3px solid var(--blz-blue-500)`.
const CARD_HOVER: Color = Color::from_rgb8(0x14, 0x8e, 0xff);
/// `.giphy-loader`: `#00aeff` fading out.
const LOADER: Color = Color::from_rgb8(0x00, 0xae, 0xff);
/// `.thumbnail img`: `border: 1px solid #ffffff4d`.
const FRAME: Color = Color::from_rgba8(0xff, 0xff, 0xff, 0x4d as f32 / 255.0);
/// `.placeholder-container`: `--blz-grey-500-white-opacity-06`, and
/// `#1c2337` in a chat's own window.
const PLACEHOLDER: Color = Color::from_rgb8(0x28, 0x2a, 0x30);
const POPOUT_PLACEHOLDER: Color = Color::from_rgb8(0x1c, 0x23, 0x37);
/// `.edit-box .giphy-gif-input`: `background: #0003`.
const ATTACHED: Color = Color::from_rgba8(0, 0, 0, 0.2);
/// `.lightbox .original-link a`: white at 72%.
const ORIGINAL_LINK: Color = Color::from_rgba8(0xff, 0xff, 0xff, 0.72);
/// `.alert-error`, above the box to write in: `--blz-red-900`, edged
/// `#551e21`.
const ERROR_BACK: Color = Color::from_rgb8(0x42, 0x00, 0x00);
const ERROR_EDGE: Color = Color::from_rgb8(0x55, 0x1e, 0x21);

/// What the list's scroll bar takes at its right.
const SCROLL_BAR: f32 = 8.0;

/// The list's search box, focused when it opens.
pub const SEARCH_ID: &str = "gif-search";
const LIST_ID: &str = "gif-list";

/// Scrolls the list to `offset`.
pub fn scroll_to(offset: f32) -> iced::Task<Message> {
    use iced::widget::operation::{AbsoluteOffset, scroll_to};
    scroll_to(LIST_ID, AbsoluteOffset { x: 0.0, y: offset })
}

fn gif(event: Event) -> Message {
    Message::Gif(event)
}

fn hex(color: Color) -> String {
    let [r, g, b, _] = color.into_rgba8();
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The circle that turns while something loads: `.giphy-loader`.
fn spinner<'a>(clock: u64, size: f32) -> Element<'a, Message> {
    let drawing = format!(
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">"#,
            r#"<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="0">"#,
            r#"<stop offset=".1" stop-color="{color}"/>"#,
            r#"<stop offset=".42" stop-color="{color}" stop-opacity="0"/></linearGradient></defs>"#,
            r#"<circle cx="20" cy="20" r="17" fill="none" stroke="url(#g)" stroke-width="5"/>"#,
            r#"<path d="M3 20A17 17 0 0 1 20 3" fill="none" stroke="{blue}" stroke-width="5"/>"#,
            r#"</svg>"#
        ),
        color = hex(LOADER),
        blue = hex(CARD_HOVER),
    );
    // A turn in 0.8 seconds.
    let angle = (clock % 800) as f32 / 800.0 * std::f32::consts::TAU;
    svg(svg::Handle::from_memory(drawing.into_bytes()))
        .width(size)
        .height(size)
        .rotation(Radians(angle))
        .into()
}

/// A GIF as it is now: its frame, or a spinner while it loads.
fn animated<'a>(
    app: &'a App,
    key: &Key,
    width: f32,
    height: f32,
    fit: ContentFit,
) -> Element<'a, Message> {
    match app.gifs.shown(key) {
        Shown::Ready(_, frame) => image(frame.handle.clone())
            .content_fit(fit)
            .width(width)
            .height(height)
            .into(),
        Shown::Loading => center(spinner(app.gifs.clock, 40.0)).width(width).height(height).into(),
        Shown::Failed => Space::new().width(width).height(height).into(),
    }
}

/// Lays out GIFs `widths` wide in rows `room` wide, as the official
/// client's flex rows: as many as fit, each then wider by an equal share of
/// what is left. `grow` is false for the one GIF by chance.
pub fn rows(widths: &[f32], room: f32, grow: bool) -> Vec<Vec<(usize, f32)>> {
    let mut all: Vec<Vec<(usize, f32)>> = Vec::new();
    let mut current: Vec<(usize, f32)> = Vec::new();
    let mut used = 0.0;
    for (index, width) in widths.iter().enumerate() {
        let width = width.max(CARD_MIN_WIDTH).min(room - CARD_GAP).max(1.0);
        if !current.is_empty() && used + width + CARD_GAP > room {
            all.push(std::mem::take(&mut current));
            used = 0.0;
        }
        current.push((index, width));
        used += width + CARD_GAP;
    }
    if !current.is_empty() {
        all.push(current);
    }
    if grow {
        for row in &mut all {
            let used: f32 = row.iter().map(|(_, width)| width + CARD_GAP).sum();
            let share = ((room - used) / row.len() as f32).max(0.0);
            for (_, width) in row.iter_mut() {
                *width = (*width + share).floor();
            }
        }
    }
    all
}

/// The list of GIFs to choose from.
pub fn picker<'a>(app: &'a App, picker: &'a Picker) -> Element<'a, Message> {
    let search = text_input(t!("Search for the perfect GIF…"), &picker.search)
        .id(SEARCH_ID)
        .on_input(|search| gif(Event::Search(search)))
        .on_submit(gif(Event::Submit))
        .size(13)
        .padding(Padding::new(8.0).right(26.0))
        .style(|theme, status| {
            let mut style = theme::friend_filter(theme, status);
            style.value = theme::TEXT;
            style
        });
    let search = stack![
        search,
        container(icon(Icon::Search, 13, theme::TEXT_SOFT))
            .align_right(Fill)
            .align_y(Alignment::Center)
            .height(Fill)
            .padding([0, 8]),
    ];
    let dice = iced::widget::tooltip(
        button(center(dice())).width(24).height(28).padding(0).style(theme::window_button).on_press(
            gif(Event::Random),
        ),
        container(text(t!("Let it roll…")).size(11)).padding([3, 6]).style(theme::menu),
        iced::widget::tooltip::Position::Top,
    );
    let controls = row![search, dice].spacing(12).align_y(Alignment::Center);
    let controls = container(controls)
        .padding(Padding::new(7.0).right(10.0))
        .height(60)
        .align_y(Alignment::Center);
    let rule = container(Space::new().width(Fill).height(1)).style(|_| container::Style {
        background: Some(EDGE.into()),
        ..container::Style::default()
    });

    let what = match picker.showing {
        Showing::Channel => giphy::CHANNEL.to_owned(),
        Showing::Search | Showing::Random => {
            let searched = if picker.searched.is_empty() { "random" } else { &picker.searched };
            t!("Showing results for {word}", word = searched)
        }
    };
    let total = if picker.loading { 0 } else { picker.total };
    let clock = app.gifs.clock;
    let body = responsive(move |size| {
        // GIPHY's name, as its terms ask: in words, not its drawing.
        let banner = row![
            text("GIPHY").size(15).font(bold()).color(LOGO),
            text(what.clone()).size(13).color(theme::TEXT),
            text(format!("({total})")).size(8).color(COUNT),
        ]
        .spacing(5)
        .align_y(Alignment::Center)
        .height(23);
        // Past the padding at the left, and the scroll bar at the right.
        let inner = size.width - 8.0 - SCROLL_BAR;
        let content: Element<'a, Message> = if picker.loading {
            center(spinner(clock, 54.0)).height(size.height - 40.0).into()
        } else if picker.found.is_empty() {
            center(text(t!("Me no find that GIF")).size(12).color(NOT_FOUND))
                .height(size.height - 40.0)
                .into()
        } else {
            let widths: Vec<f32> = picker
                .found
                .iter()
                .map(|found| giphy::card_key(found).width as f32)
                .collect();
            let grow = picker.showing != Showing::Random;
            let near = picker.near();
            let mut grid = column![].spacing(CARD_GAP);
            for line in rows(&widths, inner, grow) {
                let mut cards = row![].spacing(CARD_GAP);
                for (index, width) in line {
                    let found = &picker.found[index];
                    let picture: Element<'a, Message> = if near.contains(&index) {
                        animated(app, &giphy::card_key(found), width, CARD_HEIGHT, ContentFit::Cover)
                    } else {
                        Space::new().width(width).height(CARD_HEIGHT).into()
                    };
                    let picture = container(picture)
                        .width(width)
                        .height(CARD_HEIGHT)
                        .clip(true)
                        .style(|_| container::Style {
                            background: Some(CARD.into()),
                            border: border::rounded(3),
                            ..container::Style::default()
                        });
                    let choose = button(Space::new().width(Fill).height(Fill))
                        .width(width)
                        .height(CARD_HEIGHT)
                        .padding(0)
                        .style(|_, status| {
                            let over = matches!(
                                status,
                                button::Status::Hovered | button::Status::Pressed
                            );
                            button::Style {
                                background: None,
                                border: border::rounded(3)
                                    .color(if over { CARD_HOVER } else { Color::TRANSPARENT })
                                    .width(2.5),
                                ..button::Style::default()
                            }
                        })
                        .on_press(gif(Event::Pick(index)));
                    cards = cards.push(stack![picture, choose]);
                }
                grid = grid.push(cards);
            }
            grid.into()
        };
        let list = column![banner, content].spacing(7).padding(Padding::new(8.0).right(0.0));
        scrollable(list)
            .id(LIST_ID)
            .on_scroll(|view| {
                let (offset, height) = (view.absolute_offset().y, view.bounds().height);
                let left = view.content_bounds().height - offset - height;
                gif(Event::Scrolled { offset, height, left })
            })
            .style(theme::scroll_bar)
            .width(Fill)
            .height(Fill)
            .into()
    });
    let single = picker.showing == Showing::Search && picker.found.len() == 1;
    let height = if single { giphy::PICKER_HEIGHT_ONE } else { giphy::PICKER_HEIGHT };
    container(column![controls, rule, body])
        .width(Fill)
        .height(height)
        .style(|_| container::Style {
            background: Some(BACK.into()),
            border: border::rounded(3).color(EDGE).width(1),
            ..container::Style::default()
        })
        .into()
}

/// The dice of "Let it roll…": openbnet's own drawing.
fn dice<'a>() -> Element<'a, Message> {
    let drawing = concat!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">"#,
        r#"<rect x="3" y="3" width="18" height="18" rx="4" fill="none" stroke="white" "#,
        r#"stroke-width="1.8"/><g fill="white"><circle cx="8" cy="8" r="1.6"/>"#,
        r#"<circle cx="16" cy="8" r="1.6"/><circle cx="12" cy="12" r="1.6"/>"#,
        r#"<circle cx="8" cy="16" r="1.6"/><circle cx="16" cy="16" r="1.6"/></g></svg>"#,
    );
    svg(svg::Handle::from_memory(drawing.as_bytes()))
        .width(20)
        .height(20)
        .opacity(0.72_f32)
        .into()
}

/// The GIF chosen for the box to write in, with a way to take it out.
pub fn attached<'a>(app: &'a App, room: Room, attached: &Attached) -> Element<'a, Message> {
    let (width, height) = attached.size();
    let key = giphy::attached_key(attached);
    let picture = container(animated(app, &key, width, height, ContentFit::Contain))
        .width(width)
        .height(height)
        .style(|_| container::Style {
            background: Some(ATTACHED.into()),
            ..container::Style::default()
        });
    let remove = button(center(icon(Icon::Close, 9, theme::TEXT)))
        .width(16)
        .height(16)
        .padding(0)
        .style(|_, status| {
            let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let alpha = if over { 0.9 } else { 0.6 };
            button::Style {
                background: Some(Color::from_rgba8(0, 0, 0, alpha).into()),
                border: border::rounded(8),
                text_color: theme::TEXT,
                ..button::Style::default()
            }
        })
        .on_press(gif(Event::Detach(room)));
    let remove = container(remove).align_right(width).padding(3);
    container(stack![picture, remove]).padding([5, 0]).into()
}

/// The GIFs under a message, each with the arrow that hides it.
pub fn under<'a>(app: &'a App, room: Room, line: &Line, popped: bool) -> Option<Element<'a, Message>> {
    if !app.settings.social.show_media {
        return None;
    }
    let gifs = giphy::of_line(line);
    if gifs.is_empty() {
        return None;
    }
    let mut all = column![].spacing(9);
    for (index, found) in gifs.into_iter().enumerate() {
        let preview = (room, line.author, line.time, index);
        let toggle = gif(Event::TogglePreview(preview));
        if app.chats.hidden_previews.contains(&preview) {
            let hidden = button(
                row![
                    text(t!("Preview hidden")).size(12).color(theme::TEXT_SOFT),
                    icon(Icon::ChevronRight, 9, theme::TEXT_SOFT),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding(0)
            .style(theme::quiet_link)
            .on_press(toggle);
            all = all.push(hidden);
            continue;
        }
        all = all.push(
            row![shown(app, &found, popped), arrow(toggle)].spacing(4).align_y(Alignment::Start),
        );
    }
    Some(all.into())
}

/// The arrow beside a GIF that hides it: `.toggle-preview`.
fn arrow<'a>(toggle: Message) -> Element<'a, Message> {
    button(center(icon(Icon::ChevronDown, 9, theme::TEXT)))
        .width(14)
        .height(14)
        .padding(0)
        .style(theme::window_button)
        .on_press(toggle)
        .into()
}

/// A GIF under a message, in its frame; it opens large when clicked,
/// except in a chat's own window, as in the official client.
fn shown<'a>(app: &'a App, found: &Gif, popped: bool) -> Element<'a, Message> {
    let key = giphy::line_key(found);
    let (width, height) = match (found.width, found.height, app.gifs.shown(&key)) {
        (0, _, Shown::Ready(animation, _)) | (_, 0, Shown::Ready(animation, _)) => {
            (animation.width as f32, animation.height as f32)
        }
        (0, _, _) | (_, 0, _) => {
            let (width, height) = giphy::shown_size(0, 0);
            (width as f32, height as f32)
        }
        (width, height, _) => (width as f32, height as f32),
    };
    let placeholder = if popped { POPOUT_PLACEHOLDER } else { PLACEHOLDER };
    let loaded = matches!(app.gifs.shown(&key), Shown::Ready(..));
    let picture = container(animated(app, &key, width - 2.0, height - 2.0, ContentFit::Fill))
        .width(width)
        .height(height)
        .padding(1)
        .style(move |_| container::Style {
            background: (!loaded).then(|| placeholder.into()),
            border: border::width(1).color(FRAME),
            ..container::Style::default()
        });
    if popped {
        return picture.into();
    }
    mouse_area(picture)
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(gif(Event::Lightbox(Some(found.clone()))))
        .into()
}

/// How much larger a GIF shows over the window than under its message: as
/// its picture's own size, 480 pixels wide for most, is to 400.
const LARGER: f32 = 1.2;

/// A GIF large over the window, with "Open original" under it.
pub fn lightbox<'a>(app: &'a App, found: &Gif) -> Element<'a, Message> {
    let key = giphy::line_key(found);
    let (width, height) = match app.gifs.shown(&key) {
        Shown::Ready(animation, _) => (animation.width as f32, animation.height as f32),
        _ => (key.width as f32, key.height as f32),
    };
    // In the size of its picture, which is a little larger than under the
    // message.
    let (width, height) = (width * LARGER, height * LARGER);
    let picture = animated(app, &key, width, height, ContentFit::Contain);
    let original = button(text(t!("Open original")).size(13).color(ORIGINAL_LINK))
        .padding(3)
        .style(|_, status| {
            let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: over.then(|| Color::from_rgba8(0xff, 0xff, 0xff, 0x29 as f32 / 255.0).into()),
                border: border::rounded(4),
                text_color: ORIGINAL_LINK,
                ..button::Style::default()
            }
        })
        .on_press(gif(Event::OpenOriginal(found.original.clone())));
    let close = button(center(icon(Icon::Close, 12, theme::TEXT)))
        .width(32)
        .height(32)
        .padding(0)
        .style(|_, _| button::Style {
            background: Some(Color::from_rgba8(0xff, 0xff, 0xff, 0x1f as f32 / 255.0).into()),
            border: border::rounded(4),
            text_color: theme::TEXT,
            ..button::Style::default()
        })
        .on_press(gif(Event::Lightbox(None)));
    let body = column![
        container(close).align_right(Fill),
        container(opaque(picture)).padding([0, 40]).center_x(Fill),
        container(opaque(original)).padding([0, 40]),
    ]
    .spacing(4)
    .width(width + 80.0);
    let scrim = container(Space::new().width(Fill).height(Fill)).style(theme::scrim);
    stack![
        opaque(mouse_area(scrim).on_press(gif(Event::Lightbox(None)))),
        center(body).padding([40, 0]),
    ]
    .into()
}

/// What went wrong with `/giphy`, above the box to write in: `.alert-error`.
pub fn error<'a>(words: &str) -> Element<'a, Message> {
    container(text(words.to_owned()).size(13).color(theme::TEXT))
        .width(Fill)
        .padding([5, 10])
        .style(|_| container::Style {
            background: Some(ERROR_BACK.into()),
            border: border::rounded(4).color(ERROR_EDGE).width(1),
            ..container::Style::default()
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_fill_as_the_official_flex_rows() {
        // Room for two of 150 and their gaps, not three.
        let laid = rows(&[150.0, 150.0, 150.0], 330.0, true);
        assert_eq!(laid.len(), 2);
        assert_eq!(laid[0].iter().map(|(index, _)| *index).collect::<Vec<_>>(), [0, 1]);
        // Each grows by half of what is left: 330 - 314 = 16.
        assert_eq!(laid[0][0].1, 158.0);
        // The last one alone takes the row.
        assert_eq!(laid[1][0].1, 323.0);
        // The one by chance keeps its size; narrow ones are made wider.
        assert_eq!(rows(&[150.0], 330.0, false)[0][0].1, 150.0);
        assert_eq!(rows(&[10.0], 330.0, false)[0][0].1, CARD_MIN_WIDTH);
    }
}
