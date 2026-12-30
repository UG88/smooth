//! Notification-area icons. Programs send them to whatever window is called `Shell_TrayWnd`;
//! this one stands in front of Explorer's, keeps a copy, and passes every message on.
use crate::image::{self, Pixels};
use crate::util::{hwnd, id, text};
use crate::Post;
use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    pub hwnd: isize,
    pub uid: u32,
    guid: u128,
    pub tip: String,
    pub image: Option<std::sync::Arc<Pixels>>,
    pub hidden: bool,
    callback: u32,
    version: u32,
}

impl Icon {
    /// Volume, network, battery and notifications, which Windows itself puts there.
    pub fn of_windows(&self) -> bool {
        (0x7820_AE73..=0x7820_AE76).contains(&(self.guid as u32))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Icons(Vec<Icon>),
    /// An old-style balloon: icon owner, title, text.
    Balloon {
        hwnd: isize,
        title: String,
        body: String,
    },
}

/// One request to add, change or remove an icon, as it travels between processes.
#[derive(Debug, PartialEq)]
struct Request {
    what: u32,
    hwnd: isize,
    uid: u32,
    flags: u32,
    callback: u32,
    hicon: isize,
    tip: String,
    state: u32,
    mask: u32,
    info: String,
    version: u32,
    title: String,
    guid: u128,
}
fn parse(b: &[u8]) -> Option<Request> {
    let u = |at: usize| b.get(at..at + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    let s = |at: usize, n: usize| b.get(at..at + n * 2).map(|x| text(&x.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>())).unwrap_or_default();
    if u(0)? != 0x3475_3423 {
        return None;
    }
    const N: usize = 8;
    Some(Request {
        what: u(4)?,
        // Handles travel as 32 bits and are sign-extended.
        hwnd: u(N + 4)? as i32 as isize,
        uid: u(N + 8)?,
        flags: u(N + 12)?,
        callback: u(N + 16)?,
        hicon: u(N + 20)? as i32 as isize,
        tip: s(N + 24, 128),
        state: u(N + 280).unwrap_or(0),
        mask: u(N + 284).unwrap_or(0),
        info: s(N + 288, 256),
        version: u(N + 800).unwrap_or(0),
        title: s(N + 804, 64),
        guid: b.get(N + 936..N + 952).map_or(0, |x| u128::from_le_bytes(x.try_into().unwrap())),
    })
}

const ADD: u32 = 0;
const MODIFY: u32 = 1;
const DELETE: u32 = 2;
const SETVERSION: u32 = 4;

/// Apply a request. Returns whether the list changed, or `None` if there was no such icon.
fn apply(list: &mut Vec<Icon>, r: &Request, image: impl Fn(isize) -> Option<Pixels>) -> Option<bool> {
    let by_guid = r.flags & NIF_GUID.0 != 0 && r.guid != 0;
    let at = list.iter().position(|i| if by_guid { i.guid == r.guid } else { i.hwnd == r.hwnd && i.uid == r.uid });
    match r.what {
        DELETE => at.map(|i| {
            list.remove(i);
            true
        }),
        // The shell holds a copy of the list. A version change changes how
        // callback coordinates and the icon id are packed, even with no new image.
        SETVERSION => at.map(|i| std::mem::replace(&mut list[i].version, r.version) != r.version),
        ADD | MODIFY => {
            if r.what == MODIFY && at.is_none() {
                return None;
            }
            let i = at.unwrap_or_else(|| {
                list.push(Icon { hwnd: r.hwnd, uid: r.uid, guid: if by_guid { r.guid } else { 0 }, tip: String::new(), image: None, hidden: false, callback: 0, version: 0 });
                list.len() - 1
            });
            let before = list[i].clone();
            let o = &mut list[i];
            // A program that names its icon by GUID may leave its window out of later requests.
            // Keep the one we know, or the icon is taken for dead and removed.
            if r.hwnd != 0 {
                (o.hwnd, o.uid) = (r.hwnd, r.uid);
            }
            if r.flags & NIF_MESSAGE.0 != 0 {
                o.callback = r.callback;
            }
            if r.flags & NIF_TIP.0 != 0 {
                o.tip = r.tip.clone();
            }
            if r.flags & NIF_ICON.0 != 0 {
                if let Some(p) = image(r.hicon) {
                    if o.image.as_deref() != Some(&p) {
                        o.image = Some(p.into());
                    }
                }
            }
            if r.flags & NIF_STATE.0 != 0 && r.mask & NIS_HIDDEN.0 != 0 {
                o.hidden = r.state & NIS_HIDDEN.0 != 0;
            }
            Some(before != list[i] || at.is_none())
        }
        _ => Some(false),
    }
}

struct Host {
    icons: Vec<Icon>,
    post: Post<Event>,
}
thread_local!(static HOST: RefCell<Option<Host>> = const { RefCell::new(None) });
static WINDOW: AtomicIsize = AtomicIsize::new(0);

fn explorer() -> Option<HWND> {
    crate::taskbar::explorer_bars().into_iter().next()
}
fn forward(m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(h) = explorer() else { return LRESULT(0) };
    let mut out = 0usize;
    unsafe {
        SendMessageTimeoutW(h, m, w, l, SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG, 1500, Some(&mut out));
    }
    LRESULT(out as isize)
}

const RAISE: usize = 1;

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_COPYDATA => {
                let c = &*(l.0 as *const COPYDATASTRUCT);
                let through = forward(m, w, l);
                if c.dwData != 1 || c.lpData.is_null() {
                    return through;
                }
                let bytes = std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize);
                let Some(r) = parse(bytes) else { return through };
                let mut ok = through;
                let mut events = vec![];
                HOST.with_borrow_mut(|host| {
                    let Some(host) = host else { return };
                    match apply(&mut host.icons, &r, |i| image::from_hicon(HICON(i as _))) {
                        Some(changed) => {
                            ok = LRESULT(1);
                            if changed {
                                events.push((host.post.clone(), Event::Icons(host.icons.clone())));
                            }
                        }
                        None => ok = LRESULT(0),
                    }
                    if r.what <= MODIFY && r.flags & NIF_INFO.0 != 0 && !r.info.is_empty() {
                        events.push((host.post.clone(), Event::Balloon { hwnd: r.hwnd, title: r.title.clone(), body: r.info.clone() }));
                    }
                });
                for (p, e) in events {
                    p(e);
                }
                ok
            }
            WM_TIMER => {
                // Explorer raises its own window now and then; whoever is in front gets the icons.
                if FindWindowW(w!("Shell_TrayWnd"), None).is_ok_and(|f| f != h) {
                    let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
                let dead = HOST.with_borrow_mut(|host| {
                    let host = host.as_mut()?;
                    let n = host.icons.len();
                    host.icons.retain(|i| IsWindow(Some(hwnd(i.hwnd))).as_bool());
                    (n != host.icons.len()).then(|| (host.post.clone(), host.icons.clone()))
                });
                if let Some((p, i)) = dead {
                    p(Event::Icons(i));
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            // Everything else that programs ask of the taskbar goes to the real one.
            _ if m >= WM_USER => forward(m, w, l),
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}

/// Start collecting icons. Programs are asked to send theirs again.
pub fn start(post: Post<Event>) {
    if WINDOW.load(Relaxed) != 0 {
        return;
    }
    crate::util::thread("tray", move || unsafe {
        let Ok(hi) = GetModuleHandleW(None) else { return };
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi.into(), lpszClassName: w!("Shell_TrayWnd"), ..Default::default() };
        RegisterClassW(&wc);
        HOST.set(Some(Host { icons: vec![], post }));
        let Ok(h) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("Shell_TrayWnd"), None, WS_POPUP, 0, 0, 0, 0, None, None, Some(hi.into()), None) else { return };
        // Programs look for the notification area inside.
        let _ = CreateWindowExW(Default::default(), w!("Static"), None, WS_CHILD, 0, 0, 0, 0, Some(h), None, Some(hi.into()), None);
        // Programs running as administrator are allowed to talk to us, and so are the ones below.
        let _ = ChangeWindowMessageFilterEx(h, WM_COPYDATA, MSGFLT_ALLOW, None);
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        WINDOW.store(id(h), Relaxed);
        SetTimer(Some(h), RAISE, 2000, None);
        let _ = SendNotifyMessageW(HWND_BROADCAST, RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        WINDOW.store(0, Relaxed);
        let _ = UnregisterClassW(w!("Shell_TrayWnd"), Some(hi.into()));
    });
}
pub fn stop() {
    let h = WINDOW.load(Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        for _ in 0..100 {
            if WINDOW.load(Relaxed) == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Left,
    /// The second click; the first was already sent.
    Double,
    Right,
    Middle,
}

fn context_messages(version: u32) -> &'static [u32] {
    // Some apps handle both notifications, opening a second menu over the first.
    if version >= 3 {
        &[WM_CONTEXTMENU]
    } else {
        &[WM_RBUTTONDOWN, WM_RBUTTONUP]
    }
}

/// A native tray menu temporarily hands focus to its owner, often a hidden window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuState {
    Open(Option<Popup>),
    Other,
}

/// WinForms ContextMenuStrip (including Lively) can be visible while its
/// *hidden* notification window owns focus, without entering Win32 menu mode.
/// Only consider newly shown popups belonging to the selected icon's process.
pub struct MenuWatch {
    owner: u32,
    callback: isize,
    before: Vec<isize>,
    anchor: (i32, i32),
}

impl MenuWatch {
    pub fn new(owner: u32, callback: isize) -> Self {
        Self { owner, callback, before: visible_popups(owner), anchor: crate::util::cursor() }
    }

    pub fn state(&self) -> MenuState {
        let state = menu_state(self.owner, self.callback);
        // Explorer owns many unrelated context menus. Don't adopt a different
        // menu just because it happens to be in the same process.
        if let MenuState::Open(Some(p)) = state {
            if !self.near(p.window) && !self.on_callback_thread(p) {
                return MenuState::Other;
            }
        }
        if state == MenuState::Other && self.custom().next().is_some() {
            return MenuState::Open(None);
        }
        state
    }

    fn near(&self, window: isize) -> bool {
        let mut rect = RECT::default();
        let (x, y) = self.anchor;
        unsafe { GetWindowRect(hwnd(window), &mut rect) }.is_ok() && (rect.left - 80..=rect.right + 80).contains(&x) && (rect.top - 80..=rect.bottom + 80).contains(&y)
    }

    fn on_callback_thread(&self, popup: Popup) -> bool {
        unsafe {
            let t = GetWindowThreadProcessId(hwnd(self.callback), None);
            t != 0 && GetWindowThreadProcessId(hwnd(popup.window), None) == t
        }
    }

    fn custom(&self) -> impl Iterator<Item = isize> + '_ {
        visible_popups(self.owner).into_iter().filter(|h| {
            // Some toolkits move an existing drop-down instead of creating it.
            self.near(*h) && (!self.before.contains(h) || is_forms_menu(hwnd(*h)))
        })
    }

    pub fn dismiss_late_native(&self) -> bool {
        if let MenuState::Open(Some(p)) = menu_state(self.owner, self.callback) {
            if self.near(p.window) && self.on_callback_thread(p) && !self.before.contains(&p.window) {
                self.cancel_native(p);
                return true;
            }
        }
        false
    }

    fn cancel_native(&self, p: Popup) {
        unsafe {
            let thread = GetWindowThreadProcessId(hwnd(p.window), None);
            let mut gui = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
            if thread != 0 && GetGUIThreadInfo(thread, &mut gui).is_ok() && crate::wins::pid(gui.hwndMenuOwner) == self.owner {
                let _ = PostMessageW(Some(gui.hwndMenuOwner), WM_CANCELMODE, WPARAM(0), LPARAM(0));
            }
            let _ = PostMessageW(Some(hwnd(p.window)), WM_CANCELMODE, WPARAM(0), LPARAM(0));
        }
    }

    /// An outside click or Escape cancels just the active menu. Do not close
    /// the owner's main window or invoke any menu command.
    pub fn dismiss(&self) {
        unsafe {
            if let MenuState::Open(Some(p)) = self.state() {
                return self.cancel_native(p);
            }
            for window in self.custom() {
                let h = hwnd(window);
                if crate::wins::pid(h) == self.owner && is_forms_menu(h) {
                    let _ = PostMessageW(Some(h), WM_CANCELMODE, WPARAM(0), LPARAM(0));
                    let _ = PostMessageW(Some(h), WM_KEYDOWN, WPARAM(0x1b), LPARAM(1));
                    let _ = PostMessageW(Some(h), WM_KEYUP, WPARAM(0x1b), LPARAM(0xc0000001));
                }
            }
        }
    }
}

fn is_forms_menu(h: HWND) -> bool {
    unsafe {
        let mut class = [0u16; 128];
        let n = GetClassNameW(h, &mut class);
        let style = WINDOW_STYLE(GetWindowLongW(h, GWL_STYLE) as u32);
        let ex = WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32);
        String::from_utf16_lossy(&class[..n as usize]).starts_with("WindowsForms")
            && style.contains(WS_POPUP)
            && !style.contains(WS_CAPTION)
            && (ex.contains(WS_EX_TOOLWINDOW) || ex.contains(WS_EX_TOPMOST))
    }
}

fn visible_popups(owner: u32) -> Vec<isize> {
    struct Search {
        owner: u32,
        found: Vec<isize>,
    }
    unsafe extern "system" fn collect(h: HWND, arg: LPARAM) -> BOOL {
        unsafe {
            let search = &mut *(arg.0 as *mut Search);
            if !IsWindowVisible(h).as_bool() || crate::wins::pid(h) != search.owner {
                return true.into();
            }
            let style = WINDOW_STYLE(GetWindowLongW(h, GWL_STYLE) as u32);
            let ex = WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32);
            let mut r = RECT::default();
            if style.contains(WS_POPUP) && !style.contains(WS_CAPTION) && !ex.contains(WS_EX_TRANSPARENT) && GetWindowRect(h, &mut r).is_ok() && r.right - r.left > 12 && r.bottom - r.top > 12 {
                let mut class = [0u16; 128];
                let n = GetClassNameW(h, &mut class);
                let name = String::from_utf16_lossy(&class[..n as usize]);
                if name != "tooltips_class32" && name != "SysShadow" && (ex.contains(WS_EX_TOOLWINDOW) || name.starts_with("WindowsForms") || name == "#32768" || name.starts_with("HwndWrapper")) {
                    search.found.push(id(h));
                }
            }
            true.into()
        }
    }
    let mut search = Search { owner, found: Vec::new() };
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut search as *mut Search as isize));
    }
    search.found
}

/// A standard popup on the callback or foreground thread of the app we just notified.
/// Custom tool windows stay entirely under their owner's control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Popup {
    owner: u32,
    window: isize,
}

fn popup(thread: u32, owner: u32) -> Option<Popup> {
    unsafe extern "system" fn find(h: HWND, arg: LPARAM) -> BOOL {
        unsafe {
            let mut class = [0u16; 16];
            let n = GetClassNameW(h, &mut class);
            if class[..n as usize] == *w!("#32768").as_wide() && IsWindowVisible(h).as_bool() {
                *(arg.0 as *mut isize) = id(h);
                return false.into();
            }
            true.into()
        }
    }
    let mut window = 0isize;
    unsafe {
        let _ = EnumThreadWindows(thread, Some(find), LPARAM(&mut window as *mut isize as isize));
    }
    (window != 0).then_some(Popup { owner, window })
}

impl Popup {
    /// Ask DWM to match the frame only. Never replace items, redirect commands or
    /// paint over a menu. Windows can decline these hints for another process.
    pub fn style(self, palette: &smooth_core::color::Palette) {
        use windows::Win32::Graphics::Dwm::*;
        let rim = palette.solid.mix(palette.accent, 0.4);
        let border = (rim.r * 255.0) as u32 | ((rim.g * 255.0) as u32) << 8 | ((rim.b * 255.0) as u32) << 16;
        let set = |attr, value: u32| unsafe {
            let _ = DwmSetWindowAttribute(hwnd(self.window), attr, &value as *const u32 as _, size_of::<u32>() as u32);
        };
        set(DWMWA_USE_IMMERSIVE_DARK_MODE, palette.dark as u32);
        set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0 as u32);
        set(DWMWA_BORDER_COLOR, border);
    }

    /// Only on an explicit copy request. Never fall back to the desktop DC.
    pub fn image(self) -> Option<Pixels> {
        use windows::Win32::Graphics::Gdi::*;
        let current = || menu_state(self.owner, self.window) == MenuState::Open(Some(self));
        if !current() {
            return None;
        }
        unsafe {
            let h = hwnd(self.window);
            let mut r = RECT::default();
            GetWindowRect(h, &mut r).ok()?;
            let (w, height) = (r.right - r.left, r.bottom - r.top);
            if !(1..=4096).contains(&w) || !(1..=4096).contains(&height) {
                return None;
            }
            let src = GetWindowDC(Some(h));
            if src.is_invalid() {
                return None;
            }
            let dest = CreateCompatibleDC(Some(src));
            let bitmap = CreateCompatibleBitmap(src, w, height);
            let copied = !dest.is_invalid() && !bitmap.is_invalid() && {
                let previous = SelectObject(dest, bitmap.into());
                let ok = !previous.is_invalid() && BitBlt(dest, 0, 0, w, height, Some(src), 0, 0, SRCCOPY).is_ok();
                SelectObject(dest, previous);
                ok
            };
            let _ = DeleteDC(dest);
            ReleaseDC(Some(h), src);
            let pixels = (copied && current()).then(|| image::from_hbitmap(bitmap)).flatten();
            let _ = DeleteObject(bitmap.into());
            let mut pixels = pixels?;
            if pixels.bgra.as_chunks::<4>().0.iter().all(|p| p[..3] == pixels.bgra[..3]) {
                return None;
            }
            for pixel in pixels.bgra.as_chunks_mut::<4>().0 {
                pixel[3] = 255;
            }
            Some(pixels)
        }
    }
}

fn tracking_menu(thread: u32) -> bool {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    thread != 0 && unsafe { GetGUIThreadInfo(thread, &mut info) }.is_ok() && (info.flags.contains(GUI_INMENUMODE) || info.flags.contains(GUI_POPUPMENUMODE))
}

pub fn menu_state(owner: u32, callback: isize) -> MenuState {
    unsafe {
        if owner == 0 {
            return MenuState::Other;
        }
        // TrackPopupMenu can run without taking focus. Only inspect the clicked
        // icon's own thread in that case, never another application's menus.
        let mut callback_pid = 0;
        let callback_thread = GetWindowThreadProcessId(hwnd(callback), Some(&mut callback_pid));
        if callback_pid == owner && tracking_menu(callback_thread) {
            if let Some(menu) = popup(callback_thread, owner) {
                return MenuState::Open(Some(menu));
            }
        }
        let front = GetForegroundWindow();
        let mut pid = 0;
        let thread = GetWindowThreadProcessId(front, Some(&mut pid));
        if pid != owner || thread == 0 {
            return MenuState::Other;
        }
        if tracking_menu(thread) {
            return MenuState::Open(popup(thread, owner));
        }
        MenuState::Other
    }
}

/// Tell the icon's owner it was clicked at a point on screen.
pub fn click(i: &Icon, c: Click, x: i32, y: i32) {
    unsafe {
        if i.callback == 0 || !IsWindow(Some(hwnd(i.hwnd))).as_bool() {
            return;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd(i.hwnd), Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        // Native menus and WinForms drop-downs rely on activation changes
        // to dismiss. Hand off to the icon's own hidden top-level window,
        // never bring a visible main window or a child to the front.
        if c == Click::Right && !IsWindowVisible(hwnd(i.hwnd)).as_bool() && GetAncestor(hwnd(i.hwnd), GA_ROOT) == hwnd(i.hwnd) && pid != std::process::id() {
            let _ = SetForegroundWindow(hwnd(i.hwnd));
        }
        let modern = i.version >= 4;
        let send = |msg: u32| {
            let (w, l) = if modern { (((y as u16 as usize) << 16) | x as u16 as usize, ((i.uid << 16) | msg) as isize) } else { (i.uid as usize, msg as isize) };
            // Post like Explorer: a synchronous callback can run inside the
            // owner's previous menu loop, before its dismissal has completed.
            let _ = PostMessageW(Some(hwnd(i.hwnd)), i.callback, WPARAM(w), LPARAM(l));
        };
        send(WM_MOUSEMOVE);
        match c {
            Click::Left => {
                send(WM_LBUTTONDOWN);
                send(WM_LBUTTONUP);
                if i.version >= 3 {
                    send(NIN_SELECT);
                }
            }
            Click::Double => {
                send(WM_LBUTTONDBLCLK);
                send(WM_LBUTTONUP);
            }
            Click::Right => {
                for &msg in context_messages(i.version) {
                    send(msg);
                }
                let _ = PostMessageW(Some(hwnd(i.hwnd)), WM_NULL, WPARAM(0), LPARAM(0));
            }
            Click::Middle => {
                send(WM_MBUTTONDOWN);
                send(WM_MBUTTONUP);
            }
        }
    }
}
pub fn owner_pid(i: &Icon) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd(i.hwnd), Some(&mut pid)) };
    pid
}
pub fn double_click_time() -> std::time::Duration {
    std::time::Duration::from_millis(unsafe { GetDoubleClickTime() } as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_context_menu_per_right_click() {
        assert_eq!(context_messages(0), &[WM_RBUTTONDOWN, WM_RBUTTONUP]);
        assert_eq!(context_messages(3), &[WM_CONTEXTMENU]);
        assert_eq!(context_messages(4), &[WM_CONTEXTMENU]);
    }

    #[test]
    fn icons_send_their_own_ids_and_callback_messages() {
        thread_local!(static EVENTS: RefCell<Vec<(u32, usize, isize)>> = const { RefCell::new(Vec::new()) });
        unsafe extern "system" fn receive(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            if msg == WM_APP + 1 || msg == WM_APP + 2 {
                EVENTS.with_borrow_mut(|v| v.push((msg, w.0, l.0)));
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(h, msg, w, l) }
        }
        unsafe {
            let hi = GetModuleHandleW(None).unwrap();
            let name = w!("SmoothTrayCallbackTest");
            let wc = WNDCLASSW { lpfnWndProc: Some(receive), hInstance: hi.into(), lpszClassName: name, ..Default::default() };
            assert_ne!(RegisterClassW(&wc), 0);
            let h = CreateWindowExW(Default::default(), name, None, WS_POPUP, 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(hi.into()), None).unwrap();
            let mut icon = Icon { hwnd: id(h), uid: 42, guid: 0, callback: WM_APP + 1, version: 0, hidden: false, tip: String::new(), image: None };
            click(&icon, Click::Right, -50, 100);
            icon.uid = 77;
            icon.callback = WM_APP + 2;
            icon.version = 4;
            click(&icon, Click::Right, -50, 100);
            assert!(EVENTS.with_borrow(Vec::is_empty), "delivery must be queued");
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, Some(h), 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            DestroyWindow(h).unwrap();
            UnregisterClassW(name, Some(hi.into())).unwrap();
            let pos = 100 << 16 | (-50i16 as u16 as usize);
            assert_eq!(
                EVENTS.take(),
                [
                    (WM_APP + 1, 42, WM_MOUSEMOVE as isize),
                    (WM_APP + 1, 42, WM_RBUTTONDOWN as isize),
                    (WM_APP + 1, 42, WM_RBUTTONUP as isize),
                    (WM_APP + 2, pos, 77 << 16 | WM_MOUSEMOVE as isize),
                    (WM_APP + 2, pos, 77 << 16 | WM_CONTEXTMENU as isize),
                ]
            );
        }
    }

    #[test]
    #[ignore = "briefly opens a real Win32 popup on an interactive desktop"]
    fn standard_popup_keeps_commands_and_can_be_copied() {
        use std::cell::Cell;
        thread_local!(static SAMPLE: Cell<Option<Pixels>> = const { Cell::new(None) });
        unsafe extern "system" fn sample(h: HWND, _: u32, _: usize, _: u32) {
            if let MenuState::Open(Some(menu)) = menu_state(std::process::id(), id(h)) {
                menu.style(&smooth_core::color::Palette::new(true, smooth_core::color::rgb(0x6385ff), 0.5));
                SAMPLE.set(menu.image());
            }
            unsafe {
                let _ = EndMenu();
            }
        }
        unsafe {
            let h = CreateWindowExW(WS_EX_TOOLWINDOW, w!("Static"), None, WS_POPUP, 0, 0, 0, 0, None, None, None, None).unwrap();
            let menu = CreatePopupMenu().unwrap();
            AppendMenuW(menu, MF_STRING | MF_CHECKED, 41, w!("Sample option")).unwrap();
            AppendMenuW(menu, MF_STRING | MF_GRAYED, 92, w!("Unavailable option")).unwrap();
            let timer = SetTimer(Some(h), 1, 300, Some(sample));
            assert_ne!(timer, 0);
            let _ = TrackPopupMenu(menu, TPM_NONOTIFY | TPM_RETURNCMD, 100, 100, None, h, None);
            let _ = KillTimer(Some(h), 1);
            assert_eq!(GetMenuItemCount(Some(menu)), 2);
            assert_eq!(GetMenuItemID(menu, 0), 41);
            assert_ne!(GetMenuState(menu, 41, MF_BYCOMMAND) & MF_CHECKED.0, 0);
            assert_ne!(GetMenuState(menu, 92, MF_BYCOMMAND) & MF_GRAYED.0, 0);
            DestroyMenu(menu).unwrap();
            DestroyWindow(h).unwrap();
            let image = SAMPLE.take().expect("native menu image");
            assert!(image.w > 30 && image.h > 20);
            assert!(image.bgra.as_chunks::<4>().0.iter().any(|px| px != &image.bgra[..4]));
        }
    }

    fn wire(what: u32, uid: u32, flags: u32, tip: &str) -> Vec<u8> {
        let mut b = vec![0u8; 8 + 956];
        let mut put = |at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0, 0x3475_3423);
        put(4, what);
        put(8 + 4, 0xFFFF_FF00);
        put(8 + 8, uid);
        put(8 + 12, flags);
        put(8 + 16, 1234);
        for (i, u) in tip.encode_utf16().enumerate() {
            b[8 + 24 + i * 2..][..2].copy_from_slice(&u.to_le_bytes());
        }
        b
    }
    #[test]
    fn life_of_an_icon() {
        let mut l = vec![];
        let go = |l: &mut Vec<Icon>, b: Vec<u8>| apply(l, &parse(&b).unwrap(), |_| None);
        assert_eq!(go(&mut l, wire(MODIFY, 7, 5, "x")), None, "changing an unknown icon fails");
        assert_eq!(go(&mut l, wire(ADD, 7, 5, "Zażółć")), Some(true));
        assert_eq!((l[0].tip.as_str(), l[0].hwnd, l[0].callback), ("Zażółć", -256, 1234));
        assert_eq!(go(&mut l, wire(MODIFY, 7, 4, "Zażółć")), Some(false), "same tip, nothing to redraw");
        let mut version = wire(SETVERSION, 7, 0, "");
        version[808..812].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(go(&mut l, version.clone()), Some(true), "notify the shell of the changed click protocol");
        assert_eq!(l[0].version, 4);
        assert_eq!(go(&mut l, version), Some(false));
        assert_eq!(go(&mut l, wire(DELETE, 7, 0, "")), Some(true));
        assert!(l.is_empty());
    }
    /// As Proton VPN does it: the window comes with the icon and is left out afterwards.
    #[test]
    fn an_icon_named_by_guid_keeps_its_window() {
        let named = |what: u32, window: u32, state: u32| {
            let mut b = wire(what, 0, NIF_GUID.0 | NIF_STATE.0, "");
            let mut put = |at: usize, v: u32| b[8 + at..][..4].copy_from_slice(&v.to_le_bytes());
            put(4, window);
            put(280, state);
            put(284, NIS_HIDDEN.0);
            put(936, 0x5048_7227);
            b
        };
        let mut l = vec![];
        let go = |l: &mut Vec<Icon>, b: Vec<u8>| apply(l, &parse(&b).unwrap(), |_| None);
        assert_eq!(go(&mut l, named(ADD, 67296, NIS_HIDDEN.0)), Some(true));
        assert_eq!(go(&mut l, named(MODIFY, 0, 0)), Some(true), "it comes out of hiding");
        assert_eq!((l.len(), l[0].hwnd, l[0].hidden), (1, 67296, false));
    }
    #[test]
    fn rubbish_is_refused() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[1; 40]), None);
        assert!(parse(&wire(ADD, 1, 0, "a")[..40]).is_some_and(|r| r.tip.is_empty()));
    }
}
