// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings › Notifications, as the official client's page: "Global
//! Settings" (toasts, sounds), then "Notification Categories", folds with a
//! TOAST and a SOUND column. Sizes are those of the official page scaled to
//! openbnet's settings dialog, whose words are 12px where the official
//! ones are 14px.

use iced::widget::{
    Space, button, center, checkbox, column, container, mouse_area, opaque, pick_list, row,
    slider, space, stack, text,
};
use iced::{Alignment, Background, Border, Color, Element, Fill, Padding, Shadow, Vector};

use super::bold;
use super::icons::{Icon, icon};
use crate::alerts::{Category, Cell, Column, Position, Section, Who};
use crate::app::{App, Message, NotifyOption};
use crate::look::Shade;
use crate::theme;

/// Official: `Phoenix--SettingsAccordionButton`, `background-color:
/// #23252b`; under the pointer `#313337`.
const FOLD: Shade = Shade::rgb(0x23, 0x25, 0x2b);
const FOLD_HOVER: Shade = Shade::rgb(0x31, 0x33, 0x37);
/// Official: `QFrame[style~="accordionPane"]`, `rgba(255,255,255,3%)`.
const PANE: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.03);
/// Official: `QWidget[style~="settings"] *[style~="subheading3"]`,
/// `rgba(255,255,255,72%)`, bold, upper case: TOAST and SOUND.
const SUBHEADING: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.72);
/// Official: `Phoenix--DarkComboBox`, `rgba(255,255,255,6%)` with
/// `rgba(255,255,255,72%)` words; hovered or focused `12%` and `#ffffff`;
/// open `12%` and `48%`; disabled `12%` and `20%`.
const COMBO: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.06);
const COMBO_LIT: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.12);
const COMBO_TEXT: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.72);
const COMBO_OPEN_TEXT: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.48);
/// Official: `Phoenix--DarkComboBox QAbstractItemView::item:hover` and
/// `:selected`, `rgba(255,255,255,6%)`.
const COMBO_ITEM_LIT: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.06);
/// Official: `Phoenix--StyledDialog[darktheme=true] QPushButton[style~=
/// "link"]`, `#148eff`, bold; hovered `#47a6ff`.
const LINK: Shade = Shade::rgb(0x14, 0x8e, 0xff);
const LINK_HOVER: Shade = Shade::rgb(0x47, 0xa6, 0xff);
/// Official: `Phoenix--ClientSettingsDialog > QWidget > #contentContainer`,
/// `#15171e`, which the confirmation over it shares.
const CONFIRM_BACK: Shade = Shade::rgb(0x15, 0x17, 0x1e);

/// Width of a cell of TOAST or SOUND.
const CELL: f32 = 110.0;
/// The two dropdowns under "Show … toasts".
const POSITION_WIDTH: f32 = 168.0;
const MONITOR_WIDTH: f32 = 168.0;
/// Under a choice that it depends on.
const INDENT: f32 = 24.0;

/// The page.
pub(super) fn page(app: &App) -> Element<'_, Message> {
    column![global(app), categories(app)].spacing(26).padding(Padding::new(0.0).top(12)).into()
}

/// Official: `QLabel[style~="optionHeader"]`, bold, white.
fn heading<'a>(words: &'a str) -> iced::widget::Text<'a> {
    text(words).size(15).font(bold()).color(theme::TEXT)
}

fn check<'a>(label: &'a str, on: bool, option: NotifyOption, enabled: bool) -> Element<'a, Message> {
    let mut box_ = checkbox(on).label(label).text_size(12).size(15).spacing(10);
    if enabled {
        box_ = box_.on_toggle(move |on| Message::NotifyOption(option, on));
    }
    box_.into()
}

fn indent<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content).padding(Padding::new(0.0).left(INDENT)).into()
}

/// "Global Settings". Official: what depends on "Show … toasts" is greyed
/// while it is off; the two dropdowns are not. Greying what depends on
/// "Play … sounds" is thought the same, not seen.
fn global(app: &App) -> Element<'_, Message> {
    let notify = &app.settings.notify;
    let position = combo(&Position::ALL[..], Some(notify.position), Message::NotifyPosition)
        .width(crate::fit::width(POSITION_WIDTH - 22.0, Position::ALL.map(Position::name), 12.0, iced::Font::DEFAULT) + 22.0);
    // Official: "Monitor %1 (Primary)", then "Monitor %1". Where toasts are
    // the desktop's notifications, the desktop places them; only the
    // primary monitor is offered.
    const MONITORS: [Monitor; 1] = [Monitor(0)];
    let monitor = combo(&MONITORS[..], Some(Monitor(notify.monitor.min(0))), |m: Monitor| {
        Message::NotifyMonitor(m.0)
    })
    .width(crate::fit::width(MONITOR_WIDTH - 22.0, [Monitor(0).to_string().as_str()], 12.0, iced::Font::DEFAULT) + 22.0);
    let toasts = column![
        check(
            t!("Show OpenBattlenet notification toasts"),
            notify.toasts,
            NotifyOption::Toasts,
            true,
        ),
        indent(row![position, monitor].spacing(8)),
        indent(check(
            t!("Hide toasts when playing a Battle.net game"),
            notify.hide_toasts_in_game,
            NotifyOption::HideToastsInGame,
            notify.toasts,
        )),
        indent(check(
            t!("Hide toasts when using any app in full-screen mode"),
            notify.hide_toasts_full_screen,
            NotifyOption::HideToastsFullScreen,
            notify.toasts,
        )),
    ]
    .spacing(10);
    let volume = slider(0..=100u8, notify.volume, Message::NotifyVolume)
        .width(170)
        .style(volume_style(notify.sounds));
    let sounds = column![
        check(t!("Play OpenBattlenet notification sounds"), notify.sounds, NotifyOption::Sounds, true),
        indent(volume),
        indent(check(
            t!("Mute sounds for friend notifications and chats when playing a Battle.net game"),
            notify.mute_in_game,
            NotifyOption::MuteInGame,
            notify.sounds,
        )),
    ]
    .spacing(10);
    column![
        heading(t!("Global Settings")),
        check(
            t!("Show OpenBattlenet notification count in taskbar"),
            notify.taskbar_count,
            NotifyOption::TaskbarCount,
            true,
        ),
        toasts,
        sounds,
    ]
    .spacing(12)
    .into()
}

/// A monitor of the dropdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Monitor(u32);

impl std::fmt::Display for Monitor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 == 0 {
            f.write_str(&t!("Monitor {number} (Primary)", number = self.0 + 1))
        } else {
            f.write_str(&t!("Monitor {number}", number = self.0 + 1))
        }
    }
}

/// A dropdown, as `Phoenix--DarkComboBox`.
pub(super) fn combo<'a, T>(
    choices: &'a [T],
    chosen: Option<T>,
    on_select: impl Fn(T) -> Message + 'a,
) -> pick_list::PickList<'a, T, &'a [T], T, Message>
where
    T: ToString + PartialEq + Clone + 'a,
{
    pick_list(choices, chosen, on_select)
        .text_size(12)
        .padding(Padding { top: 5.0, right: 8.0, bottom: 5.0, left: 10.0 })
        .handle(pick_list::Handle::Arrow { size: Some(iced::Pixels(10.0)) })
        .style(|_, status| {
            let (background, text_color) = match status {
                pick_list::Status::Active => (COMBO, COMBO_TEXT),
                pick_list::Status::Hovered => (COMBO_LIT, theme::TEXT),
                pick_list::Status::Opened { .. } => (COMBO_LIT, COMBO_OPEN_TEXT),
            };
            pick_list::Style {
                text_color: text_color.get(),
                placeholder_color: COMBO_TEXT.get(),
                handle_color: text_color.get(),
                background: background.into(),
                border: Border { radius: 4.0.into(), ..Border::default() },
            }
        })
        .menu_style(|_| iced::overlay::menu::Style {
            background: theme::PAGE.into(),
            border: Border { color: theme::MENU_LINE.get(), width: 1.0, radius: 3.0.into() },
            text_color: COMBO_TEXT.get(),
            selected_text_color: theme::TEXT.get(),
            selected_background: COMBO_ITEM_LIT.into(),
            shadow: Shadow {
                color: Shade::rgba(0, 0, 0, 0.48).get(),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 10.0,
            },
        })
}

/// Official: `QSlider[style~="darktheme"]`, a 4px groove with a round
/// handle; the groove's pictures are not in the style sheet, so the
/// client's accent stands in for them.
fn volume_style(enabled: bool) -> impl Fn(&iced::Theme, slider::Status) -> slider::Style {
    move |_, status| {
        let filled = if !enabled {
            theme::TEXT_MUTED
        } else if matches!(status, slider::Status::Hovered | slider::Status::Dragged) {
            theme::ACCENT_HOVER
        } else {
            theme::MARKER
        };
        slider::Style {
            rail: slider::Rail {
                backgrounds: (filled.into(), Shade::rgba(0xff, 0xff, 0xff, 0.12).into()),
                width: 4.0,
                border: Border { radius: 2.0.into(), ..Border::default() },
            },
            handle: slider::Handle {
                shape: slider::HandleShape::Circle { radius: 7.0 },
                background: filled.into(),
                border_width: 0.0,
                border_color: Color::TRANSPARENT,
            },
        }
    }
}

/// "Notification Categories", with "Collapse All" (or "Expand All" when
/// every fold is closed) at its right.
fn categories(app: &App) -> Element<'_, Message> {
    let all = if app.notify_open.is_empty() { t!("Expand All") } else { t!("Collapse All") };
    let link = button(text(all).size(12).font(bold()))
        .padding([0, 5])
        .style(|_, status| button::Style {
            text_color: if matches!(status, button::Status::Hovered) { LINK_HOVER.get() } else { LINK.get() },
            ..button::Style::default()
        })
        .on_press(Message::NotifyFoldAll);
    let top = row![heading(t!("Notification Categories")).width(Fill), link].align_y(Alignment::Center);
    let folds = column(Section::ALL.into_iter().map(|section| fold(app, section))).spacing(4);
    column![top, folds].spacing(12).into()
}

/// One section: its button, and when open its rows under TOAST and SOUND.
fn fold(app: &App, section: Section) -> Element<'_, Message> {
    let open = app.notify_open.contains(&section);
    let arrow = icon(if open { Icon::Open } else { Icon::Folded }, 10, theme::TEXT);
    let label = row![arrow, text(section.name()).size(12).color(theme::TEXT)]
        .spacing(10)
        .align_y(Alignment::Center);
    let bar = button(container(label).height(Fill).align_y(Alignment::Center))
        .width(Fill)
        .height(34)
        .padding(Padding::new(0.0).left(14))
        .style(move |_, status| {
            let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let back = if lit { FOLD_HOVER } else { FOLD };
            // Official: open, the bottom corners are square so the pane
            // joins it.
            let radius = if open {
                iced::border::Radius::new(4.0).bottom(0.0)
            } else {
                iced::border::Radius::new(4.0)
            };
            button::Style {
                background: Some(back.into()),
                text_color: theme::TEXT.get(),
                border: Border { color: back.get(), width: 1.0, radius },
                ..button::Style::default()
            }
        })
        .on_press(Message::NotifyFold(section));
    if !open {
        return bar.into();
    }
    let titles = row![
        Space::new().width(Fill),
        column_title(t!("TOAST")),
        column_title(t!("SOUND")),
    ];
    let rows = section.categories().map(|category| category_row(app, category));
    let pane = column![titles].extend(rows).spacing(4);
    let pane = container(pane)
        .width(Fill)
        .padding(Padding { top: 10.0, right: 8.0, bottom: 10.0, left: 22.0 })
        .style(|_| iced::widget::container::Style {
            background: Some(Background::Color(PANE.get())),
            border: Border { radius: iced::border::Radius::new(0.0).bottom(4.0), ..Border::default() },
            ..iced::widget::container::Style::default()
        });
    column![bar, pane].into()
}

fn column_title<'a>(words: &'a str) -> Element<'a, Message> {
    container(text(words).size(10).font(bold()).color(SUBHEADING))
        .width(CELL)
        .center_x(CELL)
        .into()
}

fn category_row(app: &App, category: Category) -> Element<'_, Message> {
    let row_of = app.settings.notify.row(category);
    let cell = |column: Column| -> Element<'_, Message> {
        let who = row_of.get(column);
        let content: Element<'_, Message> = match category.cell(column) {
            Cell::Absent => Space::new().width(CELL).into(),
            Cell::Check => center(
                checkbox(who.on())
                    .size(15)
                    .on_toggle(move |on| Message::NotifyCell(category, column, Who::of(on))),
            )
            .into(),
            Cell::Choice => combo(&Who::CHOICES[..], Some(who), move |who| {
                Message::NotifyCell(category, column, who)
            })
            .width(Fill)
            .into(),
        };
        container(content).width(CELL).height(30).padding([0, 4]).center_y(30).into()
    };
    row![
        text(category.label()).size(12).color(theme::TEXT).width(Fill),
        cell(Column::Toast),
        cell(Column::Sound),
    ]
    .align_y(Alignment::Center)
    .into()
}

/// Official: a confirmation over the settings, "Are you sure you want to
/// reset your Notifications Settings back to their default values?" with
/// Reset and Cancel.
pub(super) fn reset_dialog<'a>() -> Element<'a, Message> {
    let close = button(center(icon(Icon::Close, 10, theme::TEXT_SOFT)))
        .width(20)
        .height(20)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::ConfirmReset(false));
    let words = text(
        t!("Are you sure you want to reset your Notifications Settings back to their default values?"),
    )
    .size(12)
    .color(theme::TEXT);
    let reset = button(center(text(t!("Reset")).size(12).font(bold())))
        .width(crate::fit::width(80.0, [t!("Reset")], 12.0, bold()))
        .height(26)
        .padding(0)
        .style(theme::primary)
        .on_press(Message::ConfirmReset(true));
    let cancel = button(center(text(t!("Cancel")).size(12).font(bold())))
        .width(crate::fit::width(80.0, [t!("Cancel")], 12.0, bold()))
        .height(26)
        .padding(0)
        .style(theme::secondary)
        .on_press(Message::ConfirmReset(false));
    let panel = column![
        row![Space::new().width(Fill), close],
        container(words).padding(Padding::new(0.0).left(16).right(16)),
        row![reset, cancel].spacing(8).padding(Padding { top: 14.0, right: 16.0, bottom: 16.0, left: 16.0 }),
    ];
    let panel = container(panel).width(290).padding(Padding::new(0.0).top(4).right(4)).style(|_| {
        iced::widget::container::Style {
            background: Some(CONFIRM_BACK.into()),
            border: Border { color: theme::LINE.get(), width: 1.0, radius: 3.0.into() },
            shadow: Shadow {
                color: Shade::rgba(0, 0, 0, 0.5).get(),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 14.0,
            },
            ..iced::widget::container::Style::default()
        }
    });
    let scrim = container(space()).width(Fill).height(Fill).style(|_| {
        iced::widget::container::Style {
            background: Some(Shade::rgba(0, 0, 0, 0.35).into()),
            border: iced::border::rounded(4),
            ..iced::widget::container::Style::default()
        }
    });
    stack![opaque(mouse_area(scrim).on_press(Message::ConfirmReset(false))), center(opaque(panel))]
        .into()
}
