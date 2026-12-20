// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings › Safety: how games are started, in the client's language, and
//! the account safety guide, which is `docs/ACCOUNT-SAFETY.md` as it was when
//! this openbnet was built. Not in the official client.

use super::icons::{Icon, icon};
use super::settings::{line, section};
use super::{bold, semibold};
use crate::app::{App, Message};
use crate::theme;

use iced::widget::markdown::{self, HeadingLevel, Item, Text, Uri};
use iced::widget::{button, column, container, rich_text, row, text};
use iced::{Alignment, Element, Fill, Font, Padding};

const GUIDE: &str = include_str!("../../../../docs/ACCOUNT-SAFETY.md");
const ONLY_ENGLISH: &str = mark!("The guide is only available in English.");
const SIZE: f32 = 12.0;

/// The short version, above everything else. `docs/ACCOUNT-SAFETY.md` begins
/// with the same, which the guide below leaves out.
const TLDR_HEADING: &str = mark!("TLDR (Too Long, Didn't Read) important bits:");
/// With `**` around what is bold.
const TLDR: &str = mark!(
    "The way the official client uses Battle.net services is it sends an official client ID \
    and application name with its request to the login server along with the associated \
    account. The login server then grants a game launch token which is used to launch the \
    game. The social services work the same way to grant access to social features. **The \
    risk involved** is that our requests don't include the official client's ID or \
    version, so the login server can tell that a different application is making the \
    request for the account. Since it can see us, it knows we are a 3rd party application. \
    That being said, currently it has no problem giving game launch tokens to 3rd party \
    applications, given a valid account with a valid game license is being used."
);
/// The heading of that section in the guide.
const TLDR_IN_GUIDE: &str = "## TLDR";

/// A stretch of the guide.
#[derive(Debug)]
pub enum Part {
    Text(Vec<Item>),
    /// The heading's cells, then those of each row. iced's own table does not
    /// wrap what is too wide.
    Table(Vec<Vec<Vec<Item>>>),
}

/// The guide without its title, which the page has in its place.
pub fn guide() -> Vec<Part> {
    let body = GUIDE.split_once('\n').map_or(GUIDE, |(_, body)| body);
    parts(&without_tldr(body))
}

/// `body` without its TLDR section, which the page shows in its language.
fn without_tldr(body: &str) -> String {
    let Some(start) = body.find(TLDR_IN_GUIDE) else { return body.to_owned() };
    let rest = &body[start + TLDR_IN_GUIDE.len()..];
    let end = rest.find("\n#").map_or(body.len(), |at| start + TLDR_IN_GUIDE.len() + at + 1);
    format!("{}{}", &body[..start], &body[end..])
}

fn parts(body: &str) -> Vec<Part> {
    let lines: Vec<&str> = body.lines().collect();
    lines
        .chunk_by(|one, next| one.starts_with('|') == next.starts_with('|'))
        .map(|lines| {
            if !lines[0].starts_with('|') {
                return Part::Text(markdown::parse(&lines.join("\n")).collect());
            }
            let rows = lines.iter().filter(|line| !line.starts_with("| --"));
            Part::Table(rows.map(|line| cells(line)).collect())
        })
        .collect()
}

fn cells(line: &str) -> Vec<Vec<Item>> {
    let inside = line.trim().trim_start_matches('|').trim_end_matches('|');
    inside.split('|').map(|cell| markdown::parse(cell.trim()).collect()).collect()
}

/// Where a link of the guide leads: those within it and to the documents
/// beside it are only on the web.
pub fn address(link: &str) -> String {
    let guide = crate::setup::SAFETY;
    if link.starts_with('#') {
        format!("{guide}{link}")
    } else if link.contains("://") {
        link.to_owned()
    } else {
        let folder = guide.rsplit_once('/').map_or(guide, |(folder, _)| folder);
        format!("{folder}/{link}")
    }
}

/// What Play does, and what signing in adds to it: the same as in
/// `docs/ACCOUNT-SAFETY.md`, shorter. `openbnet_runner` and
/// `openbnet-gamelogin` do it; keep the three alike.
const HOW_GAMES_START: [&str; 5] = [
    mark!("Every game starts through umu and Proton, with the game's own unmodified program. That is \
           the same with and without auto-login."),
    mark!("With Battle.net services disabled, the game gets only the launch arguments that you added \
           yourself. With them enabled, it also gets those from Blizzard's own configuration for it, \
           if there are any."),
    mark!("With auto-login, it gets the same arguments and -uid with the code of the game's version. \
           World of Warcraft also gets -launcherlogin. The official app adds these too."),
    mark!("Before that, a small helper program puts a sign-in token for this one start into the \
           Windows registry of the game's Proton prefix, encrypted, where the game looks for it. \
           The token is deleted when the game ends."),
    mark!("Nothing is injected into the game, and neither its program nor its files are changed to \
           sign you in."),
];

fn how_games_start<'a>() -> Element<'a, Message> {
    let points = HOW_GAMES_START.into_iter().map(|words| {
        row![
            text("•").size(12).color(theme::TEXT_MUTED),
            text(crate::tr::text(words)).size(12).color(theme::TEXT_SOFT).width(Fill),
        ]
        .spacing(8)
        .into()
    });
    column![section(t!("How Games Are Started")), column(points).spacing(6)].spacing(10).into()
}

struct Viewer;

impl<'a> markdown::Viewer<'a, Message> for Viewer {
    fn on_link_click(url: Uri) -> Message {
        Message::SafetyLink(url)
    }

    fn heading(
        &self,
        settings: markdown::Settings,
        level: &'a HeadingLevel,
        words: &'a Text,
        _index: usize,
    ) -> Element<'a, Message> {
        let (size, color, above) = match level {
            HeadingLevel::H1 | HeadingLevel::H2 => (15.0, theme::TEXT, 12.0),
            _ => (13.0, theme::TEXT_SOFT, 6.0),
        };
        let style = markdown::Style { font: bold(), ..settings.style };
        let words = rich_text(words.spans(style)).size(size).color(color);
        container(words.on_link_click(Self::on_link_click)).padding(Padding::ZERO.top(above)).into()
    }
}

/// All columns are as wide, and what is in them wraps.
fn table(rows: &[Vec<Vec<Item>>], settings: markdown::Settings) -> Element<'_, Message> {
    let mut table = column![].spacing(7);
    for (index, cells) in rows.iter().enumerate() {
        let mut settings = settings;
        if index == 0 {
            settings.style.font = bold();
        } else {
            table = table.push(line());
        }
        let cells = cells.iter().map(|cell| {
            container(markdown::view_with(cell, settings, &Viewer)).width(Fill).into()
        });
        table = table.push(row(cells).spacing(12));
    }
    table.push(line()).into()
}

fn tldr<'a>() -> Element<'a, Message> {
    // Every other stretch is bold.
    let spans = crate::tr::text(TLDR).split("**").enumerate().map(|(index, words)| {
        let span = iced::widget::span::<Message, Font>(words);
        if index % 2 == 1 { span.font(bold()).color(theme::TEXT) } else { span }
    });
    let words = rich_text(spans.collect::<Vec<_>>()).size(SIZE).color(theme::TEXT_SOFT);
    column![section(crate::tr::text(TLDR_HEADING)), words].spacing(10).into()
}

pub(super) fn page(app: &App) -> Element<'_, Message> {
    let mut style = markdown::Style::from(&theme::theme());
    style.font = Font::DEFAULT;
    style.link_color = theme::ACCENT_HOVER.into();
    style.inline_code_color = theme::TEXT.into();
    style.inline_code_highlight.background = iced::Color::from(theme::PANEL_RAISED).into();
    let settings = markdown::Settings::with_text_size(SIZE, style);
    let settings = markdown::Settings { code_size: 11.0.into(), ..settings };
    let online = button(
        row![text(t!("Open in browser")).size(12).font(bold()), icon(Icon::External, 10, theme::TEXT_SOFT)]
            .spacing(6)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .style(theme::link)
    .on_press(Message::Setup(crate::setup::Event::Safety));
    let heading = row![container(section(t!("Account Safety Guide"))).width(Fill), online]
        .align_y(Alignment::Center);
    // Only in the other languages.
    let in_english = crate::tr::known(ONLY_ENGLISH)
        .map(|words| text(words).size(12).font(semibold()).color(theme::TEXT_MUTED));
    let guide = column(app.safety_guide.iter().map(|part| match part {
        Part::Text(items) => markdown::view_with(items, settings, &Viewer),
        Part::Table(rows) => table(rows, settings),
    }))
    .spacing(12);
    let guide = container(guide)
        .style(|_| container::Style { text_color: Some(theme::TEXT_SOFT.into()), ..Default::default() });
    column![tldr(), how_games_start(), container(heading).padding(Padding::ZERO.top(12)), in_english, guide]
        .spacing(12)
        .padding(Padding::new(0.0).top(12))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guide_leaves_out_its_tldr_which_the_page_has() {
        assert!(GUIDE.contains(TLDR_IN_GUIDE) && GUIDE.contains("The risk involved"));
        let body = without_tldr(GUIDE);
        assert!(!body.contains(TLDR_IN_GUIDE) && !body.contains("The risk involved"));
        assert!(body.contains("## In short"));
        assert_eq!(without_tldr("# A\n## B\nb\n"), "# A\n## B\nb\n");
    }

    #[test]
    fn the_guide_has_its_tables_whole() {
        let tables: Vec<_> = guide()
            .into_iter()
            .filter_map(|part| match part {
                Part::Table(rows) => Some(rows),
                Part::Text(items) => {
                    assert!(!items.iter().any(|item| matches!(item, Item::Table { .. })));
                    None
                }
            })
            .collect();
        assert!(tables.len() >= 3);
        for rows in tables {
            assert!(rows.len() > 1);
            assert!(rows.iter().all(|cells| cells.len() == rows[0].len()), "{rows:?}");
        }
    }
}
