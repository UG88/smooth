//! Wi-Fi stays in Quick settings. Windows holds saved keys. Only the text
//! entered in this form can be revealed or encoded into a QR code.
use crate::app::{App, Tick};
use crate::state::{Act, Field, Quick, State, What};
use crate::ui::{g, Kind, Ui};
use crate::views::topic;
use qrcodegen::{QrCode, QrCodeEcc};
use smooth_core::color::Color;
use smooth_core::edit::TextBox;
use smooth_core::i18n::tr;
use smooth_core::{rect, Rect};
use smooth_platform::net::{Cmd, Details, Nearby, Security};

const QR: char = '\u{ED14}';
// Static shell targets. Never send network names or passwords to a URI handler.
pub const PICKER: &str = "ms-availablenetworks:";
pub const SETTINGS: &str = "ms-settings:network-wifi";
pub const KNOWN: &str = "ms-settings:network-wifisettings";
pub const LOCATION: &str = "ms-settings:privacy-location";

#[derive(Default)]
pub struct Panel {
    pub security: Security,
    pub reveal: bool,
    pub message: Option<&'static str>,
    hidden: bool,
    automatic: bool,
    page: Page,
    from_saved: bool,
}

#[derive(Default)]
enum Page {
    #[default]
    List,
    Saved,
    Manage(String),
    Confirm(String),
    Form {
        share: bool,
    },
    Code {
        share: bool,
        qr: QrCode,
    },
}

#[derive(Clone)]
pub enum Action {
    Back,
    Done,
    Add,
    Saved,
    Live(bool),
    JoinNearby(String, Security),
    Share(String),
    Manage(String),
    Confirm(String),
    Forget(String),
    Connect(String),
    Disconnect,
    Refresh,
    Security(Security),
    Hidden,
    Automatic,
    Reveal,
    Submit,
    Code,
}

impl Panel {
    pub fn nested(&self) -> bool {
        !matches!(self.page, Page::List)
    }
    fn details<'a>(&self, st: &'a State) -> Details<'a> {
        Details { ssid: st.draft(Field::WifiName), password: st.draft(Field::WifiPassword), security: self.security, hidden: self.hidden, automatic: self.automatic }
    }
}

fn act(a: Action) -> Act {
    Act::WifiMenu(a)
}

impl App {
    pub fn live_wifi(&self) -> bool {
        self.panel() == Some(&What::Quick(Quick::Wifi)) && self.st.wifi.can_scan(&self.st)
    }

    pub fn stop_wifi_scan(&mut self) {
        if self.waiting(Tick::WifiResults) || !matches!(self.st.net.nearby, Nearby::Idle) {
            self.cancel(Tick::WifiResults);
            self.st.net.nearby = Nearby::Idle;
            let _ = self.to.net.send(Cmd::ClearScan);
        }
    }

    pub fn wifi_action(&mut self, action: Action) {
        use Action::*;
        if self.panel() != Some(&What::Quick(Quick::Wifi)) {
            return;
        }
        self.dirty |= topic::VIEW | topic::EDIT;
        self.focus = None;
        self.st.wifi.message = None;
        let was_home = !self.st.wifi.nested();
        let send = |app: &App, cmd| {
            let _ = app.to.net.send(cmd);
        };
        match action {
            Back => {
                self.st.wifi.reveal = false;
                match &self.st.wifi.page {
                    Page::Code { share, .. } => self.st.wifi.page = Page::Form { share: *share },
                    Page::Confirm(name) => self.st.wifi.page = Page::Manage(name.clone()),
                    Page::Manage(_) if self.st.wifi.from_saved => self.st.wifi.page = Page::Saved,
                    Page::List => self.open(What::Quick(Quick::Main), None, None),
                    _ => self.forget_password(),
                }
            }
            Done => self.forget_password(),
            Saved => {
                self.st.wifi.page = Page::Saved;
                send(self, Cmd::Profiles);
            }
            Live(on) => {
                self.set(|c| c.general.live_wifi = on);
                self.stop_wifi_scan();
                if on {
                    self.later(Tick::Rescan, 0);
                }
            }
            JoinNearby(ssid, security) => {
                self.forget_password();
                self.st.wifi.security = security;
                self.st.wifi.page = Page::Form { share: false };
                self.st.drafts.insert(Field::WifiName, TextBox::new(&ssid));
                if security != smooth_platform::net::Security::Open {
                    self.set_field(Some(Field::WifiPassword));
                }
            }
            Add | Share(_) => {
                self.forget_password();
                let name = if let Share(n) = action { Some(n) } else { None };
                self.st.wifi.page = Page::Form { share: name.is_some() };
                if let Some(n) = name {
                    self.st.drafts.insert(Field::WifiName, TextBox::new(&n));
                    self.set_field(Some(Field::WifiPassword));
                } else {
                    self.set_field(Some(Field::WifiName));
                }
            }
            Manage(name) => {
                self.st.wifi.from_saved = matches!(self.st.wifi.page, Page::Saved);
                self.st.wifi.page = Page::Manage(name);
            }
            Confirm(name) => self.st.wifi.page = Page::Confirm(name),
            Forget(name) => {
                if matches!(&self.st.wifi.page,Page::Confirm(current) if current==&name) {
                    send(self, Cmd::Forget(name));
                    self.forget_password();
                }
            }
            Refresh => {
                if self.live_wifi() && !self.waiting(Tick::WifiResults) {
                    self.stop_wifi_scan();
                    self.later(Tick::Rescan, 0);
                } else {
                    send(self, Cmd::Profiles);
                }
            }
            Connect(name) => {
                if self.st.net.joining.is_none() {
                    send(self, Cmd::Join(name, None));
                }
                self.forget_password();
            }
            Disconnect => {
                send(self, Cmd::Disconnect);
                self.forget_password();
            }
            Security(s) => {
                self.st.wifi.security = s;
                self.st.wifi.reveal = false;
                if s == smooth_platform::net::Security::Open {
                    self.set_field(None);
                    self.st.drafts.remove(&Field::WifiPassword);
                    self.st.wifi.automatic = false;
                }
            }
            Hidden => self.st.wifi.hidden ^= true,
            Automatic => self.st.wifi.automatic ^= true,
            Reveal => {
                self.st.toggle_wifi_password();
                if matches!(self.st.wifi.page, Page::Form { .. }) && self.st.wifi.security != smooth_platform::net::Security::Open {
                    self.set_field(Some(Field::WifiPassword));
                }
            }
            Code | Submit => {
                let Page::Form { share } = self.st.wifi.page else { return };
                let details = self.st.wifi.details(&self.st);
                if let Err(error) = details.validate() {
                    self.st.wifi.message = Some(error);
                    return;
                }
                if share || matches!(action, Code) {
                    match QrCode::encode_text(&details.qr_text(), QrCodeEcc::Medium) {
                        Ok(qr) => {
                            self.set_field(None);
                            self.st.wifi.reveal = false;
                            self.st.wifi.page = Page::Code { share, qr };
                        }
                        Err(_) => self.st.wifi.message = Some("Could not create QR code"),
                    }
                } else if self.st.net.wifi == Some(false) {
                    self.st.wifi.message = Some("Wi-Fi is off");
                } else if self.st.net.joining.is_some() {
                    self.st.wifi.message = Some("A connection is already in progress");
                } else if self.st.net.saved.iter().flatten().any(|p| p.name == details.ssid) {
                    self.st.wifi.message = Some("Already saved. Use the saved network.");
                } else if let Ok(cmd) = details.join() {
                    send(self, cmd);
                    self.forget_password();
                }
            }
        }
        if self.st.wifi.nested() {
            self.stop_wifi_scan();
        } else if !was_home && self.live_wifi() {
            self.later(Tick::Rescan, 0);
        }
    }
}

impl Panel {
    fn can_scan(&self, st: &State) -> bool {
        st.cfg.general.live_wifi && !self.nested() && st.net.wifi == Some(true) && st.net.joining.is_none()
    }
}

impl State {
    fn toggle_wifi_password(&mut self) {
        self.wifi.reveal = !self.wifi.reveal && self.wifi.security != Security::Open && matches!(self.wifi.page, Page::Form { .. } | Page::Code { .. }) && !self.draft(Field::WifiPassword).is_empty();
    }
}

pub fn draw(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    let p = &st.wifi;
    let n = &st.net;
    let mut top = a.cut_top(36.0);
    ui.icon_button(top.cut_left(34.0), g::BACK, tr("Back"), act(Action::Back));
    top.cut_left(8.0);
    let title = match &p.page {
        Page::List => {
            if let Some(on) = n.wifi {
                ui.toggle(top.cut_right(48.0), on, "Wi-Fi", Act::Wifi(!on));
            }
            ui.button(top.cut_right(160.0).inset(6.0, 1.0), Some(g::SETTINGS), tr("Wi-Fi settings"), Kind::Normal, Act::Url(SETTINGS.into()));
            "Wi-Fi"
        }
        Page::Saved => {
            ui.icon_button(top.cut_right(34.0), g::RESTART, tr("Refresh"), act(Action::Refresh));
            tr("Saved networks")
        }
        Page::Form { share: false } => tr("Add network"),
        Page::Form { share: true } => tr("Share Wi-Fi"),
        Page::Code { .. } => tr("Wi-Fi QR code"),
        Page::Manage(_) => tr("Saved network"),
        Page::Confirm(_) => tr("Forget network?"),
    };
    ui.text(title, top, 15.0, 600, ui.c.text);
    a.cut_top(12.0);
    match &p.page {
        Page::List => list(ui, a),
        Page::Saved => saved(ui, a),
        Page::Form { share } => form(ui, a, *share),
        Page::Code { qr, .. } => code(ui, a, qr),
        Page::Manage(name) | Page::Confirm(name) => {
            let connected = n.wireless && name == &n.name;
            ui.center(name, a.cut_top(68.0), 18.0, 600, ui.c.text);
            if matches!(p.page, Page::Confirm(_)) {
                ui.center(tr("This removes the saved profile from Windows."), a.cut_top(34.0), 12.5, 400, ui.c.dim);
                ui.center(tr("You may need the password to reconnect."), a.cut_top(24.0), 12.5, 400, ui.c.dim);
                a.cut_top(18.0);
                ui.button(a.cut_top(42.0), Some(g::DELETE), tr("Forget network"), Kind::Normal, act(Action::Forget(name.clone())));
                a.cut_top(10.0);
                ui.button(a.cut_top(42.0), None, tr("Cancel"), Kind::Primary, act(Action::Back));
            } else {
                let (target, guide) = if connected {
                    (SETTINGS, tr("In Windows, open this network’s properties and select Show next to Wi-Fi network password."))
                } else {
                    (KNOWN, tr("In Windows, select this saved network, then select Show next to Wi-Fi network password."))
                };
                ui.button(a.cut_top(42.0), Some(g::KEY), if connected { tr("Wi-Fi settings") } else { tr("Manage known networks") }, Kind::Primary, Act::Url(target.into()));
                a.cut_top(10.0);
                ui.para(guide, a.cut_top(60.0).inset(5.0, 0.0), 12.5, ui.c.dim);
                ui.button(a.cut_top(42.0), Some(QR), tr("Create QR from a password"), Kind::Normal, act(Action::Share(name.clone())));
                a.cut_top(10.0);
                if connected {
                    ui.button(a.cut_top(42.0), None, tr("Disconnect"), Kind::Normal, act(Action::Disconnect));
                } else if n.wifi != Some(false) && n.joining.is_none() {
                    ui.button(a.cut_top(42.0), Some(g::WIFI[4]), tr("Connect"), Kind::Normal, act(Action::Connect(name.clone())));
                }
                if n.saved.iter().flatten().any(|s| s.name == *name && !s.managed) {
                    a.cut_top(10.0);
                    ui.button(a.cut_top(42.0), Some(g::DELETE), tr("Forget network"), Kind::Normal, act(Action::Confirm(name.clone())));
                }
            }
        }
    }
}

fn list(ui: &mut Ui, mut a: Rect) {
    let n = &ui.st.net;
    let c = ui.c;
    let connected = n.wireless && n.wifi != Some(false);
    let row = a.cut_top(68.0);
    ui.p.fill(row, 16.0, c.accent.alpha(0.14));
    let mut text = row.inset(12.0, 0.0);
    let icon = text.cut_left(38.0).center(36.0, 36.0);
    ui.p.circle(icon.cx(), icon.cy(), 18.0, c.accent);
    ui.p.icon(g::WIFI[if connected { n.bars.min(4) as usize } else { 0 }], icon, 16.0, c.on_accent);
    text.cut_left(10.0);
    if connected {
        ui.button(text.cut_right(95.0).center(95.0, 32.0), None, tr("Disconnect"), Kind::Normal, act(Action::Disconnect));
        text.cut_right(6.0);
    } else if n.joining.is_some() {
        ui.button(text.cut_right(80.0).center(80.0, 32.0), None, tr("Cancel"), Kind::Normal, act(Action::Disconnect));
    }
    let title = if connected && !n.name.is_empty() { &n.name } else { "Wi-Fi" };
    let sub = if n.wifi == Some(false) {
        tr("Wi-Fi is off")
    } else if connected {
        if n.wifi_online {
            tr("Internet access")
        } else {
            tr("No internet")
        }
    } else {
        tr("Not connected")
    };
    text.cut_top(11.0);
    ui.text(title, text.cut_top(24.0), 14.0, 600, c.text);
    ui.text(sub, text.cut_top(20.0), 12.0, 400, c.dim);
    a.cut_top(10.0);
    let mut actions = a.cut_top(38.0);
    if connected && !n.name.is_empty() {
        let share = actions.cut_right(168.0);
        actions.cut_right(8.0);
        ui.button(share, Some(QR), tr("Password & QR"), Kind::Normal, act(Action::Manage(n.name.clone())));
    }
    ui.button(actions, Some(g::PIN), tr("Saved networks"), Kind::Normal, act(Action::Saved));
    a.cut_top(8.0);
    let live = ui.st.cfg.general.live_wifi;
    let mut heading = a.cut_top(44.0);
    let mut switch = heading.cut_right(108.0);
    ui.toggle(switch, live, tr("Live list"), act(Action::Live(!live)));
    switch.cut_right(46.0);
    ui.center(tr("Live list"), switch, 12.0, 500, c.dim);
    if live {
        ui.icon_button(heading.cut_right(34.0).center(30.0, 30.0), g::RESTART, tr("Refresh"), act(Action::Refresh));
    }
    ui.text(tr("Nearby networks"), heading.inset(4.0, 0.0), 13.0, 600, c.text);
    let buttons = a.cut_bottom(38.0).columns(2, 8.0);
    ui.button(buttons[0], Some(g::WINDOW), tr("Windows picker"), if live { Kind::Normal } else { Kind::Primary }, Act::Url(PICKER.into()));
    ui.button(buttons[1], Some(g::ADD), tr("Add network"), Kind::Normal, act(Action::Add));
    a.cut_bottom(8.0);
    if let Some(name) = &n.joining {
        ui.center(&format!("{} · {}", tr("Connecting…"), name), a.cut_bottom(28.0), 12.0, 500, c.accent);
    } else if let Some(error) = n.error {
        ui.center(tr(error), a.cut_bottom(28.0), 12.0, 500, c.warn);
    }
    if n.wifi == Some(false) {
        ui.empty(a, g::WIFI[0], tr("Wi-Fi is off"), tr("Turn on Wi-Fi to find networks"));
    } else if !live || matches!(n.nearby, Nearby::Denied) {
        ui.card(a);
        let mut content = a.inset(16.0, 12.0);
        ui.text(if live { tr("Location access required") } else { tr("Live list is off") }, content.cut_top(26.0), 14.0, 600, c.text);
        let button = content.cut_bottom(34.0);
        ui.button(button, Some(g::SETTINGS), tr("Location settings"), Kind::Normal, Act::Url(LOCATION.into()));
        content.cut_top(4.0);
        ui.para(tr("To see nearby networks here, allow location for desktop apps in Windows and turn on Live list. The Windows picker works with location off."), content, 12.5, c.dim);
    } else {
        match &n.nearby {
            Nearby::Unavailable => ui.empty(a, g::INFO, tr("Nearby networks unavailable"), tr("Refresh to try again")),
            Nearby::Ready(rows) if rows.is_empty() => ui.empty(a, g::WIFI[0], tr("No other networks found"), tr("Refresh to try again")),
            Nearby::Ready(rows) => ui.out.body = Some((a, rows.len() as f32 * 52.0)),
            _ => ui.center(tr("Looking for networks…"), a, 13.0, 400, c.dim),
        }
    }
}

fn saved(ui: &mut Ui, mut a: Rect) {
    let n = &ui.st.net;
    ui.button(a.cut_bottom(38.0), Some(g::SETTINGS), tr("Manage known networks"), Kind::Normal, Act::Url(KNOWN.into()));
    a.cut_bottom(10.0);
    if let Some(error) = n.error {
        ui.center(tr(error), a.cut_top(28.0), 12.0, 500, ui.c.warn);
    } else {
        ui.center(tr("Saved networks may be out of range."), a.cut_top(28.0), 12.0, 400, ui.c.dim);
    }
    match n.saved.as_deref() {
        None => ui.empty(a, g::INFO, tr("Saved networks unavailable"), tr("Refresh to try again")),
        Some([]) => ui.empty(a, g::WIFI[4], tr("No saved networks"), tr("Add a network by name")),
        Some(profiles) => ui.out.body = Some((a, profiles.len() as f32 * 52.0)),
    }
}

pub fn rows(ui: &mut Ui, mut a: Rect) {
    let n = &ui.st.net;
    if matches!(ui.st.wifi.page, Page::List) {
        let Nearby::Ready(networks) = &n.nearby else { return };
        for item in networks {
            let r = a.cut_top(52.0).inset(0.0, 3.0);
            ui.card(r);
            let (label, action) = if let Some(profile) = &item.profile {
                (tr("Connect"), act(Action::Connect(profile.clone())))
            } else if let Some(security) = item.security {
                (tr("Join"), act(Action::JoinNearby(item.ssid.clone(), security)))
            } else {
                ("Windows", Act::Url(PICKER.into()))
            };
            let mut row = r.inset(10.0, 0.0);
            let button = row.cut_right(88.0).center(86.0, 30.0);
            let auth = match item.security {
                Some(Security::Wpa2) => "WPA2",
                Some(Security::Wpa3) => "WPA3",
                Some(Security::Open) => tr("Open network"),
                None => tr("Other security"),
            };
            let hint = format!("{} · {}%", auth, item.signal);
            let spot = ui.spot(row, &item.ssid, 12.0, action.clone());
            spot.detail = hint.clone();
            ui.button(button, None, label, Kind::Normal, action).detail = item.ssid.clone();
            ui.p.icon(g::WIFI[item.signal.div_ceil(25).min(4) as usize], row.cut_left(28.0), 15.0, ui.c.accent);
            row.cut_left(6.0);
            row.cut_top(3.0);
            ui.text(&item.ssid, row.cut_top(21.0), 13.0, 600, ui.c.text);
            ui.text(&hint, row.cut_top(17.0), 11.5, 400, ui.c.dim);
        }
        return;
    }
    for item in n.saved.iter().flatten() {
        let name = &item.name;
        let active = n.wireless && n.name == *name;
        let mut row = a.cut_top(52.0).inset(0.0, 3.0);
        ui.card(row);
        let action = act(Action::Manage(name.clone()));
        let arrow = row.cut_right(36.0);
        ui.p.icon(g::RIGHT, arrow, 11.0, ui.c.dim);
        if !active && n.wifi != Some(false) && n.joining.is_none() {
            let b = row.cut_right(90.0).center(86.0, 30.0);
            ui.button(b, None, tr("Connect"), Kind::Normal, act(Action::Connect(name.clone()))).detail = name.clone();
        }
        ui.spot(row, name, 12.0, action.clone());
        ui.spot(arrow, tr("Manage network"), 12.0, action).detail = name.clone();
        row.cut_left(12.0);
        ui.p.icon(if active { g::CHECK } else { g::PIN }, row.cut_left(20.0), 14.0, if active { ui.c.accent } else { ui.c.dim });
        row.cut_left(9.0);
        ui.text(name, row.inset(2.0, 0.0), 13.0, if active { 600 } else { 400 }, ui.c.text);
    }
}

fn form(ui: &mut Ui, mut a: Rect, share: bool) {
    let p = &ui.st.wifi;
    let c = ui.c;
    let buttons = a.cut_bottom(40.0);
    ui.field(a.cut_top(42.0), Field::WifiName, tr("Network name (SSID)"), Some(g::WIFI[4]), 13.5);
    a.cut_top(12.0);
    let modes = [("WPA2", Security::Wpa2), ("WPA3", Security::Wpa3), (tr("Open network"), Security::Open)];
    ui.segments(a.cut_top(38.0), &modes.map(|(s, kind)| (s.into(), p.security == kind, act(Action::Security(kind)))));
    a.cut_top(12.0);
    if p.security != Security::Open {
        let mut r = a.cut_top(42.0);
        if !ui.st.draft(Field::WifiPassword).is_empty() {
            ui.button(r.cut_right(72.0), None, if p.reveal { tr("Hide") } else { tr("Show") }, Kind::Normal, act(Action::Reveal));
            r.cut_right(8.0);
        }
        ui.field(r, Field::WifiPassword, tr("Password"), Some(g::KEY), 13.5);
    } else {
        ui.center(tr("Anyone can join an open network."), a.cut_top(42.0), 12.5, 400, c.warn);
    }
    a.cut_top(8.0);
    let option = |ui: &mut Ui, r: Rect, label: &str, on: bool, action| {
        ui.text(label, r.inset(5.0, 0.0), 13.0, 400, c.text);
        ui.toggle(r, on, label, act(action));
    };
    option(ui, a.cut_top(38.0), tr("Hidden network"), p.hidden, Action::Hidden);
    if !share && p.security != Security::Open {
        option(ui, a.cut_top(38.0), tr("Connect automatically"), p.automatic, Action::Automatic);
    }
    let hint = if share { tr("Enter the network details to share. Smooth cannot read saved passwords.") } else { tr("Windows saves this profile after you connect.") };
    let note = a.inset(5.0, 6.0);
    ui.para(p.message.map(tr).unwrap_or(hint), note, 12.0, if p.message.is_some() { c.warn } else { c.dim });
    if share {
        ui.button(buttons, Some(QR), tr("Show QR code"), Kind::Primary, act(Action::Code));
    } else {
        let b = buttons.columns(2, 8.0);
        ui.button(b[0], Some(QR), tr("Show QR code"), Kind::Normal, act(Action::Code));
        ui.button(b[1], None, tr("Connect"), Kind::Primary, Act::Submit(Field::WifiPassword));
    }
}

fn code(ui: &mut Ui, mut a: Rect, qr: &QrCode) {
    let st = ui.st;
    ui.center(st.draft(Field::WifiName), a.cut_top(26.0), 15.0, 600, ui.c.text);
    let done = a.cut_bottom(36.0);
    ui.button(done, None, tr("Done"), Kind::Primary, act(Action::Done));
    let height = if st.wifi.reveal { ui.p.height(st.draft(Field::WifiPassword), 12.0, 400, a.w - 88.0) + 12.0 } else { 50.0 };
    let mut row = a.cut_bottom(height.clamp(50.0, 90.0));
    if st.wifi.security != Security::Open {
        let label = if st.wifi.reveal { tr("Hide") } else { tr("Show") };
        ui.button(row.cut_right(72.0).center(72.0, 32.0), None, label, Kind::Normal, act(Action::Reveal));
        row.cut_right(8.0);
        if st.wifi.reveal {
            ui.para(st.draft(Field::WifiPassword), row.inset(4.0, 5.0), 12.0, ui.c.text);
        } else {
            ui.text(tr("Password hidden"), row.inset(4.0, 0.0), 12.5, 400, ui.c.dim);
        }
    } else {
        ui.center(tr("Open network"), row, 12.0, 400, ui.c.dim);
    }
    ui.center(tr("Scan to join. Share only with people you trust."), a.cut_bottom(24.0), 11.5, 400, ui.c.dim);
    // Four white modules on each side. Snap whole runs to device pixels.
    let scale = ui.p.scale;
    let modules = qr.size() + 8;
    let unit = (a.w.min(a.h) * scale / modules as f32).floor().max(1.0);
    let side = modules as f32 * unit;
    let x = (a.cx() * scale - side / 2.0).round();
    let y = (a.cy() * scale - side / 2.0).round();
    ui.p.fill(rect(x / scale, y / scale, side / scale, side / scale), 0.0, Color::WHITE);
    for j in 0..qr.size() {
        let mut i = 0;
        while i < qr.size() {
            if !qr.get_module(i, j) {
                i += 1;
                continue;
            }
            let start = i;
            while i < qr.size() && qr.get_module(i, j) {
                i += 1;
            }
            let block = rect((x + (start + 4) as f32 * unit) / scale, (y + (j + 4) as f32 * unit) / scale, (i - start) as f32 * unit / scale, unit / scale);
            ui.p.fill(block, 0.0, Color::BLACK);
        }
    }
}

pub fn demo(st: &mut State, view: &str) {
    if view == "wifi-saved" {
        st.wifi.page = Page::Saved;
        return;
    }
    if matches!(view, "wifi-live" | "wifi-denied") {
        st.cfg.general.live_wifi = true;
        st.net.nearby = if view == "wifi-denied" {
            Nearby::Denied
        } else {
            Nearby::Ready(vec![
                smooth_platform::net::Network { ssid: "Studio".into(), signal: 95, profile: Some("Studio".into()), security: Some(Security::Wpa2) },
                smooth_platform::net::Network { ssid: "West Wing".into(), signal: 74, profile: None, security: Some(Security::Wpa3) },
                smooth_platform::net::Network { ssid: "Visitor".into(), signal: 45, profile: None, security: Some(Security::Open) },
            ])
        };
        return;
    }
    if view == "wifi-manage" {
        st.wifi.page = Page::Manage("Lighthouse".into());
        return;
    }
    st.drafts.insert(Field::WifiName, TextBox::new("Lighthouse"));
    if view != "wifi-empty" {
        st.drafts.insert(Field::WifiPassword, TextBox::new("demo-wifi-123"));
    }
    st.wifi.page =
        if view.starts_with("wifi-qr") { Page::Code { share: false, qr: QrCode::encode_text(&st.wifi.details(st).qr_text(), QrCodeEcc::Medium).unwrap() } } else { Page::Form { share: false } };
    if view.ends_with("-show") {
        st.toggle_wifi_password();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(view: &str) -> State {
        let mut st = State::new(Default::default(), smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false });
        demo(&mut st, view);
        st
    }
    #[test]
    fn scan_requires_opt_in_and_stops_outside_nearby_page() {
        let mut st = sample("wifi-saved");
        st.net.wifi = Some(true);
        st.wifi.page = Page::List;
        assert!(!st.wifi.can_scan(&st));
        st.cfg.general.live_wifi = true;
        assert!(st.wifi.can_scan(&st));
        st.net.wifi = Some(false);
        assert!(!st.wifi.can_scan(&st));
        st.net.wifi = Some(true);
        st.net.joining = Some("Studio".into());
        assert!(!st.wifi.can_scan(&st));
        st.net.joining = None;
        for page in [Page::Saved, Page::Manage("Studio".into()), Page::Form { share: true }] {
            st.wifi.page = page;
            assert!(!st.wifi.can_scan(&st));
        }
    }
    #[test]
    fn show_hide_only_changes_visibility_of_the_entered_password() {
        for view in ["wifi-add", "wifi-qr"] {
            let mut st = sample(view);
            assert!(!st.wifi.reveal);
            st.toggle_wifi_password();
            assert!(st.wifi.reveal);
            st.toggle_wifi_password();
            assert!(!st.wifi.reveal);
            assert_eq!(st.draft(Field::WifiPassword), "demo-wifi-123");
        }
    }
    #[test]
    fn empty_open_and_saved_profiles_cannot_enable_reveal() {
        for view in ["wifi-empty", "wifi-add", "wifi-manage"] {
            let mut st = sample(view);
            if view == "wifi-add" {
                st.wifi.security = Security::Open;
            }
            st.toggle_wifi_password();
            assert!(!st.wifi.reveal);
        }
    }
}
