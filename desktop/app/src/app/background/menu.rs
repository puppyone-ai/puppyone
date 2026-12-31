//! The system menu's rows, in the order they matter: who waits for the user,
//! what is new, who is at work, the computers, then the application itself.
//! The number beside the icon is the number of chats in the first two groups.
use super::overview::{Chat, Device, Overview};
use crate::{
    app::sessions::Mark,
    features::computers::{self, LocalServerStatus},
    localization::{t as tr, tf},
    platform::tray::{Action, DeviceAction, Glyph, Item, Menu, Row, Then},
};
use std::cmp::Reverse;

/// Rows a group shows before "3 more".
const WANTED: usize = 8;
const WORKING: usize = 5;
/// A menu is as wide as its longest row. In the width of a Latin letter.
const TITLE_WIDTH: usize = 44;

/// How other computers reach this one, as its Server tells it.
#[derive(Clone, Copy, Default)]
pub(super) struct Access<'a> {
    pub status: Option<&'a LocalServerStatus>,
    pub may_share: bool,
}

impl Access<'_> {
    fn away(self) -> bool {
        !self
            .status
            .is_some_and(|s| !s.paused && matches!(s.state.as_str(), "online" | "off"))
    }

    fn text(self) -> &'static str {
        self.status.map_or_else(
            || tr("hosts.settings.statusUnavailable"),
            |s| computers::connection_status(Some(s)),
        )
    }

    /// The row that pauses or resumes it, when either is possible.
    fn switch(self) -> Option<Item> {
        let status = self.status?;
        let (label, symbol, pause) = if status.paused {
            self.may_share
                .then_some(("native.tray.resume", "play.circle", false))?
        } else {
            matches!(status.state.as_str(), "online" | "connecting" | "offline")
                .then_some(("native.tray.pause", "pause.circle", true))?
        };
        Some(Item::new(tr(label), Then::Do(Action::Pause(pause))).symbol(symbol))
    }
}

pub(super) fn menu(
    overview: &Overview,
    access: Access<'_>,
    picture: &mut dyn FnMut(&str) -> Option<Glyph>,
) -> Menu {
    let group = |marks: &[Mark]| {
        let mut chats: Vec<_> = overview
            .chats
            .iter()
            .filter(|c| marks.contains(&c.mark))
            .collect();
        chats.sort_by_key(|c| (Reverse(c.mark), Reverse(c.updated_at_ms)));
        chats
    };
    // One that broke off waits for the user like one that asks.
    let waiting = group(&[Mark::Waiting, Mark::Failed]);
    let replies = group(&[Mark::Unread]);
    let working = group(&[Mark::Running]);
    let count = waiting.len() + replies.len();

    let mut rows = Vec::new();
    for (heading, chats, most) in [
        ("ade.computers.waiting", waiting, WANTED),
        ("native.tray.replies", replies, WANTED),
        ("cloud.presence.working", working, WORKING),
    ] {
        if chats.is_empty() {
            continue;
        }
        rows.push(Row::Heading(tr(heading).into()));
        rows.extend(chats.iter().take(most).map(|c| chat(c, picture).into()));
        if let Some(more) = chats.len().checked_sub(most).filter(|n| *n > 0) {
            let more = tf(
                "puppytwo.sidebar.showMoreCount",
                &[("count", more.into())],
            );
            rows.push(
                Item::new(more, Then::Do(Action::Open))
                    .symbol("ellipsis")
                    .into(),
            );
        }
    }

    rows.push(Row::Heading(tr("native.tray.devices").into()));
    for d in &overview.devices {
        rows.push(device(d, access).into());
        if d.machine.is_local() && overview.phone {
            // It is only ever looked at, so it opens without a menu of its own.
            rows.push(
                Item::new("iPhone", Then::Do(Action::Phone))
                    .symbol("iphone")
                    .into(),
            );
        }
    }

    rows.extend([
        Row::Separator,
        Item::new(tr("puppytwo.sidebar.newChat"), Then::Do(Action::NewChat))
            .symbol("square.and.pencil")
            .key("n")
            .into(),
        Item::new(tr("native.tray.open"), Then::Do(Action::Open))
            .symbol("macwindow")
            .into(),
        Item::new(
            format!("{}…", tr("puppytwo.inspector.settings")),
            Then::Do(Action::Settings),
        )
        .symbol("gearshape")
        .key(",")
        .into(),
        Row::Separator,
        Item::new(
            tf("native.menu.quit", &[("app", "PuppyOne".into())]),
            Then::Do(Action::Quit),
        )
        .symbol("power")
        .key("q")
        .into(),
    ]);
    if access.status.is_some() {
        rows.push(
            Item::new(
                format!("{}…", tr("native.tray.stop")),
                Then::Do(Action::StopAndQuit),
            )
            .symbol("power")
            .key("q")
            .alternate()
            .into(),
        );
    }

    let mut tooltip = String::from("PuppyOne");
    if count > 0 {
        tooltip += " · ";
        tooltip += &tf("native.tray.new", &[("count", count.into())]);
    }
    if access.away() {
        tooltip += " · ";
        tooltip += access.text();
    }
    Menu {
        tooltip,
        count,
        away: access.away(),
        rows,
    }
}

fn chat(chat: &Chat, picture: &mut dyn FnMut(&str) -> Option<Glyph>) -> Item {
    let glyph = chat
        .agent
        .as_deref()
        .and_then(picture)
        .unwrap_or(Glyph::Symbol("bubble.left"));
    Item::new(short(&chat.title), Then::Do(Action::Chat(chat.card.clone())))
        .detail(short(&chat.place))
        .glyph(Some(glyph))
}

fn device(device: &Device, access: Access<'_>) -> Item {
    let local = device.machine.is_local();
    let ask = |action| Then::Do(Action::Device(device.key.clone(), action));
    let mut rows = Vec::new();
    if device.chat {
        rows.push(
            Item::new(
                tr("puppytwo.sidebar.newChat"),
                ask(DeviceAction::NewChat),
            )
            .symbol("square.and.pencil")
            .into(),
        );
    }
    if device.screen {
        rows.push(
            Item::new(tr("ade.iphone.view"), ask(DeviceAction::Screen))
                .symbol("display")
                .into(),
        );
    }
    if device.files {
        rows.push(
            Item::new(tr("puppytwo.computer.openFiles"), ask(DeviceAction::Files))
                .symbol("folder")
                .into(),
        );
    }
    if let Some(switch) = local.then(|| access.switch()).flatten() {
        rows.extend([Row::Separator, switch.into()]);
    }
    let note = if !local {
        device.note
    } else if access.status.is_some_and(|s| s.screen_viewing) {
        // Someone looks at this screen now. That must never go unsaid.
        Some(tr("native.tray.screen"))
    } else {
        access.away().then(|| access.text())
    };
    let then = if device.reachable && !rows.is_empty() {
        Then::Open(rows)
    } else {
        Then::Nothing
    };
    let symbol = match (&device.machine, device.system.as_deref()) {
        (machine, _) if machine.is_cloud() => "cloud",
        (_, Some("darwin")) => "laptopcomputer",
        _ => "pc",
    };
    let mut item = Item::new(short(&device.name), then).symbol(symbol);
    item.detail = note.map(str::to_owned);
    item
}

/// One line, cut where a menu would grow too wide.
fn short(text: &str) -> String {
    let mut line = String::new();
    let mut width = 0;
    for word in text.split_whitespace() {
        if !line.is_empty() {
            line.push(' ');
            width += 1;
        }
        for c in word.chars() {
            // Chinese, Japanese, Korean and emoji take two columns.
            width += if c >= '\u{2e80}' { 2 } else { 1 };
            if width > TITLE_WIDTH {
                line.truncate(line.trim_end().len());
                line.push('…');
                return line;
            }
            line.push(c);
        }
    }
    line
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/background/menu.rs"]
mod unit_tests;
