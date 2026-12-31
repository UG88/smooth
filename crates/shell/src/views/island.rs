//! Extra pages on the detached island. Reuse the shell's existing actions and services.
use super::{bar, home, quick};
use crate::state::*;
use crate::ui::*;
use smooth_core::{date::countdown, i18n::tr, Rect};
use std::{rc::Rc, time::Duration};

pub(super) const NAV: f32 = 46.0;
const ROW: f32 = 44.0;

pub(super) fn nav(ui: &mut Ui, mut a: Rect) {
    use IslandPage::*;
    let items = [("Home", Home), ("Music", Music), ("Clock", Clock), ("Tools", Tools), ("Notes", Notes)].map(|(name, page)| (tr(name).into(), ui.st.island_page == page, Act::IslandPage(page)));
    ui.segments(a.cut_top(36.0), &items);
}

pub(super) fn height(st: &State, ctx: Ctx) -> f32 {
    match st.island_page {
        IslandPage::Home => 0.0,
        IslandPage::Music => 256.0,
        IslandPage::Tools => {
            if quick::brightness(st, ctx).is_some() {
                340.0
            } else {
                292.0
            }
        }
        IslandPage::Notes => 50.0 + ROW * st.jots.as_ref().map_or(0, Vec::len).max(3) as f32,
        IslandPage::Clock => {
            let h = &st.cfg.home;
            let timer = if !h.timer {
                0.0
            } else if st.timer.is_none() {
                106.0
            } else {
                62.0
            };
            let laps = if h.stopwatch { 62.0 + 34.0 * st.watch.laps.len() as f32 } else { 0.0 };
            (timer + laps + ROW * st.snoozed.len() as f32).max(110.0)
        }
    }
}

pub(super) fn panel(ui: &mut Ui, mut a: Rect) {
    let mut total = height(ui.st, ui.ctx);
    if ui.st.island_page == IslandPage::Notes {
        home::add_field(ui, a.cut_top(40.0), Field::Jot, tr("Write a quick note"));
        a.cut_top(10.0);
        total -= 50.0;
    }
    if total > a.h + 0.5 {
        ui.out.body = Some((a, total));
    } else {
        body(ui, a);
    }
}

pub(super) fn body(ui: &mut Ui, a: Rect) {
    match ui.st.island_page {
        IslandPage::Home => {}
        IslandPage::Music => music(ui, a),
        IslandPage::Tools => tools(ui, a),
        IslandPage::Notes => notes(ui, a),
        IslandPage::Clock => clock(ui, a),
    }
}

fn music(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    let r = a.cut_top(116.0);
    if let Some(t) = &st.track {
        home::media(ui, r);
        a.cut_top(10.0);
        let row = a.cut_top(36.0);
        if t.can_seek && t.duration > 0.0 {
            for (cell, offset) in row.columns(2, 8.0).into_iter().zip([-10, 10]) {
                ui.button(cell, None, if offset < 0 { "−10 s" } else { "+10 s" }, Kind::Normal, Act::SkipSeconds(offset));
            }
        } else {
            ui.center(tr("Seeking unavailable in this player"), row, 12.5, 400, ui.c.dim);
        }
    } else {
        ui.empty(r, g::PLAY, tr("Nothing playing"), tr("Start playback in a media app or browser"));
        a.cut_top(46.0);
    }
    a.cut_top(10.0);
    ui.slider(a.cut_top(38.0), if st.sound.muted { 0.0 } else { st.sound.volume }, Some(bar::volume_glyph(st)), tr("Volume"), Slide::Volume);
    a.cut_top(10.0);
    let row = a.cut_top(36.0).columns(2, 8.0);
    ui.button(row[0], Some(bar::volume_glyph(st)), if st.sound.muted { tr("Unmute") } else { tr("Mute") }, Kind::Normal, Act::Mute);
    ui.button(row[1], Some(g::SPEAKER), tr("Sound output"), Kind::Normal, Act::Open(What::Quick(Quick::Sound)));
}

fn notes(ui: &mut Ui, mut a: Rect) {
    let items = ui.st.jots.as_deref().unwrap_or_default();
    if items.is_empty() {
        return ui.empty(a, g::PASTE, tr("Quick notes"), tr("Saved on this PC"));
    }
    for (i, text) in items.iter().enumerate() {
        let mut r = a.cut_top(ROW).inset(0.0, 2.0);
        ui.card(r);
        r = r.inset(8.0, 0.0);
        ui.icon_button(r.cut_right(32.0).center(30.0, 30.0), g::CLOSE, tr("Delete"), Act::DeleteJot(i));
        ui.icon_button(r.cut_right(32.0).center(30.0, 30.0), g::COPY, tr("Copy"), Act::CopyJot(i));
        ui.text(text, r.inset(6.0, 0.0), 13.0, 400, ui.c.text);
    }
}

fn split_time(t: Duration) -> String {
    format!("{}.{:02}", countdown(t.as_secs() as i64), t.subsec_millis() / 10)
}

fn clock(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let h = &st.cfg.home;
    for (i, (_, alarm)) in st.snoozed.iter().enumerate() {
        let mut row = a.cut_top(ROW);
        ui.icon_button(row.cut_right(32.0).center(30.0, 30.0), g::CLOSE, tr("Cancel snooze"), Act::CancelSnooze(i));
        ui.p.icon(g::BELL, row.cut_left(32.0), 15.0, c.accent);
        ui.text(&format!("{} · {}", tr("Snoozed"), alarm.body), row, 13.0, 500, c.text);
    }
    if !h.timer && !h.stopwatch {
        ui.button(a.cut_top(36.0), Some(g::SETTINGS), tr("Timer and stopwatch settings"), Kind::Normal, Act::Open(What::Settings(Page::Home)));
    }
    if h.timer {
        home::timer(ui, a.cut_top(52.0));
        a.cut_top(10.0);
        if st.timer.is_none() {
            for (r, n) in a.cut_top(34.0).columns(4, 8.0).into_iter().zip([1, 3, 10, 30]) {
                ui.button(r, None, &format!("{n} min"), Kind::Normal, Act::Timer(n * 60));
            }
            a.cut_top(10.0);
        }
    }
    if h.stopwatch {
        home::stopwatch(ui, a.cut_top(52.0));
        a.cut_top(10.0);
        for (i, &elapsed) in st.watch.laps.iter().enumerate().rev() {
            let mut r = a.cut_top(34.0).inset(12.0, 0.0);
            let prev = if i == 0 { Duration::ZERO } else { st.watch.laps[i - 1] };
            ui.text(&format!("{} {}", tr("Lap"), i + 1), r.cut_left(100.0), 13.0, 500, c.dim);
            ui.right(&split_time(elapsed), r.cut_right(124.0), 13.0, 600, c.text);
            ui.right(&format!("+{}", split_time(elapsed - prev)), r, 13.0, 400, c.dim);
        }
    }
}

fn tools(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let s = &st.stats;
    let data =
        [("CPU", bar::percent(s.cpu)), ("RAM", if s.mem_total == 0 { "—".into() } else { bar::percent(s.mem_used as f32 / s.mem_total as f32) }), ("↓", bar::speed(s.down)), ("↑", bar::speed(s.up))];
    for (mut r, (name, value)) in a.cut_top(60.0).columns(4, 6.0).into_iter().zip(data) {
        ui.card(r);
        r.cut_top(5.0);
        ui.center(name, r.cut_top(22.0), 12.0, 500, c.dim);
        ui.center(&value, r.cut_top(26.0), 13.0, 600, c.text);
    }
    a.cut_top(10.0);
    let mut row = a.cut_top(46.0);
    ui.toggle(row.cut_right(48.0), st.cfg.alerts.do_not_disturb, tr("Do not disturb"), Act::Set(Rc::new(|c| c.alerts.do_not_disturb ^= true)));
    ui.right(tr("Do not disturb"), row.cut_right(124.0).inset(8.0, 0.0), 13.0, 500, c.text);
    row.cut_right(10.0);
    if let Some(w) = &st.weather {
        let label = format!("{}  {}   {}", bar::sky_glyph(w.sky, w.day), bar::degrees(st, w.temp), tr("Weather"));
        ui.button(row, None, &label, Kind::Normal, Act::Open(What::Weather));
    } else {
        ui.button(row, Some(g::SUN), tr("Set up weather"), Kind::Normal, Act::Open(What::Settings(Page::Feeds)));
    }
    a.cut_top(10.0);
    if let Some(screen) = quick::brightness(st, ui.ctx) {
        ui.slider(a.cut_top(38.0), screen.level, Some(g::SUN), tr("Brightness"), Slide::Brightness(screen.monitor));
        a.cut_top(10.0);
    }
    let wired = st.net.primary == smooth_platform::net::Transport::Ethernet;
    let cells = a.cut_top(36.0).columns(if wired { 3 } else { 2 }, 8.0);
    if wired {
        ui.button(cells[0], Some(g::ETHERNET), "Ethernet", Kind::Normal, Act::Url(quick::ETHERNET_SETTINGS.into()));
    }
    ui.button(cells[cells.len() - 2], Some(quick::wifi_status(&st.net).1), "Wi-Fi", Kind::Normal, Act::Open(What::Quick(Quick::Wifi)));
    ui.button(cells[cells.len() - 1], Some(g::BLUETOOTH), "Bluetooth", Kind::Normal, Act::Open(What::Quick(Quick::Bluetooth)));
    a.cut_top(6.0);
    for [(left, l, la), (right, r, ra)] in [
        [(g::PICTURE, tr("Screenshot"), Act::Url("ms-screenclip:".into())), (g::PICKER, tr("Colour picker"), Act::ColorPicker)],
        [(g::LEAF, tr("Power"), Act::Open(What::Quick(Quick::Power))), (g::NIGHT, tr("Night light"), Act::Url("ms-settings:nightlight".into()))],
        [(g::CAST, tr("Cast"), Act::Url("ms-settings-connectabledevices:devicediscovery".into())), (g::ACCESS, tr("Accessibility"), Act::Url("ms-settings:easeofaccess".into()))],
    ] {
        let cells = a.cut_top(36.0).columns(2, 8.0);
        ui.button(cells[0], Some(left), l, Kind::Normal, la);
        ui.button(cells[1], Some(right), r, Kind::Normal, ra);
        a.cut_top(6.0);
    }
}
