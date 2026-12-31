//! Connection, Wi-Fi networks, Bluetooth.
use crate::Post;
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;
use windows::core::*;
use windows::Devices::Bluetooth::*;
use windows::Devices::Enumeration::*;
use windows::Devices::Radios::*;
use windows::Networking::Connectivity::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::{IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211};
use windows::Win32::NetworkManagement::WiFi::*;

/// These are saved Windows profile names, not a scan of nearby access points.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub name: String,
    pub managed: bool,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Security {
    #[default]
    Wpa2,
    Wpa3,
    Open,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Nearby {
    #[default]
    Idle,
    Scanning,
    Denied,
    Unavailable,
    Ready(Vec<Network>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub ssid: String,
    pub signal: u32,
    pub profile: Option<String>,
    /// None means Windows must handle this authentication type.
    pub security: Option<Security>,
}

fn nearby_rows(entries: &[WLAN_AVAILABLE_NETWORK]) -> Vec<Network> {
    let mut rows: Vec<Network> = Vec::new();
    for item in entries {
        let raw = &item.dot11Ssid;
        let Some(bytes) = raw.ucSSID.get(..raw.uSSIDLength as usize) else { continue };
        let Ok(name) = std::str::from_utf8(bytes) else { continue };
        if name.trim().is_empty() || name.chars().any(char::is_control) || item.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0 {
            continue;
        }
        let profile = (item.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0).then(|| crate::util::text(&item.strProfileName)).filter(|s| !s.is_empty());
        let security = match (item.dot11DefaultAuthAlgorithm, item.bSecurityEnabled.as_bool()) {
            (DOT11_AUTH_ALGO_RSNA_PSK, true) => Some(Security::Wpa2),
            (DOT11_AUTH_ALGO_WPA3_SAE, true) => Some(Security::Wpa3),
            (DOT11_AUTH_ALGO_80211_OPEN, false) => Some(Security::Open),
            _ => None,
        };
        let signal = item.wlanSignalQuality.min(100);
        if let Some(existing) = rows.iter_mut().find(|r| r.ssid == name && r.security == security) {
            existing.signal = existing.signal.max(signal);
            if existing.profile.is_none() {
                existing.profile = profile;
            }
        } else {
            rows.push(Network { ssid: name.into(), signal, profile, security });
        }
    }
    rows.sort_by(|a, b| b.signal.cmp(&a.signal).then(a.ssid.cmp(&b.ssid)));
    rows
}

fn scan_error(code: u32) -> Nearby {
    if code == ERROR_ACCESS_DENIED.0 {
        Nearby::Denied
    } else {
        Nearby::Unavailable
    }
}

/// Used only for a manual join or to generate a QR code. Never log or serialize.
pub struct Details<'a> {
    pub ssid: &'a str,
    pub password: &'a str,
    pub security: Security,
    pub hidden: bool,
    pub automatic: bool,
}

impl Details<'_> {
    pub fn validate(&self) -> std::result::Result<(), &'static str> {
        if self.ssid.is_empty() || self.ssid.len() > 32 || self.ssid.chars().any(char::is_control) {
            return Err("Enter a network name of 1–32 bytes");
        }
        if self.security != Security::Open && (!(8..=63).contains(&self.password.len()) || !self.password.bytes().all(|c| (32..=126).contains(&c))) {
            return Err("Use 8–63 printable ASCII characters");
        }
        Ok(())
    }
    pub fn qr_text(&self) -> String {
        fn escape(s: &str) -> String {
            let mut out = String::new();
            for c in s.chars() {
                if matches!(c, '\\' | ';' | ',' | '"' | ':') {
                    out.push('\\');
                }
                out.push(c);
            }
            out
        }
        let auth = match self.security {
            Security::Wpa2 => "WPA",
            Security::Wpa3 => "SAE",
            Security::Open => "nopass",
        };
        let mut text = format!("WIFI:T:{auth};S:{};", escape(self.ssid));
        if self.security != Security::Open {
            text.push_str(&format!("P:{};", escape(self.password)));
        }
        if self.hidden {
            text.push_str("H:true;");
        }
        text.push(';');
        text
    }
    fn xml(&self) -> String {
        let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
        let security = match self.security {
            Security::Open => "<authEncryption><authentication>open</authentication><encryption>none</encryption><useOneX>false</useOneX></authEncryption>".to_string(),
            kind => {
                let auth = if kind == Security::Wpa3 { "WPA3SAE" } else { "WPA2PSK" };
                format!("<authEncryption><authentication>{auth}</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption><sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>", esc(self.password))
            }
        };
        let mode = if self.automatic && self.security != Security::Open { "auto" } else { "manual" };
        let s = esc(self.ssid);
        let hex: String = self.ssid.bytes().map(|b| format!("{b:02X}")).collect();
        format!(
            r#"<?xml version="1.0"?><WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1"><name>{s}</name><SSIDConfig><SSID><hex>{hex}</hex><name>{s}</name></SSID><nonBroadcast>{}</nonBroadcast></SSIDConfig><connectionType>ESS</connectionType><connectionMode>{mode}</connectionMode><MSM><security>{security}</security></MSM></WLANProfile>"#,
            self.hidden
        )
    }
    pub fn join(&self) -> std::result::Result<Cmd, &'static str> {
        self.validate()?;
        Ok(Cmd::Join(self.ssid.into(), Some(self.xml())))
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Bluetooth {
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Transport {
    #[default]
    Offline,
    Wifi,
    Ethernet,
    Other,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Net {
    /// Windows' preferred connection can differ from the associated Wi-Fi network.
    pub primary: Transport,
    pub online: bool,
    pub wifi_online: bool,
    /// Wi-Fi profile only, including a local connection alongside Ethernet.
    pub name: String,
    pub wireless: bool,
    /// 0–4.
    pub bars: u8,
    /// `None`: this computer has no such radio.
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub saved: Option<Vec<Saved>>,
    pub nearby: Nearby,
    pub joining: Option<String>,
    pub error: Option<&'static str>,
    pub devices: Vec<Bluetooth>,
}
pub enum Cmd {
    Refresh,
    Profiles,
    StartScan,
    ReadScan,
    ClearScan,
    BluetoothDevices,
    WifiPower(bool),
    BluetoothPower(bool),
    Join(String, Option<String>),
    Forget(String),
    Disconnect,
}

fn radio(kind: RadioKind) -> Option<Radio> {
    Radio::GetRadiosAsync().ok()?.join().ok()?.into_iter().find(|r| r.Kind().is_ok_and(|k| k == kind))
}
fn power(kind: RadioKind, on: bool) {
    let _ = Radio::RequestAccessAsync().and_then(|a| a.join());
    if let Some(r) = radio(kind) {
        let _ = r.SetStateAsync(if on { RadioState::On } else { RadioState::Off }).and_then(|a| a.join());
    }
}

#[derive(Clone, Debug)]
struct Connection {
    kind: Transport,
    online: bool,
    name: String,
    bars: u8,
}

fn connection(p: &ConnectionProfile) -> Option<Connection> {
    let level = p.GetNetworkConnectivityLevel().ok()?;
    if level == NetworkConnectivityLevel::None {
        return None;
    }
    let kind = if p.IsWlanConnectionProfile().unwrap_or(false) {
        Transport::Wifi
    } else {
        match p.NetworkAdapter().and_then(|a| a.IanaInterfaceType()) {
            Ok(IF_TYPE_ETHERNET_CSMACD) => Transport::Ethernet,
            Ok(IF_TYPE_IEEE80211) => Transport::Wifi,
            _ => Transport::Other,
        }
    };
    let (name, bars) =
        if kind == Transport::Wifi { (p.ProfileName().map(|s| s.to_string()).unwrap_or_default(), p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(4).min(4)) } else { (String::new(), 0) };
    Some(Connection { kind, online: level == NetworkConnectivityLevel::InternetAccess, name, bars })
}

fn apply_connections(n: &mut Net, primary: Option<Connection>, others: impl Iterator<Item = Connection>) {
    // Only rank alternatives if Windows has no preferred profile, e.g. local-only networks.
    let mut fallback = None;
    let mut wifi = None;
    for p in others {
        if primary.is_none() {
            let rank = |c: &Connection| (c.online, c.kind == Transport::Ethernet, c.kind == Transport::Wifi);
            if fallback.as_ref().is_none_or(|old| rank(&p) > rank(old)) {
                fallback = Some(p.clone());
            }
        }
        if p.kind == Transport::Wifi && (wifi.is_none() || p.online) {
            wifi = Some(p);
        }
    }
    let active = primary.or(fallback);
    n.primary = active.as_ref().map_or(Transport::Offline, |p| p.kind);
    n.online = active.as_ref().is_some_and(|p| p.online);
    let wifi = active.filter(|p| p.kind == Transport::Wifi).or(wifi);
    n.wireless = wifi.is_some();
    n.wifi_online = wifi.as_ref().is_some_and(|p| p.online);
    n.bars = wifi.as_ref().map_or(0, |p| p.bars);
    n.name = wifi.map(|p| p.name).unwrap_or_default();
}

fn preferred_route(routes: impl Iterator<Item = (Transport, u32)>) -> Option<Transport> {
    routes.min_by_key(|&(kind, cost)| (cost, kind != Transport::Ethernet)).map(|(kind, _)| kind)
}

/// A tunnel can own the Windows internet profile. Resolve the physical default
/// route without opening sockets or requesting Wi-Fi scans.
fn physical_route() -> Option<Transport> {
    use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfEntry2, GetIpForwardTable2, GetIpInterfaceEntry, MIB_IF_ROW2, MIB_IPINTERFACE_ROW};
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::AF_UNSPEC;

    let mut table = std::ptr::null_mut();
    // SAFETY: GetIpForwardTable2 allocates NumEntries rows, released below.
    unsafe {
        GetIpForwardTable2(AF_UNSPEC, &mut table).ok().ok()?;
        if table.is_null() {
            return None;
        }
        let routes = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let candidates = routes.iter().filter(|r| r.DestinationPrefix.PrefixLength == 0 && r.ValidLifetime != 0).filter_map(|r| {
            let mut adapter = MIB_IF_ROW2 { InterfaceLuid: r.InterfaceLuid, ..Default::default() };
            GetIfEntry2(&mut adapter).ok().ok()?;
            // HardwareInterface is the first bit in InterfaceAndOperStatusFlags.
            if adapter.OperStatus != IfOperStatusUp || adapter.InterfaceAndOperStatusFlags._bitfield & 1 == 0 {
                return None;
            }
            let kind = match adapter.Type {
                IF_TYPE_ETHERNET_CSMACD => Transport::Ethernet,
                IF_TYPE_IEEE80211 => Transport::Wifi,
                _ => return None,
            };
            let mut ip = MIB_IPINTERFACE_ROW { InterfaceLuid: r.InterfaceLuid, Family: r.DestinationPrefix.Prefix.si_family, ..Default::default() };
            GetIpInterfaceEntry(&mut ip).ok().ok()?;
            (ip.Connected && !ip.DisableDefaultRoutes).then_some((kind, r.Metric.saturating_add(ip.Metric)))
        });
        let best = preferred_route(candidates);
        FreeMibTable(table.cast());
        best
    }
}

fn status(n: &mut Net) {
    let primary = NetworkInformation::GetInternetConnectionProfile().ok().and_then(|p| connection(&p));
    let others = if primary.as_ref().is_some_and(|p| p.kind == Transport::Wifi) { None } else { NetworkInformation::GetConnectionProfiles().ok() };
    apply_connections(n, primary, others.into_iter().flatten().filter_map(|p| connection(&p)));
    if let Some(physical) = physical_route() {
        n.primary = physical;
    }
}

struct Wlan {
    handle: HANDLE,
    interface: GUID,
}
impl Wlan {
    fn open() -> Option<Wlan> {
        unsafe {
            let (mut v, mut h) = (0, HANDLE::default());
            if WlanOpenHandle(2, None, &mut v, &mut h) != 0 {
                return None;
            }
            let mut l = std::ptr::null_mut();
            let mut w = Wlan { handle: h, interface: GUID::zeroed() };
            if WlanEnumInterfaces(h, None, &mut l) != 0 || l.is_null() {
                return None;
            }
            let entries = std::slice::from_raw_parts(std::ptr::addr_of!((*l).InterfaceInfo).cast::<WLAN_INTERFACE_INFO>(), (*l).dwNumberOfItems as usize);
            let selected = entries.iter().find(|i| i.isState == wlan_interface_state_connected).or_else(|| entries.first()).map(|i| i.InterfaceGuid);
            WlanFreeMemory(l as _);
            w.interface = selected?;
            Some(w)
        }
    }
    fn profiles(&self) -> Option<Vec<Saved>> {
        unsafe {
            let mut list = std::ptr::null_mut();
            if WlanGetProfileList(self.handle, &self.interface, None, &mut list) != 0 || list.is_null() {
                return None;
            }
            let entries = std::slice::from_raw_parts(std::ptr::addr_of!((*list).ProfileInfo).cast::<WLAN_PROFILE_INFO>(), (*list).dwNumberOfItems as usize);
            let result = entries.iter().map(|p| Saved { name: crate::util::text(&p.strProfileName), managed: p.dwFlags & WLAN_PROFILE_GROUP_POLICY != 0 }).collect();
            WlanFreeMemory(list.cast());
            Some(result)
        }
    }

    fn nearby(&self) -> Nearby {
        unsafe {
            let mut list = std::ptr::null_mut();
            let result = WlanGetAvailableNetworkList(self.handle, &self.interface, 0, None, &mut list);
            if result != 0 || list.is_null() {
                return scan_error(result);
            }
            let entries = std::slice::from_raw_parts(std::ptr::addr_of!((*list).Network).cast::<WLAN_AVAILABLE_NETWORK>(), (*list).dwNumberOfItems as usize);
            let rows = nearby_rows(entries);
            WlanFreeMemory(list.cast());
            Nearby::Ready(rows)
        }
    }

    /// A new key is tried in a temporary profile. No existing profile is replaced.
    fn connect(&self, name: &str, xml: Option<&str>) -> bool {
        let data = HSTRING::from(xml.unwrap_or(name));
        let mode = if xml.is_some() { wlan_connection_mode_temporary_profile } else { wlan_connection_mode_profile };
        let c = WLAN_CONNECTION_PARAMETERS { wlanConnectionMode: mode, strProfile: PCWSTR(data.as_ptr()), dot11BssType: dot11_BSS_type_any, ..Default::default() };
        unsafe { WlanConnect(self.handle, &self.interface, &c, None) == 0 }
    }

    fn remember(&self, name: &str) -> bool {
        unsafe { WlanSaveTemporaryProfile(self.handle, &self.interface, &HSTRING::from(name), PCWSTR::null(), WLAN_PROFILE_USER, false, None) == 0 }
    }

    fn forget(&self, name: &str) -> bool {
        if !self.profiles().is_some_and(|items| items.iter().any(|p| !p.managed && p.name == name)) {
            return false;
        }
        unsafe { WlanDeleteProfile(self.handle, &self.interface, &HSTRING::from(name), None) == 0 }
    }
}
impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe {
            WlanCloseHandle(self.handle, None);
        }
    }
}
fn paired() -> Vec<Bluetooth> {
    const CONNECTED: &HSTRING = h!("System.Devices.Aep.IsConnected");
    const BATTERY: &HSTRING = h!("{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2");
    let ask = |selector: Result<HSTRING>| -> Result<Vec<Bluetooth>> {
        let props: windows_collections::IIterable<HSTRING> = vec![CONNECTED.clone()].into();
        let all = DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&selector?, &props)?.join()?;
        Ok(all
            .into_iter()
            .filter_map(|d| {
                let on = d.Properties().ok()?.Lookup(CONNECTED).ok().and_then(|v| v.cast::<windows::Foundation::IReference<bool>>().ok()?.Value().ok()).unwrap_or(false);
                Some(Bluetooth { name: d.Name().ok()?.to_string(), connected: on, battery: None })
            })
            .collect())
    };
    let mut out = ask(BluetoothDevice::GetDeviceSelectorFromPairingState(true)).unwrap_or_default();
    for d in ask(BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)).unwrap_or_default() {
        match out.iter_mut().find(|o| o.name == d.name) {
            Some(o) => o.connected |= d.connected,
            None => out.push(d),
        }
    }
    // Battery levels hang on a driver-level device with a similar name.
    if out.iter().any(|d| d.connected) {
        let levels = || -> Result<Vec<(String, u8)>> {
            let props: windows_collections::IIterable<HSTRING> = vec![BATTERY.clone()].into();
            let all = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(h!("System.Devices.DeviceInstanceId:~<\"BTH\""), &props, DeviceInformationKind::Device)?.join()?;
            Ok(all
                .into_iter()
                .filter_map(|d| {
                    let v = d.Properties().ok()?.Lookup(BATTERY).ok()?.cast::<windows::Foundation::IReference<u8>>().ok()?.Value().ok()?;
                    Some((d.Name().ok()?.to_string(), v))
                })
                .collect())
        };
        for (name, v) in levels().unwrap_or_default() {
            if let Some(d) = out.iter_mut().find(|d| d.connected && name.starts_with(&d.name)) {
                d.battery = Some(v.min(100));
            }
        }
    }
    out.retain(|d| !d.name.is_empty());
    out.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    out
}

pub fn start(post: Post<Net>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let own = tx.clone();
    crate::util::thread("network", move || {
        let send = own.clone();
        let _ = NetworkInformation::NetworkStatusChanged(&NetworkStatusChangedEventHandler::new(move |_| {
            let _ = send.send(Cmd::Refresh);
            Ok(())
        }));
        for kind in [RadioKind::WiFi, RadioKind::Bluetooth] {
            if let Some(r) = radio(kind) {
                let send = own.clone();
                let _ = r.StateChanged(&windows::Foundation::TypedEventHandler::new(move |_, _| {
                    let _ = send.send(Cmd::Refresh);
                    Ok(())
                }));
                // Keep it: the event dies with the object.
                std::mem::forget(r);
            }
        }
        let mut net = Net::default();
        let mut last = None;
        let mut cmd = Cmd::Refresh;
        let mut pending: Option<(Wlan, String, bool, std::time::Instant)> = None;
        let mut scan: Option<Wlan> = None;
        loop {
            let mut profiles = matches!(cmd, Cmd::Profiles | Cmd::Forget(_) | Cmd::WifiPower(_));
            let devices = matches!(cmd, Cmd::BluetoothDevices);
            let requested_power = if let Cmd::WifiPower(on) = cmd { Some(on) } else { None };
            match cmd {
                Cmd::StartScan => {
                    scan = Wlan::open();
                    net.nearby = match &scan {
                        Some(w) => {
                            let result = unsafe { WlanScan(w.handle, &w.interface, None, None, None) };
                            if result == 0 {
                                if matches!(net.nearby, Nearby::Ready(_)) {
                                    net.nearby.clone()
                                } else {
                                    Nearby::Scanning
                                }
                            } else {
                                scan = None;
                                scan_error(result)
                            }
                        }
                        None => Nearby::Unavailable,
                    };
                }
                Cmd::ReadScan => {
                    if let Some(w) = scan.take() {
                        net.nearby = w.nearby();
                    }
                }
                Cmd::ClearScan => {
                    scan = None;
                    net.nearby = Nearby::Idle;
                }
                Cmd::WifiPower(on) => {
                    pending = None;
                    net.error = None;
                    power(RadioKind::WiFi, on);
                }
                Cmd::BluetoothPower(on) => power(RadioKind::Bluetooth, on),
                Cmd::Join(name, xml) if pending.is_none() => {
                    net.error = None;
                    match Wlan::open() {
                        Some(w) if w.connect(&name, xml.as_deref()) => {
                            pending = Some((w, name, xml.is_some(), std::time::Instant::now()));
                        }
                        _ => net.error = Some("Windows could not start the connection"),
                    }
                }
                Cmd::Forget(name) if pending.is_none() => {
                    net.error = (!Wlan::open().is_some_and(|w| w.forget(&name))).then_some("Could not forget this network");
                }
                Cmd::Disconnect => {
                    pending = None;
                    let done = Wlan::open().is_some_and(|w| unsafe { WlanDisconnect(w.handle, &w.interface, None) == 0 });
                    net.error = (!done).then_some("Could not disconnect");
                }
                _ => {}
            }
            status(&mut net);
            if let Some((w, name, temporary, started)) = &pending {
                if net.wireless && net.name == *name {
                    if *temporary && !w.remember(name) {
                        net.error = Some("Connected, but the profile was not saved");
                    }
                    pending = None;
                    profiles = true;
                } else if started.elapsed() >= Duration::from_secs(25) {
                    net.error = Some("Could not confirm the connection");
                    pending = None;
                }
            }
            net.joining = pending.as_ref().map(|(_, name, ..)| name.clone());
            if profiles {
                net.saved = Wlan::open().and_then(|w| w.profiles());
            }
            let on = |k| radio(k).and_then(|r| r.State().ok()).map(|s| s == RadioState::On);
            (net.wifi, net.bluetooth) = (on(RadioKind::WiFi), on(RadioKind::Bluetooth));
            if net.wifi.is_none() && net.wireless {
                net.wifi = Some(true);
            }
            if net.wifi == Some(false) {
                scan = None;
                net.nearby = Nearby::Idle;
            }
            if let Some(requested) = requested_power {
                if net.wifi != Some(requested) {
                    net.error = Some("Windows could not change Wi-Fi power");
                }
            }
            if devices {
                net.devices = if net.bluetooth == Some(true) { paired() } else { vec![] };
            }
            if last.as_ref() != Some(&net) {
                last = Some(net.clone());
                post(net.clone());
            }
            cmd = if pending.is_some() {
                match rx.recv_timeout(Duration::from_millis(800)) {
                    Ok(c) => c,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Cmd::Refresh,
                    Err(_) => break,
                }
            } else {
                match rx.recv() {
                    Ok(c) => c,
                    Err(_) => break,
                }
            };
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn route_changes_use_cost_and_favour_wired_on_ties() {
        use Transport::{Ethernet, Wifi};
        assert_eq!(preferred_route([(Wifi, 50), (Ethernet, 10)].into_iter()), Some(Ethernet));
        assert_eq!(preferred_route([(Ethernet, 55), (Wifi, 30)].into_iter()), Some(Wifi));
        assert_eq!(preferred_route([(Wifi, 40), (Ethernet, 40)].into_iter()), Some(Ethernet));
        assert_eq!(preferred_route([(Wifi, 50)].into_iter()), Some(Wifi));
        assert_eq!(preferred_route(std::iter::empty()), None);
    }

    #[test]
    fn primary_and_associated_networks_are_independent() {
        let mut n = Net::default();
        let cable = Connection { kind: Transport::Ethernet, online: true, name: String::new(), bars: 0 };
        let mut wifi = Connection { kind: Transport::Wifi, online: false, name: "Sample".into(), bars: 3 };
        apply_connections(&mut n, Some(cable.clone()), [wifi.clone()].into_iter());
        assert_eq!(n.primary, Transport::Ethernet);
        assert!(n.online && n.wireless && !n.wifi_online);
        assert_eq!((n.name.as_str(), n.bars), ("Sample", 3));
        wifi.online = true;
        apply_connections(&mut n, Some(cable.clone()), [wifi.clone()].into_iter());
        assert_eq!(n.primary, Transport::Ethernet);
        assert!(n.wifi_online);
        apply_connections(&mut n, Some(wifi.clone()), std::iter::empty());
        assert_eq!(n.primary, Transport::Wifi);
        assert!(n.online && n.wifi_online);
        apply_connections(&mut n, Some(cable.clone()), std::iter::empty());
        assert_eq!(n.primary, Transport::Ethernet);
        assert!(!n.wireless && !n.wifi_online && n.name.is_empty() && n.bars == 0);
        apply_connections(&mut n, None, [wifi, cable].into_iter());
        assert_eq!(n.primary, Transport::Ethernet);
        apply_connections(&mut n, None, std::iter::empty());
        assert_eq!(n.primary, Transport::Offline);
        assert!(!n.online && !n.wireless && n.name.is_empty());
    }

    #[test]
    fn nearby_is_distinct_from_saved_and_respects_security() {
        let mut a = WLAN_AVAILABLE_NETWORK { wlanSignalQuality: 50, dot11DefaultAuthAlgorithm: DOT11_AUTH_ALGO_RSNA_PSK, bSecurityEnabled: true.into(), ..Default::default() };
        a.dot11Ssid.uSSIDLength = 4;
        a.dot11Ssid.ucSSID[..4].copy_from_slice(b"Test");
        let mut b = a;
        b.dwFlags = WLAN_AVAILABLE_NETWORK_HAS_PROFILE;
        b.strProfileName[..5].copy_from_slice(&[84, 101, 115, 116, 50]);
        b.wlanSignalQuality = 80;
        let open = WLAN_AVAILABLE_NETWORK { bSecurityEnabled: false.into(), dot11DefaultAuthAlgorithm: DOT11_AUTH_ALGO_80211_OPEN, ..a };
        let active = WLAN_AVAILABLE_NETWORK { dwFlags: WLAN_AVAILABLE_NETWORK_CONNECTED, wlanSignalQuality: 100, ..a };
        let mut bad = a;
        bad.dot11Ssid.uSSIDLength = 40;
        let rows = nearby_rows(&[a, b, open, active, bad, Default::default()]);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].profile.as_deref(), rows[0].signal, rows[0].security), (Some("Test2"), 80, Some(Security::Wpa2)));
        assert_eq!((rows[1].profile.as_deref(), rows[1].security), (None, Some(Security::Open)));
        assert_eq!(scan_error(ERROR_ACCESS_DENIED.0), Nearby::Denied);
        assert_eq!(scan_error(1), Nearby::Unavailable);
    }
    fn sample() -> Details<'static> {
        Details { ssid: "a<b>&\"c", password: "p&<word!", security: Security::Wpa2, hidden: true, automatic: true }
    }
    #[test]
    fn names_cannot_break_the_profile() {
        let p = sample().xml();
        assert!(p.contains("<name>a&lt;b&gt;&amp;&quot;c</name>") && p.contains("<keyMaterial>p&amp;&lt;word!</keyMaterial>"));
        assert!(p.contains("<nonBroadcast>true") && p.contains(">auto<"));
        let open = Details { security: Security::Open, ..sample() };
        assert!(!open.xml().contains("sharedKey") && open.xml().contains(">manual<"));
        assert!(!open.qr_text().contains("P:"));
        assert!(Details { security: Security::Wpa3, ..sample() }.xml().contains(">WPA3SAE<"));
    }
    #[test]
    fn manual_wifi_validation() {
        assert!(sample().validate().is_ok());
        for ssid in ["", "bad\nname", "ééééééééééééééééé"] {
            assert!(Details { ssid, ..sample() }.join().is_err());
        }
        for password in ["", "1234567", "12345678\r", &"a".repeat(64)] {
            assert!(Details { password, ..sample() }.join().is_err());
        }
        assert!(Details { password: "", security: Security::Open, ..sample() }.join().is_ok());
    }
    #[test]
    fn wifi_qr_escapes_delimiters_and_preserves_spaces() {
        let d = Details { ssid: r#"Home;:,\""#, password: " 123456 ", ..sample() };
        assert_eq!(d.qr_text(), r#"WIFI:T:WPA;S:Home\;\:\,\\\";P: 123456 ;H:true;;"#);
    }
}
