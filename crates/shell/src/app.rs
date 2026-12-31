//! The program: one thread that waits, hears what happened, changes the state and repaints
//! what the change touched. Between events it sleeps.
use crate::icons::FACE;
use crate::jobs::{self, Link, Loader, Msg};
use crate::overlay::{in_the_middle, Overlay, Panel, Scene, Shown, Side, Slot};
use crate::sounds::Cue;
use crate::state::*;
use crate::surface::{Place, Poke, LEAP};
use crate::update::Answer;
use crate::views::topic;
use crate::win::{self, Call, Ev};
use smooth_compose::{Bitmap, Gfx};
use smooth_core::agents::{Agent, Phase};
use smooth_core::color::{Color, Palette};
use smooth_core::config::{Agents, Config, Edge, Glass, Hide, Island, Lang, MotionSpeed, MotionStyle, Seat, Theme};
use smooth_core::edit::TextBox;
use smooth_core::i18n::tr;
use smooth_core::release::{Memory, News, Version};
use smooth_core::stash::StashKind;
use smooth_core::store::{self, KeptTimer};
use smooth_core::usage::{self, Turn};
use smooth_core::{rect, Rect};
use smooth_motion::{Motion, Speed, Style};
use smooth_platform as os;
use smooth_platform::{audio, keys, media, net, notify, power, taskbar, tray, util, wins};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Things that happen at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    Alarm,
    Snooze,
    Minute,
    Second,
    Stats,
    /// Something the pill shows has run out.
    Pill,
    Windows,
    /// Is anything covering a screen?
    Look,
    Cover,
    Tip,
    /// The pointer left a preview.
    Unhover,
    /// Nothing has come of what was started.
    Passing,
    /// Put what was chosen where the user was writing.
    Paste,
    /// The picture of a screenshot reaches the pill.
    Land,
    /// What is being dragged hangs straight again.
    Level,
    Reveal,
    EdgeCheck,
    SnipDismiss,
    /// Is the window on the pointer still wanted there?
    Haul,
    /// Icons of what is being started hop again.
    Hop,
    Switcher,
    Files,
    Towns,
    Rescan,
    WifiResults,
    Weather,
    Calendars,
    CalendarPage,
    Github,
    Limits,
    Agents,
    /// Is there a new version?
    Update,
    /// What an update has left behind can go.
    Clean,
    Save,
    Restyle,
    Display,
    Trim,
    /// The second click of a double click on a tray icon did not come.
    TrayClick,
    /// Check whether the other process is still tracking its tray menu.
    TrayMenu,
    LateTrayMenu,
}

/// After this many failures the taskbar comes back while we keep trying.
const GIVE_BACK: u32 = 3;
/// How long a login code is offered.
const CODE: Duration = Duration::from_secs(45);
/// How often to look for a new version, in milliseconds.
const LOOK: u64 = 6 * 60 * 60_000;

/// What must be written to disk.
#[derive(Default)]
pub struct Unsaved {
    pub config: bool,
    pub todos: bool,
    pub jots: bool,
    pub own: bool,
    pub stash: bool,
    pub screen: bool,
}

/// Something is being started. Until its window comes, the keyboard stays where it was, and that may be
/// with us. Windows lets the new window have it only sometimes: not after the next key, and that is
/// already the release of Enter; and not if a program hands the work to a copy that is running, as browsers do.
struct Passing {
    /// Who had the keyboard at the start, and who gets it back if nothing comes.
    holder: isize,
    before: isize,
    /// The windows that were open then.
    known: Vec<isize>,
}

pub struct TrayMenu {
    owner: u32,
    icon: (isize, u32),
    watch: tray::MenuWatch,
    lifetime: MenuLifetime,
    popup: Option<tray::Popup>,
    shortcut: Option<win::MenuCopyKey>,
}

impl TrayMenu {
    fn new(owner: u32, icon: &tray::Icon) -> Self {
        let mut lifetime = MenuLifetime::new(Instant::now());
        if wins::is_shell(owner) {
            // Explorer can take several seconds to enumerate removable drives.
            lifetime.timeout = Duration::from_secs(10);
        }
        Self { owner, icon: (icon.hwnd, icon.uid), watch: tray::MenuWatch::new(owner, icon.hwnd), lifetime, popup: None, shortcut: None }
    }

    fn has_focus(&self) -> bool {
        let pid = wins::pid(util::hwnd(wins::foreground()));
        pid == self.owner || pid == std::process::id()
    }
}

/// App menus may appear asynchronously and briefly disappear while switching
/// submenus. Never take the keyboard back just because a timer elapsed.
struct MenuLifetime {
    started: Instant,
    timeout: Duration,
    last_open: Option<Instant>,
}

impl MenuLifetime {
    fn new(started: Instant) -> Self {
        Self { started, timeout: Duration::from_millis(1500), last_open: None }
    }

    fn waiting(&mut self, open: bool, now: Instant) -> bool {
        if open {
            self.last_open = Some(now);
        }
        match self.last_open {
            Some(last) => now.duration_since(last) < Duration::from_millis(150),
            None => now.duration_since(self.started) < self.timeout,
        }
    }
}

#[test]
fn delayed_tray_menus_survive_submenu_changes_and_end_cleanly() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut menu = MenuLifetime::new(start);
    assert!(menu.waiting(false, at(450)));
    assert!(menu.waiting(true, at(650)));
    assert!(menu.waiting(true, at(6000)));
    assert!(menu.waiting(false, at(6080)));
    assert!(menu.waiting(true, at(6100)));
    assert!(!menu.waiting(false, at(6260)));
    assert!(!MenuLifetime::new(start).waiting(false, at(1600)));
    let mut usb = MenuLifetime { timeout: Duration::from_secs(10), ..MenuLifetime::new(start) };
    assert!(usb.waiting(false, at(5300)));
    assert!(usb.waiting(true, at(5900)));
    assert!(!usb.waiting(false, at(6100)));
}

#[cfg(test)]
pub(crate) fn trial_app() -> Result<(windows::System::DispatcherQueueController, App)> {
    assert!(std::env::var_os("SMOOTH_HOME").is_some() && util::data_dir().read_dir().unwrap().next().is_none());
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
    let queue =
        unsafe { CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })? };
    unsafe { windows::Win32::System::Ole::OleInitialize(None)? };
    let a = App::new(Run { trial: true, hands_off: true, screens: 1, ..Default::default() })?;
    win::visible(a.screens[0].input, false);
    win::visible(a.screens[0].show, false);
    Ok((queue, a))
}

#[test]
#[ignore = "uses the Windows compositor, run separately with a fresh empty SMOOTH_HOME"]
fn dynamic_island_hover_click_and_disable() -> Result<()> {
    let (_queue, mut a) = trial_app()?;
    // Destroy native windows before the thread-local Windows event queue, even on failure.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check_island(&mut a)));
    a.screens.clear();
    win::destroy(a.host);
    result.unwrap_or_else(|p| std::panic::resume_unwind(p))
}

#[cfg(test)]
fn check_island(a: &mut App) -> Result<()> {
    use crate::win::Button;
    let h = a.screens[0].input;
    let monitor = a.screens[0].m.id;
    let slot = Slot::Bar(Island::Pill);
    let draw = |a: &mut App| -> Result<()> {
        a.aside();
        a.screens[0].refresh(&a.st, a.motion, &a.shown, topic::ALL)?;
        a.check_focus();
        Ok(())
    };
    let pill = |a: &App| a.screens[0].island(Island::Pill).unwrap();
    let click = |a: &mut App, x: f32, y: f32| {
        let k = a.screens[0].scale;
        let (x, y) = ((x * k).round() as i32, (y * k).round() as i32);
        a.input(Ev::Press(h, Button::Left, x, y));
        a.input(Ev::Release(h, Button::Left, x, y));
    };
    a.st.cfg.bar.hide = Hide::Always;
    a.last = (a.screens[0].m.x + a.screens[0].m.w / 2, a.screens[0].m.y + 20);
    a.screens[0].slim_island = true;
    // This trial runs alongside the real desktop. Simulate both window states explicitly.
    a.covered = vec![monitor];
    draw(a)?;
    assert_eq!(a.screens[0].side, Side::Gone);
    a.covered.clear();
    draw(a)?;
    assert_eq!(a.screens[0].side, Side::Pill);
    let r = pill(a);
    assert_eq!(r.h, 12.0);
    assert!(a.screens[0].hit(&a.st, r.cx(), 200.0).is_none());
    a.point(0, Some((r.cx(), r.cy())));
    assert!(a.waiting(Tick::Tip));
    a.point(0, None);
    assert!(!a.waiting(Tick::Tip));
    a.point(0, Some((r.cx(), r.cy())));
    a.cancel(Tick::Tip);
    a.tick(Tick::Tip);
    draw(a)?;
    assert!(a.soft && a.is_open(&What::Home, monitor));
    assert_eq!(a.screens[0].side, Side::Pill);
    assert!(pill(a).contains(r.cx(), r.cy()));
    a.point(0, None);
    assert!(a.waiting(Tick::Unhover));
    a.cancel(Tick::Unhover);
    a.tick(Tick::Unhover);
    draw(a)?;
    assert!(a.panel().is_none());
    a.point(0, Some((r.cx(), r.cy())));
    a.cancel(Tick::Tip);
    a.tick(Tick::Tip);
    draw(a)?;
    let home = pill(a);
    click(a, home.x + 40.0, home.y + 32.0);
    a.point(0, None);
    assert!(!a.soft && !a.waiting(Tick::Unhover) && a.is_open(&What::Home, monitor));
    let watch_button = |a: &App, reset: bool| {
        a.screens[0]
            .surface(slot)
            .unwrap()
            .page
            .order()
            .into_iter()
            .find_map(|p| {
                let (s, r) = a.screens[0].spot(slot, p)?;
                (if reset { matches!(s.act, Act::WatchReset) } else { matches!(s.act, Act::WatchToggle) }).then_some(r)
            })
            .unwrap()
    };
    for reset in [false, false, true] {
        let control = watch_button(a, reset);
        click(a, control.cx(), control.cy());
        draw(a)?;
        if reset {
            assert!(a.st.watch.saved.is_zero() && a.st.watch.since.is_none());
        } else if a.st.watch.saved.is_zero() {
            assert_eq!(a.st.pill(), Pill::Stopwatch);
        } else {
            assert!(a.st.watch.since.is_none());
        }
    }
    let hit = |a: &mut App, want: fn(&Act) -> bool| -> Result<()> {
        draw(a)?;
        let screen = &a.screens[0];
        let target = screen
            .surface(slot)
            .unwrap()
            .page
            .order()
            .into_iter()
            .find_map(|p| {
                let (s, r) = screen.spot(slot, p)?;
                want(&s.act).then_some(r)
            })
            .expect("island control");
        click(a, target.cx(), target.cy());
        draw(a)
    };
    hit(a, |x| matches!(x, Act::IslandPage(IslandPage::Notes)))?;
    hit(a, |x| matches!(x, Act::Field(Field::Jot)))?;
    for ch in "Test 12:30".chars() {
        a.input(Ev::Char(ch));
    }
    hit(a, |x| matches!(x, Act::Submit(Field::Jot)))?;
    a.save();
    assert_eq!(store::load::<Vec<String>>(&file("quick-notes.json")), ["Test 12:30"]);
    hit(a, |x| matches!(x, Act::DeleteJot(0)))?;
    a.save();
    assert!(store::load::<Vec<String>>(&file("quick-notes.json")).is_empty());
    hit(a, |x| matches!(x, Act::IslandPage(IslandPage::Tools)))?;
    a.demand();
    assert!(a.waiting(Tick::Stats));
    hit(a, |x| matches!(x, Act::IslandPage(IslandPage::Clock)))?;
    a.demand();
    assert!(!a.waiting(Tick::Stats));
    hit(a, |x| matches!(x, Act::WatchToggle))?;
    hit(a, |x| matches!(x, Act::Lap))?;
    hit(a, |x| matches!(x, Act::WatchToggle))?;
    assert_eq!(a.st.watch.laps.len(), 1);
    hit(a, |x| matches!(x, Act::WatchReset))?;
    assert!(a.st.watch.laps.is_empty());
    hit(a, |x| matches!(x, Act::Timer(60)))?;
    assert_eq!(a.st.timer.as_ref().unwrap().total, 60);
    a.st.timer.as_mut().unwrap().ends = Instant::now();
    a.tick(Tick::Second);
    assert!(a.waiting(Tick::Alarm));
    hit(a, |x| matches!(x, Act::Alarm(true)))?;
    assert!(a.waiting(Tick::Snooze));
    hit(a, |x| matches!(x, Act::CancelSnooze(0)))?;
    assert!(!a.waiting(Tick::Snooze));
    // Keep synthetic transport commands away from the user's player.
    let (sender, receiver) = std::sync::mpsc::channel();
    let _service = std::mem::replace(&mut a.to.media, sender);
    a.st.track = Some(media::Track {
        app: "Test".into(),
        title: "Sample".into(),
        artist: String::new(),
        cover: None,
        playing: false,
        position: 4.0,
        duration: 13.0,
        at: Instant::now(),
        can_next: true,
        can_prev: true,
        can_seek: true,
        sources: 2,
    });
    hit(a, |x| matches!(x, Act::IslandPage(IslandPage::Music)))?;
    hit(a, |x| matches!(x, Act::SkipSeconds(10)))?;
    assert_eq!(receiver.try_recv(), Ok(media::Cmd::Seek(13.0)));
    hit(a, |x| matches!(x, Act::SkipSeconds(-10)))?;
    assert_eq!(receiver.try_recv(), Ok(media::Cmd::Seek(3.0)));
    a.close(false);
    hit(a, |x| matches!(x, Act::Media(media::Cmd::Toggle)))?;
    assert_eq!(receiver.try_recv(), Ok(media::Cmd::Toggle));
    assert!(a.panel().is_none() && a.st.track.as_ref().unwrap().playing);
    assert!(!a.waiting(Tick::Tip), "resume opened Home without pointer movement");
    let pause_visible = |a: &App| a.screens[0].surface(slot).unwrap().page.pause_visible();
    for skip in [true, false] {
        let track = a.st.track.as_mut().unwrap();
        track.can_prev = skip;
        track.can_next = skip;
        a.point(0, None);
        draw(a)?;
        let playing = pill(a);
        assert!(a.screens[0].has_wave() && !pause_visible(a));
        let page = &a.screens[0].surface(slot).unwrap().page;
        let index = page.out.wave_pause.expect("playing wave is a button");
        let (spot, button) = a.screens[0].spot(slot, crate::surface::Place::Chrome(index)).unwrap();
        assert!(matches!(spot.act, Act::Media(media::Cmd::Toggle)));
        let wave = page.out.wave.unwrap().0;
        assert!(button.contains(playing.x + wave.cx(), playing.y + wave.cy()));
        a.point(0, Some((playing.x + 16.0, playing.cy())));
        assert!(a.waiting(Tick::Tip));
        a.point(0, Some((button.cx(), button.cy())));
        assert!(!a.waiting(Tick::Tip) && pause_visible(a));
        draw(a)?;
        assert!(a.screens[0].has_wave() && pause_visible(a) && a.panel().is_none());
        assert_eq!(pill(a), playing);
        a.point(0, None);
        assert!(!pause_visible(a) && a.screens[0].has_wave());
        click(a, button.cx(), button.cy());
        draw(a)?;
        assert_eq!(receiver.try_recv(), Ok(media::Cmd::Toggle));
        assert!(!a.screens[0].has_wave() && !a.st.track.as_ref().unwrap().playing);
        hit(a, |x| matches!(x, Act::Media(media::Cmd::Toggle)))?;
        assert_eq!(receiver.try_recv(), Ok(media::Cmd::Toggle));
        assert!(a.screens[0].has_wave() && !a.waiting(Tick::Tip));
    }
    a.st.track.as_mut().unwrap().can_next = true;
    hit(a, |x| matches!(x, Act::Media(media::Cmd::Next)))?;
    assert_eq!(receiver.try_recv(), Ok(media::Cmd::Next));
    a.st.track = None;
    a.open(What::Home, Some(monitor), None);
    draw(a)?;
    let event = store::OwnEvent { title: "Sample reminder".into(), start: a.st.today().at(600) };
    a.st.now = event.start;
    a.st.own.push(event);
    a.event_reminder();
    assert_eq!(a.st.pill(), Pill::Alarm);
    a.finish_alarm(true);
    assert!(a.waiting(Tick::Snooze) && !a.waiting(Tick::Alarm));
    assert!(a.st.snoozed[0].0.duration_since(Instant::now()).as_secs() >= 299);
    a.st.snoozed[0].0 = Instant::now();
    a.tick(Tick::Snooze);
    assert_eq!(a.st.alarm.as_ref().unwrap().cue, Cue::Event);
    a.tick(Tick::Alarm);
    a.event_reminder();
    assert!(a.st.alarm.is_none() && !a.waiting(Tick::Snooze));
    let quick = a.screens[0]
        .surface(slot)
        .unwrap()
        .page
        .order()
        .into_iter()
        .find_map(|p| {
            let (s, r) = a.screens[0].spot(slot, p)?;
            matches!(s.act, Act::Open(What::Quick(Quick::Main))).then_some(r)
        })
        .unwrap();
    click(a, quick.cx(), quick.cy());
    draw(a)?;
    assert!(a.is_open(&What::Quick(Quick::Main), monitor));
    a.close(false);
    a.point(0, None);
    a.st.cfg.bar.island_hover = false;
    draw(a)?;
    a.point(0, Some((r.cx(), r.cy())));
    assert!(!a.waiting(Tick::Tip));
    click(a, r.cx(), r.cy());
    assert!(a.is_open(&What::Home, monitor) && !a.soft);
    a.close(false);
    a.point(0, None);
    a.st.cfg.bar.island_hover = true;
    a.st.cfg.bar.hide = Hide::Never;
    draw(a)?;
    a.point(0, Some((r.cx(), r.cy())));
    assert!(a.waiting(Tick::Tip));
    a.set(|c| c.bar.dynamic_island = false);
    a.covered.clear();
    draw(a)?;
    assert!(!a.waiting(Tick::Tip) && !a.screens[0].slim_island);
    let docked = pill(a);
    assert_eq!(a.screens[0].side, Side::Here, "covered: {}", a.covered.contains(&monitor));
    assert!(matches!(a.screens[0].hit(&a.st, docked.cx(), docked.cy()), Some((Slot::Bar(Island::Pill), Some(_)))));
    assert!(docked.y > home.y + 100.0);
    assert!(a.screens[0].hit(&a.st, r.cx(), r.cy()).is_none());
    a.point(0, Some((docked.cx(), docked.cy())));
    a.show_tip();
    assert!(a.panel().is_none() && !a.waiting(Tick::Tip));
    click(a, docked.cx(), docked.cy());
    assert!(a.is_open(&What::Home, monitor), "panel {:?}, pill {:?}", a.panel(), a.st.pill());
    Ok(())
}

#[test]
#[ignore = "uses the Windows compositor, run separately with a fresh empty SMOOTH_HOME"]
fn calendar_plus_saves_the_selected_date() -> Result<()> {
    use crate::win::Button;
    use smooth_core::date::Date;
    use smooth_core::store::OwnEvent;
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;
    let (_queue, mut a) = trial_app()?;
    let h = a.screens[0].input;
    let monitor = a.screens[0].m.id;
    a.st.cfg.bar.order = vec![Island::Pill];
    a.open(What::Home, Some(monitor), None);
    let today = Date::new(2026, 12, 30);
    a.st.day = today;
    a.st.now = today.at(9 * 60);
    a.st.tab = Tab::Todo;
    let click = |a: &mut App, want: &dyn Fn(&Act) -> bool| -> Result<()> {
        let s = &mut a.screens[0];
        s.refresh(&a.st, a.motion, &a.shown, topic::ALL)?;
        let slot = Slot::Bar(Island::Pill);
        let r = s
            .surface(slot)
            .unwrap()
            .page
            .order()
            .into_iter()
            .find_map(|p| {
                let (spot, r) = s.spot(slot, p)?;
                want(&spot.act).then_some(r)
            })
            .expect("missing calendar control");
        let (x, y) = ((r.cx() * s.scale).round() as i32, (r.cy() * s.scale).round() as i32);
        a.input(Ev::Press(h, Button::Left, x, y));
        a.input(Ev::Release(h, Button::Left, x, y));
        Ok(())
    };
    let type_text = |a: &mut App, text: &str| {
        for c in text.chars() {
            a.input(Ev::Char(c));
        }
    };
    click(&mut a, &|act| matches!(act, Act::Field(Field::Agenda)))?;
    type_text(&mut a, "Lunch 13:00");
    click(&mut a, &|act| matches!(act, Act::Day(d) if *d == today.add(1)))?;
    click(&mut a, &|act| matches!(act, Act::Submit(Field::Agenda)))?;
    assert_eq!(a.st.own, [OwnEvent { title: "Lunch".into(), start: today.add(1).at(780) }]);
    assert!(a.st.draft(Field::Agenda).is_empty());
    a.input(Ev::Key(VK_RETURN.0));
    assert_eq!(a.st.own.len(), 1);
    type_text(&mut a, "Walk today");
    a.input(Ev::Key(VK_RETURN.0));
    assert_eq!(a.st.day, today);
    assert_eq!(a.st.own[1].start, today.at(0));
    click(&mut a, &|act| matches!(act, Act::Field(Field::Todo)))?;
    type_text(&mut a, "Read");
    click(&mut a, &|act| matches!(act, Act::Submit(Field::Todo)))?;
    a.save();
    let saved: Vec<OwnEvent> = store::load(&file("events.json"));
    assert_eq!(saved, a.st.own);
    assert_eq!(store::load::<Vec<smooth_core::store::Todo>>(&file("todos.json"))[0].text, "Read");
    let yesterday = today.add(-1);
    click(&mut a, &|act| matches!(act, Act::Day(d) if *d == yesterday))?;
    assert_eq!(a.st.day, yesterday);
    assert!(a.st.agenda(yesterday).is_empty());
    click(&mut a, &|act| matches!(act, Act::Day(d) if *d == today))?;
    a.st.own.push(OwnEvent { title: "History".into(), start: yesterday.at(0) });
    click(&mut a, &|act| matches!(act, Act::Field(Field::Agenda)))?;
    type_text(&mut a, "Draft");
    click(&mut a, &|act| matches!(act, Act::Day(d) if *d == yesterday))?;
    a.submit(Field::Agenda);
    assert_eq!(a.st.day, yesterday);
    assert_eq!(a.st.own.len(), 3);
    assert_eq!(a.st.draft(Field::Agenda), "Draft");
    click(&mut a, &|act| matches!(act, Act::Day(d) if *d == yesterday.add(-7)))?;
    assert_eq!(a.st.day, yesterday.add(-7));
    click(&mut a, &|act| matches!(act, Act::Month))?;
    let previous = a.st.day.add_months(-1);
    click(&mut a, &|act| matches!(act, Act::Day(d) if *d == previous))?;
    assert_eq!(a.st.day, previous);

    // A busy day from a previous year must survive startup cleanup and a save.
    let old = Date::new(2025, 3, 11);
    a.st.own.extend((0..24).map(|i| OwnEvent { title: format!("Visit {i}"), start: old.at(i * 60) }));
    a.tidy();
    a.unsaved.own = true;
    a.save();
    a.st.own = store::load(&file("events.json"));
    a.act(Act::Day(old), a.keyboard());
    assert_eq!(a.st.agenda(old).len(), 24);
    let s = &mut a.screens[0];
    s.refresh(&a.st, a.motion, &a.shown, topic::ALL)?;
    let slot = Slot::Bar(Island::Pill);
    let page = &s.surface(slot).unwrap().page;
    let buttons: Vec<_> = page.order().into_iter().filter(|p| page.spot(*p).is_some_and(|s| matches!(s.act, Act::EventDelete(_)))).collect();
    assert_eq!(buttons.len(), 24);
    let last = *buttons.last().unwrap();
    let row = page.place(last).unwrap();
    let first_y = page.place(buttons[0]).unwrap().y;
    assert!(s.with(&a.st, a.motion, slot, |cx, surface| surface.page.scroll(cx, &What::Home, row.y - first_y)).unwrap()?);
    let page = &s.surface(slot).unwrap().page;
    let row = page.place(last).unwrap();
    assert!(page.in_view(row));
    assert_eq!(page.hit(row.cx(), row.cy()), Some(last));
    assert!(page.order().iter().all(|p| !matches!(page.spot(*p).unwrap().act, Act::Submit(Field::Agenda) | Act::Field(Field::Agenda))));
    a.screens.clear();
    win::destroy(a.host);
    Ok(())
}

#[test]
#[ignore = "uses the Windows compositor, run with a fresh empty SMOOTH_HOME"]
fn menu_clicks_keep_the_card_and_retarget_one_surface() -> Result<()> {
    use crate::win::Button;
    use smooth_core::feeds::{Sky, Weather};
    use smooth_core::tasks::Task;

    let (_queue, mut a) = trial_app()?;
    let h = a.screens[0].input;
    let monitor = a.screens[0].m.id;
    let scale = a.screens[0].scale;
    a.motion = Motion::default();
    a.st.cfg.bar.order = vec![Island::Status, Island::Pill, Island::Apps, Island::Cpu];
    a.st.tasks.clear();
    let draw = |a: &mut App| a.screens[0].refresh(&a.st, a.motion, &a.shown, topic::ALL);
    let click = |a: &mut App, button, r: Rect| {
        let (x, y) = ((r.cx() * scale).round() as i32, (r.cy() * scale).round() as i32);
        a.input(Ev::Press(h, button, x, y));
        a.input(Ev::Release(h, button, x, y));
    };
    let find = |a: &App, island, matches: &dyn Fn(&Act) -> bool| {
        let slot = Slot::Bar(island);
        a.screens[0]
            .surface(slot)
            .unwrap()
            .page
            .order()
            .into_iter()
            .find_map(|p| {
                let (spot, r) = a.screens[0].spot(slot, p)?;
                matches(&spot.act).then_some(r)
            })
            .unwrap()
    };
    let control = |a: &App, island, want: &What| find(a, island, &|act| matches!(act, Act::Toggle(w) if w == want));
    let popup = || TrayMenu { owner: std::process::id(), icon: (h, 1), watch: tray::MenuWatch::new(std::process::id(), h), lifetime: MenuLifetime::new(Instant::now()), popup: None, shortcut: None };
    a.open(What::Quick(Quick::Main), Some(monitor), None);
    draw(&mut a)?;
    let power = find(&a, Island::Status, &|act| matches!(act, Act::Open(What::Quick(Quick::Power))));
    a.tray_menu = Some(popup());
    click(&mut a, Button::Left, power);
    assert!(a.tray_menu.is_none());
    assert_eq!(a.panel(), Some(&What::Quick(Quick::Main)));
    a.tray_menu = Some(popup());
    click(&mut a, Button::Left, rect(0.0, 0.0, 2.0, 2.0));
    assert!(a.tray_menu.is_none() && a.panel().is_none());
    a.st.weather = Some(Weather { temp: 18.0, feels: 18.0, wind: 0.0, humidity: 50.0, sky: Sky::Clear, day: true, hours: vec![], days: vec![] });
    let mut missed = vec![];
    for (island, want) in [
        (Island::Apps, What::Start),
        (Island::Status, What::Quick(Quick::Main)),
        (Island::Status, What::Home),
        (Island::Status, What::Weather),
        (Island::Pill, What::Home),
        (Island::Cpu, What::Widget(Island::Cpu)),
    ] {
        draw(&mut a)?;
        let origin = control(&a, Island::Status, &What::Home);
        click(&mut a, Button::Right, origin);
        draw(&mut a)?;
        assert_eq!(a.shown.menu.as_ref().map(|m| &m.what), Some(&What::Menu(Menu::Bar)));
        let target = control(&a, island, &want);
        click(&mut a, Button::Left, target);
        if a.shown.menu.is_some() || a.panel() != Some(&want) {
            missed.push((island, want));
        }
        a.close(false);
    }
    a.open(What::Quick(Quick::Main), Some(monitor), None);
    draw(&mut a)?;
    a.tray_menu = Some(popup());
    let start = control(&a, Island::Apps, &What::Start);
    click(&mut a, Button::Left, start);
    let tray_to_start = a.tray_menu.is_none() && a.panel() == Some(&What::Start);
    a.close(false);
    // A button that does not open another panel must still dismiss Quick.
    a.st.timer = Some(Timer { total: 60, ends: Instant::now() + Duration::from_secs(60), paused: None, focus: false });
    a.open(What::Quick(Quick::Main), Some(monitor), None);
    draw(&mut a)?;
    a.tray_menu = Some(popup());
    let pause = find(&a, Island::Pill, &|act| matches!(act, Act::TimerPause));
    click(&mut a, Button::Left, pause);
    let paused = a.st.timer.take().unwrap().paused.is_some() && a.panel().is_none();
    a.st.tasks = ["Alpha", "Beta"].map(|id| Task { id: id.into(), windows: vec![], pinned: true }).into();
    draw(&mut a)?;
    let slot = Slot::Bar(Island::Apps);
    let apps: Vec<_> = a.screens[0]
        .surface(slot)
        .unwrap()
        .page
        .order()
        .into_iter()
        .filter_map(|p| {
            let (spot, r) = a.screens[0].spot(slot, p)?;
            matches!(spot.act, Act::App(_)).then_some(r)
        })
        .collect();
    assert_eq!(apps.len(), 2);
    click(&mut a, Button::Right, apps[0]);
    draw(&mut a)?;
    let menu = a.screens[0].surface(Slot::Menu).unwrap();
    assert_eq!(menu.what, What::Menu(Menu::App("Alpha".into())));
    let root = menu.glass.root.clone();
    let first = menu.rect.x;
    click(&mut a, Button::Right, apps[1]);
    draw(&mut a)?;
    let menu = a.screens[0].surface(Slot::Menu).unwrap();
    assert_eq!(menu.what, What::Menu(Menu::App("Beta".into())));
    assert_eq!(menu.glass.root, root);
    assert_ne!(menu.rect.x, first);
    assert!(!menu.glass.settled(Instant::now()));
    a.motion.reduced = true;
    click(&mut a, Button::Right, apps[0]);
    draw(&mut a)?;
    let menu = a.screens[0].surface(Slot::Menu).unwrap();
    assert_eq!(menu.what, What::Menu(Menu::App("Alpha".into())));
    assert!(menu.glass.settled(Instant::now()));
    // Give Beta our own test window. A single click should dismiss Alpha's
    // menu and reach Beta's normal minimize action without launching anything.
    let target = a.screens[0].show;
    a.st.tasks[1].windows.push(target);
    a.st.active = target;
    draw(&mut a)?;
    click(&mut a, Button::Left, apps[1]);
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, Some(util::hwnd(target)), 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
    }
    let minimized = unsafe { IsIconic(util::hwnd(target)) }.as_bool();
    a.screens.clear();
    win::destroy(a.host);
    assert!(a.shown.menu.is_none());
    assert!(minimized, "the menu swallowed the first left-click on Beta");
    assert!(missed.is_empty(), "first clicks lost after the taskbar menu: {missed:?}");
    assert!(tray_to_start, "the tray menu swallowed the first click on Start");
    assert!(paused, "the taskbar timer should pause and dismiss Quick");
    Ok(())
}

pub struct Services {
    pub audio: Sender<audio::Cmd>,
    pub media: Sender<media::Cmd>,
    pub net: Sender<net::Cmd>,
    pub notes: Sender<notify::Cmd>,
    pub light: Sender<power::Cmd>,
    pub stats: Sender<Option<bool>>,
    pub clips: Sender<()>,
    pub loader: Loader,
}

/// How it was started.
#[derive(Clone, Copy, Default)]
pub struct Run {
    /// Beside the Windows taskbar: no keys taken, nothing hidden.
    pub trial: bool,
    /// A recovery or login must never take focus to start the wizard.
    pub background: bool,
    /// Never take the keyboard; for automatic checks.
    pub hands_off: bool,
    /// Only on these screens: the first is bit 0. None of them means whatever the settings say.
    pub screens: u32,
}

impl Run {
    fn show_welcome(self, welcomed: bool) -> bool {
        !welcomed && !self.hands_off && !self.background
    }
}

#[test]
fn only_an_interactive_first_launch_shows_setup() {
    let first = Run::default();
    assert!(first.show_welcome(false));
    assert!(!first.show_welcome(true));
    assert!(!Run { background: true, ..first }.show_welcome(false));
    assert!(!Run { hands_off: true, ..first }.show_welcome(false));
}

pub struct App {
    pub gfx: Rc<Gfx>,
    pub st: State,
    pub motion: Motion,
    pub run: Run,
    pub link: Link,
    rx: Receiver<Msg>,
    host: isize,
    pub to: Services,
    pub screens: Vec<Overlay>,
    pub shown: Shown,
    pub dirty: u32,
    timers: Vec<(Tick, Instant)>,
    pub unsaved: Unsaved,
    lister: wins::Lister,
    walls: HashMap<isize, Rc<Bitmap>>,
    /// How full each limit was at the last look: account, limit, length.
    used_up: HashMap<(String, String, i64), f32>,
    /// When T3 Code last wrote something.
    agents_at: Option<(u64, std::time::SystemTime)>,
    // The pointer and the keyboard.
    pub hover: Option<(isize, Slot, Option<Place>)>,
    /// Where it is, on which input window.
    pub pointer: Option<(isize, f32, f32)>,
    /// Where the last event had it, on the desktop.
    pub last: (i32, i32),
    /// Parts of a wheel step not used yet.
    pub turned: i32,
    pub grab: crate::input::Grab,
    pub focus_tray: bool,
    pub focus: Option<(isize, Slot, Place)>,
    /// The panel was opened by pointing, so it leaves with the pointer and never takes the keyboard.
    pub soft: bool,
    /// Whose keyboard it was before a panel took it.
    before: isize,
    active: bool,
    passing: Option<Passing>,
    // The world outside.
    /// Screens covered by something that is full screen, and those where a window reaches the bar.
    pub covered: Vec<isize>,
    reached: Vec<isize>,
    /// The screen where the pointer called the bar back.
    pub revealed: Option<isize>,
    pub game: bool,
    visible: bool,
    listening: bool,
    used: (String, i64),
    /// The last notification shown, and when.
    said: (String, Instant),
    last_event_minute: Option<i64>,
    /// How many times in a row the screens could not be set up.
    failed: u32,
    pub tray_click: Option<(usize, Instant)>,
    pub tray_menu: Option<TrayMenu>,
    late_tray: Option<TrayMenu>,
    /// Apps being started, how many windows each had before, and how many hops are left.
    starting: Vec<(String, usize, u32)>,
    pub switch_all: Vec<isize>,
    pub recent_windows: Vec<isize>,
    // What was copied; see `clips`.
    pub pasting: Option<crate::clips::Pasting>,
    pub flight: Option<crate::clips::Flight>,
    /// When the last screenshot was offered.
    pub shot_at: Option<Instant>,
    /// The last version of a screenshot that is being drawn on.
    pub sketch: Option<u64>,
    /// What is being dragged into another program.
    pub taking: Option<crate::clips::Taking>,
    /// Bring what is selected into view after the next painting.
    pub reveal: bool,
    apps_at: Option<Instant>,
    calendar_revision: u64,
    /// About updates, from one run to the next.
    memory: Memory,
    /// The pins the order of the apps was made for.
    pins_were: Vec<String>,
    quit: bool,
}

pub fn file(name: &str) -> PathBuf {
    util::data_dir().join(name)
}

impl App {
    pub fn new(run: Run) -> Result<App> {
        let _ = std::fs::create_dir_all(util::data_dir());
        let cfg = Config::load(&file("config.toml"));
        let look = util::system_look();
        win::register()?;
        let host = win::host()?;
        let (link, rx) = Link::new(host);
        let gfx = Gfx::new()?;
        gfx.shared.set_family(&cfg.look.font);
        let mut st = State::new(cfg, look);
        st.user = util::user_name();
        st.todos = store::load(&file("todos.json"));
        st.own = store::load(&file("events.json"));
        st.stash = store::load(&file("stash.json"));
        st.screen = store::load(&file("screen.json"));
        st.battery = power::battery();
        st.claude_ready = crate::install::claude_ready();
        st.autostart = crate::install::autostart();
        let to = Services {
            audio: audio::start(link.post(Msg::Sound)),
            media: media::start(link.post(Msg::Track)),
            net: net::start(link.post(Msg::Net)),
            notes: notify::start(link.post(Msg::Notes)),
            light: power::brightness(link.post(Msg::Screens)),
            stats: jobs::stats(&link),
            clips: jobs::clips(&link),
            loader: Loader::new(&link),
        };
        let mut a = App {
            gfx,
            st,
            motion: Motion::default(),
            run,
            link,
            rx,
            host,
            to,
            screens: vec![],
            shown: Shown::default(),
            dirty: topic::ALL,
            timers: vec![],
            unsaved: Unsaved::default(),
            lister: wins::Lister::default(),
            walls: HashMap::new(),
            used_up: HashMap::new(),
            agents_at: None,
            hover: None,
            pointer: None,
            last: (0, 0),
            turned: 0,
            grab: crate::input::Grab::None,
            focus_tray: false,
            focus: None,
            soft: false,
            before: 0,
            passing: None,
            active: false,
            covered: vec![],
            reached: vec![],
            revealed: None,
            game: false,
            visible: true,
            listening: false,
            used: (String::new(), util::now()),
            said: (String::new(), Instant::now()),
            last_event_minute: None,
            failed: 0,
            tray_click: None,
            tray_menu: None,
            late_tray: None,
            starting: vec![],
            switch_all: vec![],
            recent_windows: vec![],
            pasting: None,
            flight: None,
            shot_at: None,
            sketch: None,
            taking: None,
            reveal: false,
            apps_at: None,
            calendar_revision: 0,
            memory: store::load(&crate::update::memory_file()),
            pins_were: vec![],
            quit: false,
        };
        a.tidy();
        a.look();
        a.windows();
        a.build()?;
        a.take_over();
        // Everything else arrives while the bar is already there.
        wins::watch(a.link.post(Msg::Windows));
        os::privacy::watch(a.link.post(Msg::InUse));
        a.refresh_apps();
        a.wallpaper();
        a.power();
        let now = Instant::now();
        for t in [Tick::Minute, Tick::Weather, Tick::Calendars, Tick::Github, Tick::Limits, Tick::Agents, Tick::Look] {
            a.at(t, now);
        }
        a.arrived();
        if run.show_welcome(a.st.cfg.general.welcomed) {
            a.open(What::Welcome(0), None, None);
        }
        Ok(a)
    }

    // Time.

    /// Do this at `when`; an earlier appointment is kept.
    pub fn at(&mut self, t: Tick, when: Instant) {
        match self.timers.iter_mut().find(|x| x.0 == t) {
            Some(x) => x.1 = x.1.min(when),
            None => self.timers.push((t, when)),
        }
    }
    pub fn after(&mut self, t: Tick, ms: u64) {
        self.at(t, Instant::now() + Duration::from_millis(ms));
    }
    /// Do this `ms` from now, however often it was asked for before.
    pub fn later(&mut self, t: Tick, ms: u64) {
        self.cancel(t);
        self.after(t, ms);
    }
    pub fn cancel(&mut self, t: Tick) {
        self.timers.retain(|x| x.0 != t);
    }
    pub fn waiting(&self, t: Tick) -> bool {
        self.timers.iter().any(|x| x.0 == t)
    }

    pub fn main_loop(&mut self) {
        while !self.quit {
            let next = self.settle();
            // The compositor sends what was changed from inside `GetMessageW`. Waiting in any
            // other way, however similar, leaves its changes lying around until something else happens.
            unsafe {
                let mut m = MSG::default();
                let due = next.is_some_and(|t| t <= Instant::now());
                if !due {
                    let ms = next.map_or(60_000, |t| t.saturating_duration_since(Instant::now()).as_millis().min(60_000) as u32 + 1);
                    SetTimer(Some(util::hwnd(self.host)), 1, ms, None);
                    if !GetMessageW(&mut m, None, 0, 0).as_bool() {
                        self.quit = true;
                    }
                    // Without this the key that wakes us up types nothing.
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                // A continuous stream of window events must still leave time for
                // the UI, worker replies and timers, including edge reveals.
                for _ in 0..128 {
                    if !PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        break;
                    }
                    if m.message == WM_QUIT {
                        self.quit = true;
                    }
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            while let Some(e) = win::next() {
                self.event(e);
            }
            self.link.awake();
            while let Ok(m) = self.rx.try_recv() {
                self.message(m);
            }
            let now = Instant::now();
            let due: Vec<Tick> = self.timers.iter().filter(|t| t.1 <= now).map(|t| t.0).collect();
            for t in due {
                self.cancel(t);
                self.tick(t);
            }
        }
        self.leave();
    }

    /// Repaint what changed and find out when something happens next.
    fn settle(&mut self) -> Option<Instant> {
        if self.dirty != 0 {
            self.aside();
            let dirty = std::mem::take(&mut self.dirty);
            self.refresh(dirty);
        }
        let now = Instant::now();
        let mut next = None::<Instant>;
        for s in &mut self.screens {
            if let Some(t) = s.tick(now) {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        }
        self.timers.iter().map(|t| t.1).chain(next).min()
    }

    fn refresh(&mut self, dirty: u32) {
        let mut failed = false;
        for s in &mut self.screens {
            failed |= s.refresh(&self.st, self.motion, &self.shown, dirty).is_err();
        }
        // The graphics device can be taken away at any time: a driver update, a crash, sleep.
        if failed && self.gfx.recover() {
            self.restyle();
            for s in &mut self.screens {
                let _ = s.refresh(&self.st, self.motion, &self.shown, topic::ALL);
            }
        }
        let wanted: Vec<String> = self.st.wanted.borrow_mut().drain().collect();
        self.take_off();
        if std::mem::take(&mut self.reveal) {
            if let Some((n, slot)) = self.front() {
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
                    let what = s.what.clone();
                    s.page.reveal(cx, &what)
                });
            }
        }
        if !wanted.is_empty() {
            self.thin_out();
        }
        for k in wanted {
            // Remember that it is on its way, or it would be asked for with every repaint.
            if self.st.icons.borrow_mut().insert(k.clone(), None).is_none() {
                self.to.loader.load(k);
            }
        }
        self.check_focus();
        self.demand();
        crate::uia::publish(self);
    }

    /// Start and stop whatever costs something, depending on what is on show.
    fn demand(&mut self) {
        let bar = self.visible && !self.game && self.screens.iter().any(|s| s.side == Side::Here);
        let widget = match self.shown.panel.as_ref().map(|p| &p.what) {
            Some(What::Widget(i)) => Some(*i),
            _ => None,
        };
        let measured = |i: &Island| matches!(i, Island::Memory | Island::Cpu | Island::Disk | Island::Network);
        let tools = self.st.cfg.bar.dynamic_island && self.panel() == Some(&What::Home) && self.st.island_page == IslandPage::Tools;
        let stats = tools || widget.is_some_and(|i| measured(&i)) || bar && self.st.cfg.bar.order.iter().any(measured);
        if stats && !self.waiting(Tick::Stats) {
            // Real numbers as soon as possible: the processor's load needs two looks.
            self.after(
                Tick::Stats,
                if self.st.cpu.len() < 2 {
                    250
                } else if tools || widget.is_some() {
                    1000
                } else {
                    2000
                },
            );
        } else if !stats {
            self.cancel(Tick::Stats);
        }
        // The second hand: a running timer, or a song that is being looked at.
        let home = self.shown.panel.as_ref().is_some_and(|p| p.what == What::Home);
        let playing = self.st.track.as_ref().is_some_and(|t| t.playing);
        let running = self.st.timer.as_ref().filter(|t| t.paused.is_none()).map(|t| t.left());
        if let Some(left) = running {
            let ms = left.subsec_millis() as u64 + 2;
            self.after(Tick::Second, if ms > 990 || left.is_zero() { 1 } else { ms });
        } else if self.st.cfg.home.stopwatch
            && self.st.watch.since.is_some()
            && self.visible
            && !self.game
            && (home || (self.screens.iter().any(|s| s.side.shows(Island::Pill)) && self.st.pill() == Pill::Stopwatch))
        {
            // Only repaint a visible stopwatch. Hidden time is recovered from Instant.
            let ms = self.st.watch.elapsed(Instant::now()).subsec_millis();
            self.after(Tick::Second, u64::from(1001 - ms));
        } else if home && playing {
            self.after(Tick::Second, 1000);
        } else {
            self.cancel(Tick::Second);
        }
        // When does what the pill shows run out?
        let now = Instant::now();
        let ends = [self.st.volume_until, self.st.toast.as_ref().map(|t| t.until), self.st.code.as_ref().map(|c| c.until), self.st.shot.map(|s| s.until)];
        if let Some(t) = ends.into_iter().flatten().filter(|t| *t > now).min() {
            self.cancel(Tick::Pill);
            self.at(Tick::Pill, t);
        }
        let dance = self.visible && !self.game && playing && !self.motion.reduced && self.screens.iter().any(|s| s.has_wave());
        if dance != self.listening {
            self.listening = dance;
            if dance {
                audio::listen(self.link.post(Msg::Levels));
            } else {
                audio::stop_listening();
                for s in &self.screens {
                    s.levels(&[0.0; 5], Duration::from_millis(250));
                }
            }
        }
    }

    fn tick(&mut self, t: Tick) {
        match t {
            Tick::Minute => {
                self.st.now = util::local_now();
                self.event_reminder();
                self.dirty |= topic::CLOCK | topic::AGENDA;
                self.power();
                self.screen_time();
                self.after(Tick::Minute, (60 - self.st.now.rem_euclid(60)) as u64 * 1000 + 20);
            }
            Tick::Second => {
                if self.st.timer.as_ref().is_some_and(|t| t.paused.is_none() && t.left().is_zero()) {
                    self.timer_done();
                }
                self.dirty |= topic::TIMER | if self.shown.panel.as_ref().is_some_and(|p| p.what == What::Home) { topic::MEDIA } else { 0 };
            }
            Tick::Stats => {
                let top = match self.shown.panel.as_ref().map(|p| &p.what) {
                    Some(What::Widget(Island::Memory)) => Some(true),
                    Some(What::Widget(Island::Cpu)) => Some(false),
                    _ => None,
                };
                let _ = self.to.stats.send(top);
            }
            Tick::Pill => {
                let now = Instant::now();
                if self.st.toast.as_ref().is_some_and(|t| t.until <= now) {
                    self.st.toast = None;
                }
                if self.st.code.as_ref().is_some_and(|c| c.until <= now) {
                    self.st.code = None;
                    if self.soft && self.panel() == Some(&What::Code) {
                        self.close(false);
                    }
                }
                self.shot_expires();
                self.dirty |= topic::PILL | topic::NOTES;
            }
            Tick::Paste => self.go_on_pasting(),
            Tick::Land => self.land(),
            Tick::Level => self.level(),
            Tick::Windows => {
                self.windows();
                self.look_around();
            }
            Tick::Passing => {
                if let Some(p) = self.passing.take() {
                    let ours = self.screens.iter().any(|s| s.input == p.holder);
                    if ours && wins::foreground() == p.holder && self.shown.panel.is_none() && wins::exists(p.before) {
                        wins::activate(p.before);
                    }
                }
            }
            Tick::Haul => self.haul(),
            Tick::Look => {
                self.look_around();
                self.after(Tick::Look, 2000);
            }
            Tick::Cover => taskbar::cover(),
            Tick::Tip => self.show_tip(),
            Tick::Unhover => {
                if self.soft {
                    self.close(false);
                }
            }
            Tick::Reveal | Tick::EdgeCheck => {
                if !self.watch_edge() {
                    return;
                }
                if let Some(s) = self.screens.iter().find(|s| s.side != Side::Here && !self.covered.contains(&s.m.id) && self.depth(s).is_some_and(|d| d <= s.edge_pixels())) {
                    self.revealed = Some(s.m.id);
                    self.look_around();
                }
                // A topmost resize border can eat WM_MOUSEMOVE. Back off on idle desktops.
                if self.watch_edge() {
                    self.after(Tick::EdgeCheck, if util::idle_seconds() >= 3 { 250 } else { 90 });
                }
            }
            Tick::SnipDismiss => {
                if self.tray_menu.is_some() {
                    self.check_tray_menu();
                }
                if self.shown.menu.is_some() && !self.screens.iter().any(|s| s.input == wins::foreground()) {
                    self.close(false);
                }
            }
            Tick::Hop => self.hop(),
            Tick::Switcher => self.open_switcher(),
            Tick::Files => {
                let q = self.st.draft(Field::Search).trim().to_string();
                if self.st.cfg.search.files && q.chars().count() >= 2 {
                    jobs::files(&self.link, q);
                }
            }
            Tick::Towns => {
                let q = self.st.draft(Field::Town).trim().to_string();
                if q.chars().count() >= 2 {
                    jobs::towns(&self.link, &q);
                }
            }
            Tick::Rescan => {
                let cmd = match self.panel() {
                    Some(What::Quick(Quick::Bluetooth)) => net::Cmd::BluetoothDevices,
                    Some(What::Quick(Quick::Wifi)) => {
                        if self.live_wifi() && !self.waiting(Tick::WifiResults) && !matches!(self.st.net.nearby, net::Nearby::Denied) {
                            let _ = self.to.net.send(net::Cmd::StartScan);
                            self.after(Tick::WifiResults, 4000);
                        }
                        net::Cmd::Profiles
                    }
                    _ => return,
                };
                let _ = self.to.net.send(cmd);
                self.after(Tick::Rescan, if self.live_wifi() { 30_000 } else { 10_000 });
            }
            Tick::WifiResults => {
                if self.live_wifi() {
                    let _ = self.to.net.send(net::Cmd::ReadScan);
                }
            }
            Tick::Weather => {
                if let Some(t) = &self.st.cfg.weather.town {
                    jobs::weather(&self.link, t);
                    self.after(Tick::Weather, 30 * 60_000);
                }
            }
            Tick::Calendars => {
                let urls = self.st.cfg.feeds.calendars.clone();
                if !urls.is_empty() {
                    jobs::calendars(&self.link, urls, self.calendar_revision, None);
                    self.after(Tick::Calendars, 30 * 60_000);
                }
            }
            Tick::CalendarPage => {
                let day = self.st.day;
                let feeds = &self.st.cfg.feeds.calendars;
                let range = jobs::calendar_window(self.st.today());
                if !feeds.is_empty()
                    && self.panel() == Some(&What::Home)
                    && (day.add(-42) < range.start || day.add(42) >= range.end)
                    && self.st.calendar_page.as_ref().is_none_or(|(year, _)| *year != day.y)
                {
                    jobs::calendars(&self.link, feeds.clone(), self.calendar_revision, Some(day.y));
                }
            }
            Tick::Github => {
                if !self.st.cfg.feeds.github.is_empty() {
                    jobs::github(&self.link, &self.st.cfg.feeds.github);
                    self.after(Tick::Github, 60 * 60_000);
                }
            }
            Tick::Limits => {
                jobs::limits(&self.link, &self.st.cfg.ai);
                self.after(Tick::Limits, if self.st.cfg.bar.order.contains(&Island::Ai) { 60_000 } else { 600_000 });
            }
            Tick::Agents if self.st.cfg.alerts.agents != Agents::Off => {
                let now = smooth_platform::agents::root().and_then(|r| smooth_platform::agents::stamp(&r));
                if now != self.agents_at {
                    self.agents_at = now;
                    jobs::agents(&self.link);
                }
                self.after(Tick::Agents, 2000);
            }
            Tick::Agents => {
                (self.agents_at, self.st.agents) = (None, None);
                self.dirty |= topic::APPS | topic::PILL;
            }
            Tick::Update => {
                if self.st.cfg.general.updates && !self.st.update.busy() {
                    crate::update::look(&self.link);
                    self.after(Tick::Update, LOOK);
                }
            }
            Tick::Clean if self.st.update.busy() => {}
            Tick::Clean => crate::update::clean(),
            Tick::Alarm => self.finish_alarm(false),
            Tick::Snooze => {
                if let Some(i) = self.st.snoozed.iter().position(|(when, _)| *when <= Instant::now()) {
                    let (_, alarm) = self.st.snoozed.remove(i);
                    if !self.quiet() && !self.game {
                        self.start_alarm(alarm);
                    }
                    self.dirty |= topic::TIMER;
                }
                self.schedule_snooze();
            }
            Tick::Save => self.save(),
            Tick::Restyle => self.restyle(),
            Tick::Display => self.rebuild(),
            Tick::Trim => {
                if self.shown.panel.is_none() {
                    self.thin_out();
                    self.gfx.trim();
                    util::give_back();
                }
            }
            Tick::TrayClick => self.tray_click = None,
            Tick::TrayMenu => self.check_tray_menu(),
            Tick::LateTrayMenu => {
                if let Some(mut menu) = self.late_tray.take() {
                    if menu.watch.dismiss_late_native() || !menu.lifetime.waiting(false, Instant::now()) {
                        return;
                    }
                    self.late_tray = Some(menu);
                    self.after(Tick::LateTrayMenu, 100);
                }
            }
        }
    }

    // What the system says.

    fn event(&mut self, e: Ev) {
        match e {
            Ev::Active(h, on) => {
                if !self.screens.iter().any(|s| s.input == h) {
                    return;
                }
                self.active = on;
                // Clicking anywhere else closes what is open.
                if !on && (self.shown.menu.is_some() || self.tray_menu.is_some()) && keys::since_snip() == Some(0) {
                    // Snipping Tool takes focus before it freezes the desktop.
                    self.later(Tick::SnipDismiss, 1800);
                } else if !on && self.tray_menu.is_some() {
                    // The tray app needs the foreground to track its context menu.
                    self.after(Tick::TrayMenu, 60);
                } else if !on && !self.soft && self.shown.panel.is_some() && !matches!(self.panel(), Some(What::Switcher | What::Welcome(_))) {
                    self.close(false);
                } else if !on {
                    self.close_menu();
                }
            }
            Ev::Shell(code, h) => self.shell(code, h),
            Ev::CopyTrayMenu => {
                if let Some(menu) = self.tray_menu.as_ref().filter(|m| m.shortcut.is_some() && !self.run.hands_off && m.has_focus()) {
                    let copied = menu.popup.and_then(tray::Popup::image).is_some_and(|p| os::clipboard::write(self.link_host(), &os::clipboard::Clip::Image(p)));
                    self.say(if copied { tr("Copied") } else { tr("Could not copy menu") }, "");
                }
            }
            Ev::Clipboard => {
                if self.st.cfg.feeds.clipboard {
                    let _ = self.to.clips.send(());
                }
            }
            Ev::Settings(what) => {
                // SPI_SETDESKWALLPAPER
                if what == 0x14 {
                    self.wallpaper();
                }
                let look = util::system_look();
                if look != self.st.look {
                    self.st.look = look;
                    self.look();
                    self.restyle();
                    self.wallpaper();
                }
                self.after(Tick::Display, 400);
            }
            Ev::Display => self.after(Tick::Display, 400),
            Ev::Resumed => {
                taskbar::cover();
                self.after(Tick::Display, 800);
                self.after(Tick::Minute, 0);
                for t in [Tick::Weather, Tick::Calendars, Tick::Github] {
                    self.later(t, 8000);
                }
                let _ = self.to.net.send(net::Cmd::Refresh);
            }
            Ev::Visible(on) => {
                if on {
                    taskbar::cover();
                } else if self.panel() == Some(&What::Quick(Quick::Wifi)) {
                    self.close(false);
                }
                self.screen_time();
                self.visible = on;
                self.dirty |= topic::CLOCK;
            }
            Ev::Power => self.power(),
            Ev::Explorer => {
                // A new taskbar knows nothing about the old one, nor about our strips.
                if !self.run.trial {
                    taskbar::cover_again();
                }
                for s in &mut self.screens {
                    s.forget_strip();
                }
                self.reserve();
                self.after(Tick::Cover, 1500);
            }
            Ev::Ending => {
                self.screen_time();
                self.save();
            }
            Ev::Call(Call::Quit) => self.quit(),
            Ev::Call(Call::Show) => self.open(What::Settings(Page::General), None, None),
            Ev::Drop(h, files, text) => self.dropped(h, files, text),
            Ev::Drag(h, at) => self.dragged(h, at),
            Ev::Ask(h, n, a) => self.asked(h, n, a),
            e => self.input(e),
        }
    }

    pub fn begin_tray_menu(&mut self, i: usize) -> bool {
        self.dismiss_tray_menu();
        let Some(icon) = self.st.tray.get(i) else { return false };
        let owner = tray::owner_pid(icon);
        if owner == 0 {
            return false;
        }
        if self.late_tray.as_ref().is_some_and(|menu| menu.owner == owner && menu.icon == (icon.hwnd, icon.uid)) {
            // A second press while Explorer is busy reuses the outstanding request.
            self.tray_menu = self.late_tray.take();
            self.cancel(Tick::LateTrayMenu);
            self.after(Tick::TrayMenu, 30);
            return false;
        }
        self.tray_menu = Some(TrayMenu::new(owner, icon));
        self.later(Tick::TrayMenu, 30);
        true
    }

    pub fn dismiss_tray_menu(&mut self) -> bool {
        let Some(menu) = self.tray_menu.take() else { return false };
        self.cancel(Tick::TrayMenu);
        self.cancel(Tick::SnipDismiss);
        if menu.lifetime.last_open.is_none() && wins::is_shell(menu.owner) && menu.watch.state() == tray::MenuState::Other {
            self.late_tray = Some(menu);
            self.later(Tick::LateTrayMenu, 60);
        } else {
            menu.watch.dismiss();
        }
        true
    }

    fn quick_under_pointer(&self) -> Option<isize> {
        let panel = self.shown.panel.as_ref()?;
        let s = self.screen(panel.monitor)?;
        let (x, y) = self.pointer();
        let (x, y) = s.point(x - s.m.x, y - s.m.y);
        let (slot, _) = s.hit(&self.st, x, y)?;
        panel.quick_hit(s.m.id, Some(slot)).then_some(s.input)
    }

    fn check_tray_menu(&mut self) {
        let Some(menu) = self.tray_menu.as_mut() else { return };
        if !menu.has_focus() && wins::foreground() != 0 && keys::since_snip() != Some(0) {
            self.close(false);
            return;
        }
        let state = menu.watch.state();
        let popup = match state {
            tray::MenuState::Open(p) => p,
            _ => None,
        };
        if menu.popup != popup {
            menu.popup = popup;
            if let Some(popup) = popup.filter(|_| !self.run.hands_off) {
                popup.style(&self.st.pal);
            }
        }
        if popup.is_none() || self.run.hands_off || !menu.has_focus() {
            menu.shortcut = None;
        } else if menu.shortcut.is_none() {
            menu.shortcut = win::MenuCopyKey::register(self.host);
        }
        if menu.lifetime.waiting(matches!(state, tray::MenuState::Open(_)), Instant::now()) {
            self.after(Tick::TrayMenu, 70);
            return;
        }
        // The app already owned focus, so we may never receive WM_ACTIVATE
        // when Snipping Tool takes it. Leave Quick in the frozen frame too.
        if keys::since_snip() == Some(0) {
            self.after(Tick::SnipDismiss, 1800);
            return;
        }
        let was_open = menu.lifetime.last_open.is_some();
        self.tray_menu = None;
        // Native menus can consume the dismissal click before our input
        // window sees it. Keep Quick only on its own monitor and never take
        // focus back from a visible window opened by a menu command.
        let front = wins::foreground();
        if let Some(input) = self.quick_under_pointer().filter(|_| was_open) {
            if front == input {
                return;
            }
            if front != 0 && !self.run.hands_off && !unsafe { IsWindowVisible(util::hwnd(front)) }.as_bool() {
                win::focus(input);
                if wins::foreground() == input {
                    return;
                }
            }
        }
        if was_open || !self.screens.iter().any(|s| s.input == front) {
            self.close(true);
        }
    }

    fn shell(&mut self, code: u32, h: isize) {
        const ACTIVATED: [u32; 2] = [4, 0x8004];
        const FLASH: u32 = 0x8006;
        if code == FLASH && self.pass_to(h) {
            return;
        }
        if code == FLASH {
            if h != self.st.active && self.st.attention.insert(h) {
                self.dirty |= topic::APPS;
                if let Some(id) = self.st.owner.get(&h).cloned() {
                    self.poke(&id, Poke::Hop(LEAP));
                }
            }
            return;
        }
        if ACTIVATED.contains(&code) {
            self.activated();
            if self.tray_menu.is_none() && !self.waiting(Tick::SnipDismiss) {
                for s in &self.screens {
                    s.raise();
                }
            }
        }
        self.after(Tick::Windows, 40);
    }
    /// Something is about to be started: its window is to have the keyboard.
    pub fn expect(&mut self) {
        let known = self.st.wins.iter().filter(|w| !w.minimized).map(|w| w.hwnd).collect();
        let holder = wins::foreground();
        self.passing = Some(Passing { holder, before: self.before, known });
        // Started from the bar, the keyboard is with another program, where somebody may go on typing.
        let ours = self.screens.iter().any(|s| s.input == holder);
        self.later(Tick::Passing, if ours { 15_000 } else { 5000 });
        wins::let_forward();
    }
    /// This is the window that was started, or one that wants to come forward and may not.
    fn pass_to(&mut self, h: isize) -> bool {
        let Some(p) = self.passing.take() else { return false };
        self.cancel(Tick::Passing);
        // Somebody else has the keyboard by now, most likely the right one.
        let still = wins::foreground() == p.holder && h != p.holder;
        if still {
            wins::activate(h);
        }
        still
    }
    /// Let the icon of an app feel something, wherever it can be seen.
    pub fn poke(&mut self, id: &str, p: Poke) {
        for s in self.screens.iter_mut().filter(|s| s.side == Side::Here) {
            let _ = s.with(&self.st, self.motion, Slot::Bar(Island::Apps), |cx, s| s.page.poke(cx, id, p));
        }
    }
    /// The icon hops until the app has a new window, or it takes too long.
    pub fn starts(&mut self, id: &str) {
        let had = self.open_windows(id);
        self.starting.retain(|s| s.0 != id);
        // An app that is open already may only come to the front.
        self.starting.push((id.into(), had, if had > 0 { 2 } else { 8 }));
        self.later(Tick::Hop, 0);
    }
    fn open_windows(&self, id: &str) -> usize {
        self.st.tasks.iter().find(|t| t.id == id).map_or(0, |t| t.windows.len())
    }
    fn hop(&mut self) {
        let mut list = std::mem::take(&mut self.starting);
        list.retain_mut(|(id, had, left)| {
            let on = *left > 0 && self.open_windows(id) <= *had;
            if on {
                *left -= 1;
                self.poke(id, Poke::Hop(LEAP));
            }
            on
        });
        self.starting = list;
        let time = self.motion.hop();
        if !self.starting.is_empty() && !time.is_zero() {
            self.after(Tick::Hop, time.as_millis() as u64 + 40);
        }
    }
    /// Another window came to the front.
    fn activated(&mut self) {
        let h = wins::root_owner(wins::foreground());
        if self.screens.iter().any(|s| s.input == h) || h == 0 {
            return;
        }
        if self.st.active != h {
            if self.st.owner.contains_key(&h) {
                self.recent_windows.retain(|&w| w != h);
                self.recent_windows.insert(0, h);
            }
            self.screen_time();
            self.st.active = h;
            self.st.attention.remove(&h);
            self.dirty |= topic::APPS;
        }
        self.used.0 = self.st.owner.get(&h).cloned().unwrap_or_default();
    }

    pub fn message(&mut self, m: Msg) {
        let st = &mut self.st;
        match m {
            Msg::Key(k) => self.key(k),
            Msg::Track(t) => {
                let new = t.as_ref().and_then(|t| t.cover.clone());
                match new {
                    Some(p) => {
                        if !st.cover.as_ref().is_some_and(|c| std::sync::Arc::ptr_eq(&c.0, &p)) {
                            let tint = smooth_core::color::accent(&p.rgba());
                            st.cover = Some((p.clone(), Bitmap::new(p.w, p.h, p.bgra.clone()), tint));
                        }
                    }
                    None => st.cover = None,
                }
                st.track = t;
                self.dirty |= topic::MEDIA;
            }
            Msg::Levels(v) => {
                st.levels = v;
                for s in self.screens.iter().filter(|s| s.has_wave()) {
                    s.levels(&v, Duration::from_millis(60));
                }
            }
            Msg::Sound(s) => {
                // While a slider is being dragged it knows better.
                let mine = matches!(&self.grab, crate::input::Grab::Slide(Slide::Volume | Slide::App(_), ..));
                if !mine && st.sound != s {
                    st.sound = s;
                    self.dirty |= topic::SOUND;
                }
            }
            Msg::Net(n) => {
                if st.net != n {
                    st.net = n;
                    self.dirty |= topic::NET;
                }
            }
            Msg::Screens(v) => {
                if !matches!(&self.grab, crate::input::Grab::Slide(Slide::Brightness(_), ..)) {
                    st.screens = v;
                    self.dirty |= topic::SOUND;
                }
            }
            Msg::InUse(v) => {
                st.in_use = v;
                self.dirty |= topic::PRIVACY;
            }
            Msg::Notes(e) => self.notes(e),
            Msg::Tray(e) => self.tray(e),
            Msg::Windows(wins::Change::List) => self.after(Tick::Windows, 40),
            Msg::Windows(wins::Change::Moved) => self.after(Tick::Look, 60),
            Msg::Windows(wins::Change::Taskbar) => {
                if !self.run.trial && st.cfg.general.replace_taskbar {
                    self.after(Tick::Cover, 300);
                }
            }
            Msg::Stats(s, top) => {
                st.cpu.push_back(s.cpu);
                st.traffic.push_back((s.down as f32, s.up as f32));
                while st.cpu.len() > 60 {
                    st.cpu.pop_front();
                }
                while st.traffic.len() > 60 {
                    st.traffic.pop_front();
                }
                st.stats = s;
                if let Some(t) = top {
                    st.top = t;
                }
                self.dirty |= topic::STATS;
            }
            Msg::Copied(c) => self.copied(c),
            Msg::Dragged => self.drag_on(),
            Msg::Taken(yes) => self.taken(yes),
            Msg::Icon(k, p) => {
                // Whatever is still in use will be asked for again.
                if st.icons.borrow().len() > 500 {
                    st.icons.borrow_mut().retain(|k, _| k.starts_with("tray:"));
                }
                st.icons.borrow_mut().insert(k, p.map(|p| Bitmap::new(p.w, p.h, p.bgra)));
                self.dirty |= topic::ICONS;
            }
            Msg::Apps(v) => {
                st.apps = v;
                self.mend_pins();
                self.windows();
                self.dirty |= topic::APPS | topic::SEARCH;
            }
            Msg::Uninstalled(_, name, Err(e)) => self.say(&format!("{}: {name}", tr("That did not work")), &e),
            Msg::Uninstalled(id, name, Ok(())) => {
                let start = st.cfg.bar.start_pins.clone().filter(|v| v.contains(&id));
                let bar = Some(st.pins().to_vec()).filter(|v| v.contains(&id));
                if start.is_some() || bar.is_some() {
                    let without = |v: Vec<String>| v.into_iter().filter(|p| *p != id).collect::<Vec<_>>();
                    let (start, bar) = (start.map(without), bar.map(without));
                    self.set(|c| {
                        c.bar.start_pins = start.or(c.bar.start_pins.take());
                        c.bar.pins = bar.or(c.bar.pins.take());
                    });
                }
                self.apps_at = None;
                self.refresh_apps();
                // Its shortcut may go a moment later, so Start has another look when it opens.
                self.apps_at = None;
                self.say(&tr("{} is uninstalled").replace("{}", &name), "");
            }
            Msg::Pins(v) => {
                st.taskbar_pins = v.iter().map(|p| p.0.clone()).collect();
                st.shortcuts = v;
                self.mend_pins();
                self.windows();
            }
            Msg::Name(exe, name) => {
                st.names.insert(exe, name);
                self.dirty |= topic::APPS | topic::STATS;
            }
            Msg::Recent(v) => {
                st.recent = v;
                self.dirty |= topic::SEARCH;
            }
            Msg::Files(q, v) => {
                if st.draft(Field::Search).trim() == q {
                    st.results.retain(|h| !matches!(h.icon, IconRef::File(_)));
                    st.results.extend(v.iter().map(crate::search::file_hit));
                    crate::search::sort(&mut st.results);
                    self.dirty |= topic::SEARCH;
                }
            }
            Msg::Weather(w) => match w {
                Some(w) => {
                    st.weather = Some(w);
                    self.dirty |= topic::WEATHER;
                }
                // Perhaps there is no network yet.
                None => self.later(Tick::Weather, 60_000),
            },
            Msg::Towns(v) => {
                st.towns = v;
                self.dirty |= topic::VIEW;
            }
            Msg::Events(revision, year, v) => {
                if revision != self.calendar_revision {
                    return;
                }
                if let Some(year) = year {
                    if year != st.day.y {
                        return;
                    }
                    st.calendar_page = Some((year, v));
                } else {
                    self.calendar_revision += 1;
                    st.events = v;
                    st.calendar_page = None;
                    self.later(Tick::CalendarPage, 0);
                    self.event_reminder();
                }
                self.dirty |= topic::AGENDA;
            }
            Msg::Github(v) => {
                st.github = v;
                self.dirty |= topic::GITHUB;
            }
            Msg::Limits(accounts, found) => {
                if st.accounts != accounts || st.found != found {
                    (st.accounts, st.found) = (accounts, found);
                    self.dirty |= topic::LIMITS;
                }
                self.limits();
            }
            Msg::Release(a) => self.newest(a),
            Msg::Fetched(v) => {
                if st.update.busy() {
                    st.update.stage = Stage::Fetching(v);
                    self.dirty |= topic::UPDATE;
                }
            }
            Msg::Updated(Ok(())) => {
                st.update.stage = Stage::Ready;
                self.dirty |= topic::UPDATE;
                self.keep_timer();
                self.quit();
            }
            Msg::Updated(Err(e)) => {
                if self.panel() != Some(&What::Update) {
                    self.say(tr("That did not work"), &e);
                }
                self.st.update.stage = Stage::Failed(e);
                self.dirty |= topic::UPDATE;
            }
            Msg::Agents(now) => {
                if now != st.agents {
                    self.agents(now);
                }
            }
            Msg::Wallpaper(small, accent, blurred) => {
                st.wallpaper = Some(Bitmap::new(small.w, small.h, small.bgra));
                self.walls = blurred.into_iter().map(|(id, p)| (id, Bitmap::new(p.w, p.h, p.bgra))).collect();
                let accent = accent.unwrap_or(smooth_core::color::rgb(0x7aa2f7));
                let glass = !self.walls.is_empty();
                if accent != st.accent || glass {
                    st.accent = accent;
                    self.look();
                    self.restyle();
                }
                self.dirty |= topic::WALL;
            }
            Msg::Wallpapers(v) => {
                st.wallpapers = v;
                self.dirty |= topic::WALL;
            }
            Msg::ChosenIcon(id, path) => self.set(move |c| {
                c.bar.icons.insert(id.clone(), path.clone());
            }),
            Msg::Picked(p) => self.picked(p),
        }
    }

    // The desktop around.

    /// Everything about how it looks: language, colours, motion.
    pub fn look(&mut self) {
        let (cfg, sys) = (&self.st.cfg, self.st.look);
        smooth_core::i18n::set_polish(match cfg.general.language {
            Lang::Auto => sys.polish,
            Lang::En => false,
            Lang::Pl => true,
        });
        let dark = match cfg.look.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::Auto => sys.dark,
        };
        let accent = Color::parse(&cfg.look.accent).unwrap_or(self.st.accent);
        self.motion = Motion {
            style: if cfg.look.style == MotionStyle::Calm { Style::Calm } else { Style::Springy },
            speed: match cfg.look.speed {
                MotionSpeed::Relaxed => Speed::Relaxed,
                MotionSpeed::Normal => Speed::Normal,
                MotionSpeed::Snappy => Speed::Snappy,
            },
            reduced: !sys.animations,
        };
        self.st.pal = Palette::new(dark, accent, cfg.look.tint);
    }
    /// Without transparency in Windows there is nothing to blur.
    fn solid(&self) -> bool {
        !self.st.look.transparency || self.st.cfg.look.glass == Glass::Solid
    }
    pub fn restyle(&mut self) {
        let solid = self.solid();
        for s in &mut self.screens {
            let wall = self.walls.get(&s.m.id).filter(|_| self.st.cfg.look.glass == Glass::Wallpaper);
            let _ = s.restyle(&self.st, self.motion, solid, wall);
        }
        self.dirty = topic::ALL;
    }
    pub fn wallpaper(&self) {
        let v = if self.st.cfg.look.glass == Glass::Wallpaper { self.screens.iter().map(|s| (s.m.id, s.m.x, s.m.y, s.m.w, s.m.h)).collect() } else { vec![] };
        let main = self.screens.first().map_or((0, 0), |s| (s.m.x + s.m.w / 2, s.m.y + s.m.h / 2));
        jobs::wallpaper(&self.link, main, v);
    }

    fn monitors(&self) -> Vec<util::Monitor> {
        let all = util::monitors();
        match self.run.screens {
            0 if self.st.cfg.bar.all_screens => all,
            0 => all.into_iter().take(1).collect(),
            bits => all.into_iter().enumerate().filter(|(n, _)| bits >> n & 1 == 1).map(|m| m.1).collect(),
        }
    }
    fn build(&mut self) -> Result<()> {
        self.screens.clear();
        for m in self.monitors() {
            self.screens.push(Overlay::new(&self.gfx, &self.st, &m)?);
        }
        for s in &self.screens {
            crate::drop::accept(s.input);
        }
        self.st.monitor = self.screens.first().map_or(0, |s| s.m.id);
        let px = if self.screens.iter().any(|s| s.scale > 1.55) { 96 } else { 64 };
        if crate::icons::SIZE.swap(px, Relaxed) != px {
            self.st.icons.borrow_mut().retain(|k, _| k.starts_with("tray:"));
        }
        self.restyle();
        self.reserve();
        Ok(())
    }
    /// Screens came, went or changed size.
    fn rebuild(&mut self) {
        let same = {
            let now = self.monitors();
            now.len() == self.screens.len() && now.iter().zip(&self.screens).all(|(a, b)| *a == b.m)
        };
        if same {
            if self.gfx.recover() {
                self.restyle();
            }
            return;
        }
        self.start_over();
        let _ = self.to.light.send(power::Cmd::Refresh);
    }
    pub fn start_over(&mut self) {
        self.forget_password();
        (self.shown, self.hover, self.pointer, self.focus) = (Shown::default(), None, None, None);
        self.grab = crate::input::Grab::None;
        self.gfx.recover();
        if self.build().is_ok() {
            if self.failed >= GIVE_BACK {
                self.take_over();
            }
            self.failed = 0;
        } else {
            self.after(Tick::Display, 2000);
            self.failed += 1;
            if self.failed == GIVE_BACK && !self.run.trial {
                // Nothing to show, so nobody should have to do without the real one.
                keys::stop();
                tray::stop();
                taskbar::give_back(Duration::ZERO);
            }
        }
        self.wallpaper();
        self.look_around();
    }

    /// Hide the taskbar, take the keys: whatever the settings say.
    pub fn take_over(&mut self) {
        let g = &self.st.cfg.general;
        let on = !self.run.trial;
        keys::WIN.store(on && g.win_key, Relaxed);
        keys::ALT_TAB.store(on && g.alt_tab, Relaxed);
        keys::VOLUME.store(on && g.media_keys, Relaxed);
        // The list of Windows does the job when ours has nothing to show.
        let clips = g.clips_key && self.st.cfg.feeds.clipboard;
        keys::CLIPS.store(on && clips, Relaxed);
        if on && !self.game && (g.win_key || g.alt_tab || g.media_keys || clips) {
            keys::start(self.link.post(Msg::Key));
        } else {
            keys::stop();
        }
        if on && g.replace_taskbar {
            taskbar::hide();
            self.after(Tick::Cover, 500);
            // Better before there is a tray host of ours in between, but not at any price.
            taskbar::finish(Duration::from_millis(300));
            tray::start(self.link.post(Msg::Tray));
        } else if on {
            tray::stop();
            taskbar::give_back(Duration::ZERO);
            self.st.tray.clear();
        }
        self.reserve();
    }
    /// Keep maximised windows off the bar, or keep an eye on whether they reach it.
    fn reserve(&mut self) {
        let c = &self.st.cfg;
        wins::FOLLOW.store(c.bar.hide == Hide::Covered, Relaxed);
        let on = c.bar.reserve_space && c.bar.hide == Hide::Never && c.general.replace_taskbar && !self.run.trial;
        for s in &mut self.screens {
            s.reserve(&self.st, on);
        }
    }

    pub fn refresh_apps(&mut self) {
        if self.apps_at.is_none_or(|t| t.elapsed().as_secs() > 600) {
            self.apps_at = Some(Instant::now());
            jobs::apps(&self.link);
        }
    }

    /// Exchange pins that cannot be started for the apps they stand for.
    fn mend_pins(&mut self) {
        let st = &mut self.st;
        let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        let mend = |v: &[String]| smooth_core::tasks::mend(v, &st.shortcuts, &apps);
        let (bar, start) = (st.cfg.bar.pins.as_deref().map(mend), st.cfg.bar.start_pins.as_deref().map(mend));
        st.taskbar_pins = mend(&st.taskbar_pins);
        self.set(|c| (c.bar.pins, c.bar.start_pins) = (bar, start));
    }

    /// Read the list of windows and match them with apps.
    pub fn windows(&mut self) {
        let list = self.lister.list();
        let st = &mut self.st;
        let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        let mut owner = HashMap::new();
        for w in &list {
            let id = smooth_core::tasks::match_app(&w.aumid, &w.exe, &apps).map(|i| st.apps[i].id.clone()).unwrap_or_else(|| {
                // A pinned program that is not in the app list goes by its path.
                if !w.exe.is_empty() {
                    w.exe.clone()
                } else {
                    w.aumid.clone()
                }
            });
            owner.insert(w.hwnd, id);
        }
        let pairs: Vec<(isize, String)> = list.iter().map(|w| (w.hwnd, owner[&w.hwnd].clone())).collect();
        let pins = st.pins().to_vec();
        if st.cfg.bar.pins.is_none() && self.pins_were != pins {
            // The taskbar's pins arrive after the first look at the windows, and again with better ids. An arrangement
            // of one's own is in the settings.
            smooth_core::tasks::pins_first(&mut st.order, &pins);
            self.pins_were.clone_from(&pins);
        }
        let tasks = smooth_core::tasks::arrange(&mut st.order, &pins, &pairs, &st.cfg.bar.hidden_apps);
        for id in owner.values() {
            if id.contains(":\\") && !st.apps.iter().any(|a| a.id == *id) && !st.names.contains_key(id) {
                st.names.insert(id.clone(), util::file_stem(id));
                jobs::describe(&self.link, id.clone());
            }
        }
        if tasks != st.tasks || list != st.wins {
            self.dirty |= topic::APPS;
        }
        st.attention.retain(|h| owner.contains_key(h));
        self.recent_windows.retain(|h| owner.contains_key(h));
        (st.wins, st.owner, st.tasks) = (list, owner, tasks);
        self.activated();
        if let Some(p) = &self.passing {
            if let Some(h) = self.st.wins.iter().find(|w| !w.minimized && !p.known.contains(&w.hwnd)).map(|w| w.hwnd) {
                self.pass_to(h);
            }
        }
    }

    /// Step aside on screens where something covers everything; let go of the keys during games.
    pub fn look_around(&mut self) {
        let front = wins::foreground();
        let mut covered: Vec<isize> = vec![];
        self.reached.clear();
        for s in &mut self.screens {
            let reaches = |w: &wins::Win| !w.minimized && wins::reaches(w.hwnd, s.m.id, s.area(&self.st));
            if self.st.cfg.bar.hide == Hide::Covered && self.st.wins.iter().any(reaches) {
                self.reached.push(s.m.id);
            }
            // What is in front on that screen decides, not only what has the keyboard.
            let top = self.st.wins.iter().find(|w| w.monitor == s.m.id && !w.minimized).map(|w| w.hwnd);
            // Reuse the shell's window-change pass. No island watcher or polling timer.
            let bar = &self.st.cfg.bar;
            let slim = bar.dynamic_island && bar.island_slim && top.is_some_and(wins::maximized);
            if s.slim_island != slim {
                s.slim_island = slim;
                self.dirty |= topic::PILL;
            }
            if [Some(front), top].into_iter().flatten().any(|h| wins::fullscreen(h) == Some(s.m.id)) {
                covered.push(s.m.id);
            }
        }
        let game = self.st.cfg.games.step_aside && !covered.is_empty() && {
            let exe = self.st.wins.iter().find(|w| w.hwnd == front).map(|w| w.exe.to_lowercase()).unwrap_or_default();
            let known = exe.contains("\\steamapps\\common\\") || self.st.cfg.games.exes.iter().any(|e| exe.ends_with(&e.to_lowercase()));
            wins::fullscreen(front).is_some() && known || wins::game_running()
        };
        if game != self.game {
            self.game = game;
            if game {
                self.close(false);
                keys::stop();
            } else {
                self.take_over();
            }
            for s in &self.screens {
                s.vanish(game);
            }
            self.dirty |= topic::CLOCK;
        }
        if let Some(m) = self.revealed {
            // Shown by the pointer at the edge; hidden again once the pointer is elsewhere.
            let near = !covered.contains(&m) && self.screens.iter().any(|s| s.m.id == m && self.near(s));
            let busy = self.shown.panel.is_some() || self.shown.menu.is_some() || !matches!(self.grab, crate::input::Grab::None);
            if !near && !busy {
                self.revealed = None;
            } else {
                self.after(Tick::Look, 400);
            }
        }
        if self.st.cfg.bar.dynamic_island && self.soft && self.shown.panel.as_ref().is_some_and(|p| p.what == What::Home && covered.contains(&p.monitor)) {
            self.close(false);
        }
        self.covered = covered;
        self.aside();
    }
    fn watch_edge(&self) -> bool {
        self.visible && !self.game && !self.run.hands_off && self.screens.iter().any(|s| s.side != Side::Here && !self.covered.contains(&s.m.id))
    }

    /// Show as much of the bar on each screen as is wanted there.
    pub fn aside(&mut self) {
        for n in 0..self.screens.len() {
            let id = self.screens[n].m.id;
            let full = self.covered.contains(&id);
            self.screens[n].keep_off(&self.st, full);
            let s = &self.screens[n];
            let away = full || self.st.cfg.bar.hide == Hide::Always || self.reached.contains(&id);
            // It does not leave from under the pointer, except for something that is full screen.
            if away && !full && s.side == Side::Here && self.revealed.is_none() && self.near(s) {
                self.revealed = Some(id);
                self.after(Tick::Look, 400);
            }
            let s = &self.screens[n];
            let panel = self.shown.panel.as_ref().filter(|p| p.monitor == id).map(|p| in_the_middle(&p.what));
            let cargo = self.shown.cargo.as_ref().is_some_and(|c| s.concerns(c)) || self.taking.as_ref().is_some_and(|t| s.touches(t.size, t.at));
            let menu = self.shown.menu.as_ref().is_some_and(|p| p.monitor == id);
            // The card of a screenshot is the pill still, and the rest of the bar stays away.
            let shot = panel.is_some() && self.panel() == Some(&What::Shot);
            // Nor does the pill, while it is pointed at.
            let pointed = !full && s.side == Side::Pill && matches!(self.hover, Some((w, Slot::Bar(Island::Pill), _)) if w == s.input);
            let detached = self.st.cfg.bar.dynamic_island && !full;
            let island_panel = detached && self.shown.panel.as_ref().is_some_and(|p| p.monitor == id && crate::overlay::grows_from(&p.what) == Some(Island::Pill));
            let side = Side::of(Scene {
                away,
                revealed: self.revealed == Some(id),
                used: panel == Some(false) && !shot && !island_panel || panel.is_none() && menu,
                middle: panel == Some(true) || cargo,
                news: detached || pointed || shot || self.news(full),
            });
            if s.side != side {
                if side == Side::Here {
                    taskbar::cover();
                }
                let from = self.along(&self.screens[n]);
                self.screens[n].step_aside(&self.st, self.motion, side, from);
                self.dirty |= topic::CLOCK;
            }
            if pointed && !detached {
                self.after(Tick::Look, 400);
            }
        }
        if self.watch_edge() {
            self.after(Tick::EdgeCheck, 120);
        } else {
            self.cancel(Tick::EdgeCheck);
        }
    }
    /// Has the pill something to say that is worth coming out for? Over a video only the volume is.
    fn news(&self, full: bool) -> bool {
        let (st, now) = (&self.st, Instant::now());
        let secs = Duration::from_secs(st.cfg.alerts.seconds as u64);
        // A code is offered for longer than anyone wants the pill in the way.
        let code = st.code.as_ref().is_some_and(|c| c.until > now && (c.copied || c.until - now + secs > CODE));
        let shot = st.shot.is_some_and(|s| s.until > now);
        st.volume_until.is_some_and(|t| t > now) || !full && (st.alarm.is_some() || shot || st.toast.as_ref().is_some_and(|t| t.until > now) || code)
    }
    /// Where the pointer is on the desktop. Automatic checks only pretend to have one.
    pub fn pointer(&self) -> (i32, i32) {
        if self.run.hands_off {
            self.last
        } else {
            util::cursor()
        }
    }
    /// How far the pointer is from the edge the bar is at, if it is on that screen.
    pub fn depth(&self, s: &Overlay) -> Option<i32> {
        let (x, y) = self.pointer();
        (util::monitor_at(x, y) == s.m.id).then_some(if self.st.cfg.bar.edge == Edge::Bottom { s.m.y + s.m.h - y } else { y - s.m.y })
    }
    /// Where along the bar the pointer is, if it is on that screen.
    fn along(&self, s: &Overlay) -> Option<f32> {
        let (x, y) = self.pointer();
        (util::monitor_at(x, y) == s.m.id).then(|| s.point(x - s.m.x, 0).0)
    }
    fn near(&self, s: &Overlay) -> bool {
        self.depth(s).is_some_and(|d| (d as f32) < 80.0 * s.scale)
    }

    fn power(&mut self) {
        let b = power::battery();
        if b != self.st.battery {
            self.st.battery = b;
            self.dirty |= topic::POWER;
        }
    }
    /// Give the time since the last look to the app that was in front, unless nobody was there.
    fn screen_time(&mut self) {
        let now = util::now();
        let secs = now - self.used.1;
        self.used.1 = now;
        if self.visible && (1..=300).contains(&secs) && util::idle_seconds() < 180 && !self.used.0.is_empty() {
            let id = self.used.0.clone();
            self.st.screen.add(self.st.today(), &id, secs);
            self.unsaved.screen = true;
            self.after(Tick::Save, 60_000);
            self.dirty |= topic::SCREEN;
        }
    }

    // Panels.

    pub fn panel(&self) -> Option<&What> {
        self.shown.panel.as_ref().map(|p| &p.what)
    }
    /// The screen to open something on when nobody said which.
    pub fn here(&self) -> isize {
        let (x, y) = util::cursor();
        let m = util::monitor_at(x, y);
        if self.screens.iter().any(|s| s.m.id == m) {
            m
        } else {
            self.st.monitor
        }
    }
    pub fn screen(&self, id: isize) -> Option<&Overlay> {
        self.screens.iter().find(|s| s.m.id == id)
    }

    /// Open a panel. `from`: what it belongs to; found out when not given.
    pub fn open(&mut self, what: What, monitor: Option<isize>, from: Option<Rect>) {
        self.dismiss_tray_menu();
        if what != What::Switcher && (self.panel() == Some(&What::Switcher) || self.waiting(Tick::Switcher)) {
            self.cancel_switch();
        }
        if what != What::Quick(Quick::Wifi) {
            self.forget_password();
        }
        self.close_menu();
        self.cancel(Tick::Unhover);
        // A screen that has just lost its bar cannot show anything.
        let monitor = monitor.filter(|m| self.screen(*m).is_some()).unwrap_or_else(|| match &self.shown.panel {
            Some(p) => p.monitor,
            None => self.here(),
        });
        let island = match &what {
            What::Widget(i) => *i,
            What::Weather | What::Quick(_) => Island::Status,
            What::Windows(_) => Island::Apps,
            _ => Island::Pill,
        };
        let from = from.or_else(|| {
            let s = self.screen(monitor)?;
            s.island(island).or_else(|| s.island(Island::Pill))
        });
        let fresh = self.panel() != Some(&what);
        let was = std::mem::take(&mut self.soft);
        self.shown.panel = Some(Panel { what: what.clone(), monitor, from: from.unwrap_or(rect(0.0, 0.0, 0.0, 0.0)) });
        self.passing = None;
        self.shown.tip = None;
        self.st.monitor = monitor;
        self.focus = None;
        self.set_field(None);
        if fresh || was {
            self.prepare(&what);
        }
        self.dirty |= topic::VIEW;
        if what != What::Switcher {
            if let Some(h) = self.screen(monitor).map(|s| s.input) {
                self.focus_panel(h);
            }
        }
    }
    pub fn focus_panel(&mut self, h: isize) {
        if self.run.hands_off {
            return;
        }
        let front = wins::foreground();
        if front != h {
            if !self.screens.iter().any(|s| s.input == front) {
                self.before = front;
            }
            win::focus(h);
        }
    }
    /// Open by pointing: no keyboard, and it leaves with the pointer.
    pub fn open_soft(&mut self, what: What, monitor: isize, from: Rect) {
        if what == What::Home {
            self.st.island_page = IslandPage::Home;
        }
        self.forget_password();
        self.shown.panel = Some(Panel { what, monitor, from });
        self.shown.tip = None;
        self.soft = true;
        self.dirty |= topic::VIEW;
    }
    /// Have ready what a panel is going to show.
    fn prepare(&mut self, w: &What) {
        let watch = matches!(w, What::Quick(Quick::Sound));
        let _ = self.to.audio.send(audio::Cmd::Watch(watch));
        match w {
            What::Start => {
                self.st.drafts.insert(Field::Search, TextBox::default());
                (self.st.results, self.st.selected) = (vec![], 0);
                self.set_field(Some(Field::Search));
                self.refresh_apps();
                if self.st.cfg.search.recent {
                    jobs::recent(&self.link);
                }
            }
            What::Clips => self.open_clips(),
            What::Home => {
                self.st.island_page = IslandPage::Home;
                self.st.now = util::local_now();
                self.st.day = self.st.today();
            }
            What::Quick(q) => {
                self.st.mode = power::mode();
                self.st.plans = power::plans();
                let _ = self.to.light.send(power::Cmd::Refresh);
                match q {
                    Quick::Wifi | Quick::Bluetooth => {
                        self.forget_password();
                        self.after(Tick::Rescan, 0);
                    }
                    Quick::Main => {
                        let _ = self.to.net.send(net::Cmd::Refresh);
                    }
                    _ => {}
                }
            }
            What::Update if self.st.update.release.is_none() => self.look_for_update(),
            What::Widget(Island::Wallpaper) => jobs::wallpapers(&self.link),
            What::Widget(Island::Ai) => self.after(Tick::Limits, 0),
            What::Widget(Island::ScreenTime) => {
                self.st.screen_day = 0;
                self.screen_time();
            }
            What::Widget(Island::Memory | Island::Cpu | Island::Disk | Island::Network) => {
                self.st.top.clear();
                self.later(Tick::Stats, 0);
            }
            What::Settings(_) => {
                let c = &self.st.cfg;
                for (f, t) in [(Field::Name, &c.general.name), (Field::Font, &c.look.font), (Field::Github, &c.feeds.github)] {
                    self.st.drafts.insert(f, TextBox::new(t));
                }
                self.st.autostart = crate::install::autostart();
                self.st.claude_ready = crate::install::claude_ready();
            }
            _ => {}
        }
    }
    /// Close what is open. `back`: return the keyboard to whoever had it.
    pub fn close(&mut self, back: bool) {
        self.dismiss_tray_menu();
        self.close_menu();
        self.shown.tip = None;
        let Some(p) = self.shown.panel.take() else { return };
        if p.what == What::Home {
            self.finish_alarm(false);
        }
        if p.what == What::Switcher && !self.switch_all.is_empty() {
            self.cancel_switch();
        }
        self.commit_field();
        self.set_field(None);
        self.forget_password();
        if matches!(p.what, What::Welcome(_)) && !self.st.cfg.general.welcomed {
            self.set(|c| c.general.welcomed = true);
            self.save();
        }
        let _ = self.to.audio.send(audio::Cmd::Watch(false));
        self.focus = None;
        self.soft = false;
        self.dirty |= topic::VIEW;
        self.later(Tick::Trim, 5000);
        let mine = wins::foreground();
        if back && self.before != 0 && self.screens.iter().any(|s| s.input == mine) && wins::exists(self.before) {
            wins::activate(self.before);
        }
        self.before = 0;
    }
    pub fn forget_password(&mut self) {
        self.stop_wifi_scan();
        if matches!(self.st.field, Some(Field::WifiName | Field::WifiPassword)) {
            self.st.field = None;
        }
        self.st.wifi = Default::default();
        self.st.drafts.remove(&Field::WifiName);
        self.st.drafts.remove(&Field::WifiPassword);
    }
    pub fn close_menu(&mut self) {
        self.cancel(Tick::SnipDismiss);
        if self.shown.menu.take().is_some() {
            self.focus = None;
            self.dirty |= topic::VIEW;
        }
    }
    pub fn open_menu(&mut self, what: What, monitor: isize, x: f32, y: f32) {
        self.cancel(Tick::SnipDismiss);
        self.shown.tip = None;
        self.cancel(Tick::Tip);
        self.focus = None;
        self.shown.menu = Some(Panel { what, monitor, from: rect(x, y, 0.0, 0.0) });
        self.dirty |= topic::VIEW;
        if !self.run.hands_off {
            if let Some(h) = self.screen(monitor).map(|s| s.input) {
                if wins::foreground() != h {
                    self.before = wins::foreground();
                    win::focus(h);
                }
            }
        }
    }
    /// Whether this is already open, in any of its variants.
    pub fn is_open(&self, w: &What, monitor: isize) -> bool {
        self.shown.panel.as_ref().is_some_and(|p| p.monitor == monitor && (p.what == *w || matches!((&p.what, w), (What::Quick(_), What::Quick(_)))))
    }

    // Things that happen to the user.

    fn notes(&mut self, e: notify::Event) {
        match e {
            notify::Event::Denied => self.st.notes_denied = true,
            notify::Event::All(v, new) => {
                self.st.notes_denied = false;
                self.st.notes = v;
                // Pictures of people go when their messages do.
                let notes = &self.st.notes;
                self.st.icons.borrow_mut().retain(|k, _| k.strip_prefix(FACE).is_none_or(|p| notes.iter().any(|n| n.face.as_ref().is_some_and(|f| f.path == p))));
                let fresh: Vec<_> = self.st.notes.iter().filter(|n| new.contains(&n.id) && !self.st.cfg.alerts.muted.contains(&n.aumid)).cloned().collect();
                for n in fresh.into_iter().rev() {
                    self.toast(n);
                }
            }
        }
        self.dirty |= topic::NOTES;
    }
    pub fn quiet(&self) -> bool {
        self.st.cfg.alerts.do_not_disturb || self.st.timer.as_ref().is_some_and(|t| t.focus && t.paused.is_none())
    }
    /// Let the pill say something.
    pub fn toast(&mut self, n: notify::Note) {
        // The same thing said twice: by a program and by the phone, or as a balloon that Windows
        // turns into a notification.
        let text = format!("{}\n{}", n.title, n.body);
        let again = self.said.0 == text && self.said.1.elapsed() < Duration::from_secs(4);
        self.said = (text, Instant::now());
        if again || self.told_by_shot(&n.aumid) {
            return;
        }
        // The agents of T3 Code are told about by `agents`, which knows the thread.
        if self.st.cfg.alerts.agents != Agents::Off && self.st.t3().is_some_and(|a| a.id == self.st.sender(&n)) {
            return;
        }
        let secs = Duration::from_secs(self.st.cfg.alerts.seconds as u64);
        if self.st.cfg.alerts.codes {
            if let Some(d) = smooth_core::codes::find(&format!("{}\n{}", n.title, n.body)) {
                let from = if n.title.is_empty() { n.app.clone() } else { n.title.clone() };
                self.keep(StashKind::Code { code: d.clone(), from: from.clone() });
                self.st.code = Some(Code { digits: d, from, copied: false, until: Instant::now() + CODE });
                self.dirty |= topic::PILL;
                return;
            }
        }
        if self.st.cfg.alerts.in_pill && !self.quiet() {
            self.sound(Cue::Message);
            self.st.toast = Some(Toast { note: n, until: Instant::now() + secs, to: To::Sender });
            self.dirty |= topic::NOTES;
        }
    }
    /// A message of our own.
    pub fn say(&mut self, title: &str, body: &str) {
        let n = notify::Note { id: 0, app: smooth_core::APP.into(), aumid: String::new(), title: title.into(), body: body.into(), at: util::now(), face: None };
        self.st.toast = Some(Toast { note: n, until: Instant::now() + Duration::from_secs(self.st.cfg.alerts.seconds as u64), to: To::Sender });
        crate::uia::announce(self, &format!("{title} {body}"));
        self.dirty |= topic::NOTES;
    }
    fn tray(&mut self, e: tray::Event) {
        match e {
            tray::Event::Icons(v) => {
                let mut icons = self.st.icons.borrow_mut();
                icons.retain(|k, _| !k.starts_with("tray:"));
                for (i, t) in v.iter().enumerate() {
                    let b = t.image.as_ref().map(|p| Bitmap::new(p.w, p.h, p.bgra.clone()));
                    icons.insert(format!("tray:{i}"), b);
                }
                drop(icons);
                self.st.tray = v;
                self.dirty |= topic::TRAY;
            }
            tray::Event::Balloon { hwnd, title, body } => {
                let exe = self.st.tray.iter().find(|i| i.hwnd == hwnd).and_then(|i| util::process_path(tray::owner_pid(i))).unwrap_or_default();
                let id = self.st.apps.iter().find(|a| a.target.eq_ignore_ascii_case(&exe)).map_or(exe, |a| a.id.clone());
                if !self.st.cfg.alerts.muted.contains(&id) {
                    let app = self.st.app_name(&id);
                    self.toast(notify::Note { id: 0, app, aumid: id, title, body, at: util::now(), face: None });
                }
            }
        }
    }
    /// Say when a limit is nearly used up, and when it is back.
    fn limits(&mut self) {
        let now = util::now();
        let seats = usage::seats(&self.st.cfg.ai, &self.st.accounts);
        let mut news = vec![];
        for (p, seat) in self.st.accounts.iter().zip(seats) {
            for w in &p.windows {
                let is = w.current(now);
                let was = self.used_up.insert((p.id.clone(), w.label.clone(), w.length), is.used);
                if let Some(t) = was.and_then(|was| usage::turn(was, is.used)).filter(|_| seat != Seat::Hidden) {
                    news.push((p.name.clone(), t, is));
                }
            }
        }
        if self.st.cfg.ai.warn && !self.quiet() {
            for (name, t, w) in news {
                let what = crate::views::widgets::window_name(&w);
                let limit = |used| crate::views::bar::limit(&self.st.cfg.ai, used);
                match t {
                    Turn::NearlyOut if w.resets_at > now => {
                        self.say(&format!("{name}: {}", tr("limit nearly used up")), &format!("{what}: {}, {} {}", limit(w.used), tr("resets in"), smooth_core::date::span(w.resets_at - now)))
                    }
                    Turn::NearlyOut => self.say(&format!("{name}: {}", tr("limit nearly used up")), &format!("{what}: {}", limit(w.used))),
                    Turn::Fresh => self.say(&format!("{name}: {}", tr("limit is back")), &what),
                }
            }
        }
    }
    /// Agents have moved on. What matters most is told, unless the user is looking at T3 Code anyway.
    fn agents(&mut self, now: Option<Vec<Agent>>) {
        let was = std::mem::replace(&mut self.st.agents, now);
        self.dirty |= topic::APPS | topic::PILL;
        let (Some(was), Some(now)) = (was, &self.st.agents) else { return };
        let mut news = smooth_core::agents::news(&was, now);
        news.retain(|a| a.phase.wanted(self.st.cfg.alerts.agents));
        let Some(a) = news.into_iter().max_by_key(|a| (a.phase.waits(), a.phase == Phase::Failed)).cloned() else { return };
        let app = self.st.t3().map_or(String::new(), |a| a.id.clone());
        let looking = !app.is_empty() && self.st.owner.get(&self.st.active) == Some(&app);
        if looking || self.quiet() {
            return;
        }
        let body = [crate::views::bar::doing(a.phase), a.project.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
        self.say(&a.title, &body);
        if let Some(t) = &mut self.st.toast {
            (t.note.app, t.note.aumid, t.to) = ("T3 Code".into(), app, To::Thread(a.id));
        }
    }
    // New versions.

    /// The first moments of this copy. If it is an update, or one that had to be taken back, that is worth a word.
    fn arrived(&mut self) {
        let kept = file("timer.json");
        if kept.exists() {
            let t: KeptTimer = store::load(&kept);
            let _ = std::fs::remove_file(kept);
            if let Some(ms) = t.now(util::now()) {
                let left = Duration::from_millis(ms as u64);
                self.st.timer = Some(Timer { total: t.total, ends: Instant::now() + left, paused: t.paused.then_some(left), focus: t.focus });
            }
        }
        let was = self.memory.clone();
        let own = Version::own();
        let news = self.memory.begin(own);
        if self.memory != was {
            crate::install::refresh();
            let _ = store::save(&crate::update::memory_file(), &self.memory);
        }
        // Whoever has just updated may ask at once what is new. Otherwise there is no hurry, and maybe no network yet.
        self.after(Tick::Update, if news == Some(News::Updated) { 1000 } else { 40_000 });
        // By then the old copy has seen that this one is well.
        self.after(Tick::Clean, 40_000);
        let own = own.to_string();
        match news {
            Some(News::Updated) => self.say_update(&tr("Smooth is now {}").replace("{}", &own), tr("Click to see what is new")),
            Some(News::Failed(v)) => self.say_update(&tr("Smooth {} did not start").replace("{}", &v), &tr("So this is {} again").replace("{}", &own)),
            None => {}
        }
    }
    /// A word about a version; a click on it shows more.
    fn say_update(&mut self, title: &str, body: &str) {
        self.say(title, body);
        if let Some(t) = &mut self.st.toast {
            t.to = To::Update;
            t.until += Duration::from_secs(6);
        }
    }
    pub fn look_for_update(&mut self) {
        if !self.st.update.busy() {
            self.st.update.stage = Stage::Looking;
            self.dirty |= topic::UPDATE;
            crate::update::look(&self.link);
        }
    }
    fn newest(&mut self, a: Answer) {
        let u = &mut self.st.update;
        if u.busy() {
            return;
        }
        let asked = u.stage == Stage::Looking;
        u.stage = Stage::Rest;
        match a {
            Answer::Newest(r) => (u.release, u.looked) = (Some(r), Some(util::local_now())),
            Answer::Nothing => {
                u.release = None;
                u.stage = Stage::Failed(tr("No verified UG88 release available").into());
            }
            Answer::Silence => {
                if asked {
                    u.stage = Stage::Failed(tr("GitHub does not answer").into());
                }
                self.later(Tick::Update, 30 * 60_000);
            }
        }
        self.dirty |= topic::UPDATE;
        // Told once for each version, and not while somebody wants quiet. A later look tells it then.
        let Some(v) = self.st.update.newer().map(|r| r.version) else { return };
        let looking = asked || matches!(self.panel(), Some(What::Update));
        if (looking || !self.quiet() && !self.game) && self.memory.tell(v) {
            let _ = store::save(&crate::update::memory_file(), &self.memory);
            if looking {
                return;
            }
            self.say_update(&tr("Smooth {} is here").replace("{}", &v.to_string()), tr("Click to see what is new"));
        }
    }
    /// A timer goes on in the next copy.
    fn keep_timer(&self) {
        if let Some(t) = &self.st.timer {
            let t = KeptTimer { total: t.total, left: t.left().as_millis() as i64, at: util::now(), paused: t.paused.is_some(), focus: t.focus };
            let _ = store::save(&file("timer.json"), &t);
        }
    }

    pub fn sound(&self, cue: Cue) {
        if self.st.alarm.is_none() && !self.run.hands_off && !self.game && !self.quiet() && cue.enabled(&self.st.cfg.alerts) {
            cue.play(false);
        }
    }

    fn event_reminder(&mut self) {
        let minute = self.st.now.div_euclid(60);
        if !self.st.cfg.home.calendar || self.last_event_minute == Some(minute) {
            return;
        }
        let due = self.st.due_events();
        if due.is_empty() {
            return;
        }
        self.last_event_minute = Some(minute);
        if self.quiet() || self.game {
            return;
        }
        let body = if self.st.cfg.alerts.in_pill {
            due.join(" · ")
        } else if Cue::Event.enabled(&self.st.cfg.alerts) {
            tr("Calendar").to_owned()
        } else {
            return;
        };
        self.start_alarm(Alarm { title: tr("Starting now").into(), body, cue: Cue::Event });
    }

    fn timer_done(&mut self) {
        let Some(t) = self.st.timer.take() else { return };
        self.start_alarm(Alarm {
            title: if t.focus { tr("Focus is over") } else { tr("Time is up") }.into(),
            body: smooth_core::date::exact(t.total),
            cue: if t.focus { Cue::Focus } else { Cue::Timer },
        });
    }

    fn start_alarm(&mut self, alarm: Alarm) {
        if self.st.alarm.is_some() {
            self.st.snoozed.push((Instant::now() + Duration::from_secs(4), alarm));
            self.schedule_snooze();
            return;
        }
        if !self.run.hands_off && !self.game && !self.quiet() && alarm.cue.enabled(&self.st.cfg.alerts) {
            alarm.cue.play(true);
        }
        crate::uia::announce(self, &format!("{} {}", alarm.title, alarm.body));
        self.st.alarm = Some(alarm);
        self.later(Tick::Alarm, 4000);
        self.dirty |= topic::TIMER | topic::PILL;
    }

    pub fn schedule_snooze(&mut self) {
        self.cancel(Tick::Snooze);
        if let Some(when) = self.st.snoozed.iter().map(|s| s.0).min() {
            self.at(Tick::Snooze, when);
        }
    }

    pub fn finish_alarm(&mut self, snooze: bool) {
        let Some(alarm) = self.st.alarm.take() else { return };
        self.cancel(Tick::Alarm);
        if !self.run.hands_off {
            crate::sounds::silence();
        }
        if snooze {
            self.st.snoozed.push((Instant::now() + Duration::from_secs(300), alarm));
            self.schedule_snooze();
        }
        self.dirty |= topic::TIMER | topic::PILL;
    }

    // Settings and files.

    /// Change the settings and do whatever follows from the change.
    pub fn set(&mut self, f: impl FnOnce(&mut Config)) {
        let was = self.st.cfg.clone();
        f(&mut self.st.cfg);
        self.st.cfg.repair();
        let now = self.st.cfg.clone();
        if was == now {
            return;
        }
        let island_changed = was.bar.dynamic_island != now.bar.dynamic_island;
        if island_changed {
            self.st.island_page = IslandPage::Home;
        }
        if island_changed || self.st.alarm.as_ref().is_some_and(|a| a.cue.enabled(&was.alerts) && !a.cue.enabled(&now.alerts)) {
            self.finish_alarm(false);
        }
        if !now.home.stopwatch && self.st.watch.since.is_some() {
            self.st.watch.toggle(Instant::now());
        }
        if island_changed || was.bar.island_hover != now.bar.island_hover {
            if matches!(self.hover, Some((_, Slot::Bar(Island::Pill), _))) {
                self.cancel(Tick::Tip);
            }
            if self.soft && self.panel() == Some(&What::Home) {
                self.cancel(Tick::Unhover);
                self.close(false);
            }
        }
        if island_changed || was.bar.island_slim != now.bar.island_slim {
            if now.bar.dynamic_island && now.bar.island_slim {
                self.look_around();
            } else {
                for screen in &mut self.screens {
                    screen.slim_island = false;
                }
            }
        }
        self.unsaved.config = true;
        self.after(Tick::Save, 400);
        if was.look != now.look || was.general.language != now.general.language {
            if was.look.font != now.look.font {
                self.gfx.shared.set_family(&now.look.font);
            }
            self.look();
            if was.look.glass != now.look.glass {
                self.wallpaper();
            }
            // Motion preferences apply to the next interaction without replacing
            // the surfaces under the pointer.
            if was.look.theme != now.look.theme
                || was.look.accent != now.look.accent
                || was.look.glass != now.look.glass
                || was.look.font != now.look.font
                || was.general.language != now.general.language
            {
                // Paint the new text and its backdrop in the same frame.
                self.after(Tick::Restyle, 0);
            } else if was.look.tint != now.look.tint {
                // Coalesce the stream of updates from the tint slider.
                self.after(Tick::Restyle, 25);
            }
        }
        if was.general.size != now.general.size || was.bar.edge != now.bar.edge || was.bar.all_screens != now.bar.all_screens {
            let open = self.shown.panel.clone();
            let scroll = open.as_ref().and_then(|p| self.screen(p.monitor)?.surface(Slot::Sheet)).map_or(0.0, |s| s.page.scroll_offset());
            self.start_over();
            // A layout preview should not replay the startup animation.
            for screen in &mut self.screens {
                screen.restore_scroll = Some(scroll);
            }
            // Stay in the settings while trying things out.
            if let Some(p) = open {
                self.open(p.what, Some(p.monitor), None);
            }
        }
        let g = |c: &Config| {
            let g = &c.general;
            (g.replace_taskbar, g.win_key, g.alt_tab, g.media_keys, g.clips_key && c.feeds.clipboard, c.bar.reserve_space, c.bar.hide)
        };
        if g(&was) != g(&now) {
            self.take_over();
            self.look_around();
        }
        if was.weather.town != now.weather.town {
            self.st.weather = None;
            self.st.towns.clear();
            self.later(Tick::Weather, 0);
        }
        if was.feeds.calendars != now.feeds.calendars {
            self.calendar_revision += 1;
            self.st.events.clear();
            self.st.calendar_page = None;
            self.later(Tick::Calendars, 0);
        }
        if was.alerts.agents != now.alerts.agents {
            self.after(Tick::Agents, 0);
        }
        if was.ai != now.ai {
            self.after(Tick::Limits, 0);
        }
        if now.general.updates && !was.general.updates {
            self.look_for_update();
        }
        if was.feeds.github != now.feeds.github {
            self.st.github.clear();
            self.later(Tick::Github, 0);
        }
        if was.bar.pins != now.bar.pins || was.bar.hidden_apps != now.bar.hidden_apps {
            self.windows();
        }
        if was.bar.pins != now.bar.pins || was.bar.start_pins != now.bar.start_pins {
            crate::search::pins_changed(&mut self.st);
        }
        if was.bar.icons != now.bar.icons || was.bar.magnify != now.bar.magnify {
            self.after(Tick::Restyle, 0);
        }
        self.dirty = topic::ALL;
    }

    pub fn save(&mut self) {
        let u = std::mem::take(&mut self.unsaved);
        let st = &self.st;
        let mut ok = true;
        if u.config {
            ok &= st.cfg.save(&file("config.toml")).is_ok();
        }
        if u.jots {
            if let Some(notes) = &st.jots {
                ok &= store::save(&file("quick-notes.json"), notes).is_ok();
            }
        }
        if u.todos {
            ok &= store::save(&file("todos.json"), &st.todos).is_ok();
        }
        if u.own {
            ok &= store::save(&file("events.json"), &st.own).is_ok();
        }
        if u.stash {
            ok &= store::save(&file("stash.json"), &st.stash).is_ok();
        }
        if u.screen {
            ok &= store::save(&file("screen.json"), &st.screen).is_ok();
        }
        if !ok {
            // The disk may be full or busy; what is not written yet is not forgotten.
            self.unsaved = u;
            self.later(Tick::Save, 30_000);
        }
    }

    pub fn quit(&mut self) {
        self.quit = true;
    }
    fn leave(&mut self) {
        self.finish_alarm(false);
        self.screen_time();
        self.save();
        audio::stop_listening();
        keys::stop();
        tray::stop();
        self.screens.clear();
        if !self.run.trial {
            taskbar::give_back(Duration::from_secs(2));
        }
    }

    // For the parts of the program that live in other files.

    pub fn link_host(&self) -> isize {
        self.host
    }
    /// Whose keyboard it was before a panel took it, or 0.
    pub fn before(&self) -> isize {
        self.before
    }
}

/// Start the interface and stay in it until the end.
pub fn start(run: Run) -> Result<()> {
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
    // Animations need it for as long as the thread runs.
    let _queue =
        unsafe { CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })? };
    // For dragging things onto the bar.
    unsafe { windows::Win32::System::Ole::OleInitialize(None)? };
    App::new(run)?.main_loop();
    Ok(())
}
