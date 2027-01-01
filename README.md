<p align="center"><img src="docs/images/banner.webp" width="100%" alt="Smooth’s Dynamic Island above the taskbar expands to show music controls and stopwatch laps, then counts down to a timer alert and shrinks to its idle handle."></p>
<h1 align="center">Smooth</h1>

**Smooth · UG88 edition** is an independent modification of [fursonek/smooth](https://github.com/fursonek/smooth) by [UNTILGAMER (UG88)](https://github.com/UG88), modified December 31, 2026. Original work © Smooth contributors. This edition is free software under [GNU GPL version 3](LICENSE), without warranty. The original project retains its own authorship and is separate from this release.

**[Download Smooth Setup for Windows 11 x64](https://github.com/UG88/smooth/releases/latest/download/Smooth-Setup.exe)** · [Release notes](https://github.com/UG88/smooth/releases)

Changes include the Windows installer, taskbar recovery, Wi-Fi controls and QR sharing. The installer includes the source for this build, the GPL-3.0 license and third-party notices. Choose **Source code and licenses** in Setup to extract them. To rebuild the installer from the extracted directory, run `./package.ps1` in PowerShell 7 with Rust stable MSVC, Visual Studio C++ build tools and the Windows SDK installed. The output is `out\Smooth Setup.exe`.

The bar uses the lowest-cost physical Ethernet or Wi-Fi default route and falls back to the Windows connection profile. Ethernet wins a tie. When Ethernet is active, the main tile opens Ethernet settings. Use the Wi-Fi icon beside it for wireless networks. Tools also keeps separate Ethernet and Wi-Fi shortcuts.

In Quick settings, the Wi-Fi tile opens the Windows network picker by default. Use the arrow or right-click the tile to open Smooth's Wi-Fi panel. **Wi-Fi settings** and **Location settings** lead to Windows. **Saved networks** has its own page.

**Live list** is off by default. To see nearby networks in Smooth, allow desktop apps to use location in Windows and enable **Live list** on the Wi-Fi panel or in Smooth Settings → General. This changes the main tile to open Smooth. With the nearby page open, Smooth requests a scan about every 30 seconds and reads the results after four seconds. It does not change Windows privacy settings. Turning off the option restores the Windows picker.

For a saved password, choose **Password & QR** or open a saved profile. In Windows Settings select the network properties and choose **Show**. Smooth can also create a local QR code from a password you type. It never retrieves saved Wi-Fi passwords.
<p align="center">A shell for Windows 11: a floating bar of glass islands, and one pill that grows into whatever you need.</p>

![Dark theme: quick settings, home panel and Start above the bar](docs/images/dark.jpg)

Smooth takes the place of the taskbar, the Start menu, Alt+Tab and the quick settings. It is one native program
written in Rust, drawn by the compositor that Windows itself uses. No browser engine, no background service, no account.

> **Version 0.5.3 · Early release.** It runs, and it is careful with your taskbar, but it has been used on very few computers so
> far. `smooth --try` starts it next to the normal taskbar and changes nothing.

## What it does

**The bar** has one island per thing: apps, date and weather, memory, processor, disks, network, AI plan limits, GitHub
activity, screen time, wallpaper. Drag islands and apps to reorder them. Icons grow under the pointer, windows show live
previews that can be dragged to where the window should go, a program that wants you turns amber. It appears on every
screen, at the bottom or at the top, and always in the middle, whatever is on it. It can hide by itself, always or only
while a window reaches it: touch the edge of the screen and it comes out from under the pointer, spreading to both
sides.

**It answers to the touch.** Icons give way when pressed and hop when they open something, until its window is there. Buttons
light up from the point of the click, islands rise to meet the pointer. There is a calm style without the bounces, and
three speeds.

**Dynamic Island** places the pill at the top centre when the bar is at the bottom. Moving the bar to the top puts the pill at the bottom.
Hover briefly to preview Home, move away to dismiss it, or click to keep it open. In **Settings → Bar**, you can turn off hover,
choose whether an idle island becomes a thin handle over maximised windows, or turn off Dynamic Island to return the pill to the bar.
The idle island is a translucent, shadowless handle. It becomes thinner over maximised windows when **Slim when maximised** is enabled. A paused player has a compact resume button. During playback, hover over the sound bars to reveal Pause, or click the bars directly.
The island uses Smooth's existing window and events and has no separate background service.

- **Music** offers playback, seeking, ten-second skips and player switching when the player supports them. Volume, mute and output controls use Windows audio.
- **Clock** includes timer presets, focus sessions and stopwatch laps. Tap + while running to record a lap. Reset clears the laps.
- **Tools** shows CPU, RAM, network speed and configured weather. You can also take a screenshot, pick a colour, toggle Smooth's Do not disturb or adjust supported displays.
- **Notes** saves short entries in `quick-notes.json` in the local Smooth data folder. Copy sends a note to the Windows clipboard.

Timer, focus and event alarms ring for four seconds. Dismiss stops playback immediately. **+5 min** snoozes an alert until five minutes later while Smooth stays open. Cancel a snooze from Clock.

**The pill** shows music, a stopwatch, a countdown, upcoming events, notifications and volume changes. Open Home for these controls.

- player with seeking, timer and focus mode;
- stash: the last things you copied, and files you dropped on the pill, ready to be dragged out again into any program;
- to-do list, notifications, calendar. “Dentist at 3 pm tomorrow” is enough to add an event.

The stopwatch uses elapsed time and can be paused, resumed or reset after pausing. Turn it off in **Settings → Home panel**.
**Settings → Notifications → Sounds** has previews and switches for the stopwatch, timer and focus, calendar events, and app notifications.
Timed calendar reminders sound at the start of an event while Smooth is running. Untimed entries and all-day events stay quiet.
Focus and Do not disturb silence alerts. App notification sounds start off to avoid repeating Windows sounds.

**What you copied** opens with <kbd>Win</kbd>+<kbd>V</kbd>: texts, links, colours, files, and pictures you can actually see.
Type to search, arrows to choose, and <kbd>Enter</kbd> puts it right where you were typing. What you use often can be kept for good.

**A screenshot** flies into the pill and waits there for a few seconds. Drag it straight into a chat or a folder, or point at it for a
closer look and draw on it. If you do nothing, it goes away by itself, and is in the list if you need it later.

![The clipboard list and a screenshot in the pill](docs/images/clipboard.jpg)

**Start and search** open with the Windows key: apps, Steam games, settings, files, sums, a few words with a meaning
of their own (`timer 10`, `yt lo-fi`, `gh rust`), and the web. A right click on an app pins it, runs it as administrator, shows where
its file is, or uninstalls it.

**Alt+Tab** shows live windows. Type to filter, press a number to jump, Delete to close.

**AI plan limits** of all your accounts are one small mark on the bar, a ring for each that empties as the plan is used,
quiet until little is left. A click shows how much of every limit is left, when it starts over, and whether it will last at
this pace. The numbers come from what other programs keep on your computer: [T3 Code](https://github.com/pingdotgg/t3code)
(every account you use in it), Claude Code, Codex, or [any file or address of your own](#limits-from-anywhere).

**Agents.** If you let several of them work in T3 Code, the pill can tell you when one is done, has a question or needs your
permission, and a click opens that thread. Off until you switch it on under *Notifications*.

**Quick settings** hold Wi-Fi, Bluetooth, sound output, a volume for every app, brightness (external monitors too), power
mode, colour picker, night light, and the icons other programs keep in the notification area.

![Light theme: weather, home panel and Start](docs/images/light.jpg)

Colours follow the wallpaper. There is a dark and a light theme, English and Polish, keyboard control everywhere, names
and values for screen readers, and no movement when Windows is told to show no animations.

| Keys | |
|---|---|
| <kbd>Win</kbd> | Start and search |
| <kbd>Win</kbd>+<kbd>1</kbd>…<kbd>9</kbd> | that app on the bar; with <kbd>Shift</kbd> a new window |
| <kbd>Win</kbd>+<kbd>A</kbd> | quick settings |
| <kbd>Win</kbd>+<kbd>B</kbd> | focus the first notification-area icon in quick settings. Use the arrows to choose one and <kbd>Shift</kbd>+<kbd>F10</kbd> or the Menu key to open its menu |
| <kbd>Win</kbd>+<kbd>V</kbd> | what you copied; <kbd>Ctrl</kbd>+<kbd>Enter</kbd> copies it without pasting, <kbd>Ctrl</kbd>+<kbd>P</kbd> keeps it, <kbd>Ctrl</kbd>+<kbd>Tab</kbd> shows only pictures, texts or files |
| <kbd>Alt</kbd>+<kbd>Tab</kbd> | windows |
| middle click on an app | new window |
| drag a window's preview | move the window there, also to another screen; <kbd>Esc</kbd> puts it back |
| right click | opens the selected notification icon’s own app menu directly |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>C</kbd> | copy the active standard tray menu as an image while it is open |

The menu copy shortcut is active only for standard Windows tray menus and only when the shortcut is available. Apps that draw custom menus keep their own styling and shortcuts.

To show the bar on the main monitor alone, turn off *Settings → Bar → On every screen*.

## Your taskbar always comes back

Replacing a part of the system is only acceptable if it can never leave you without one.

- What the taskbar was like is written down **before** it is hidden.
- A second, tiny process waits for the first. When Smooth quits, crashes or is killed, even together with its process tree, that one
  puts the taskbar back. After a crash it also starts Smooth again, unless it had been running for less than a minute.
- No system file is touched, nothing is injected into other programs, no administrator rights are needed.
- If all else fails: `smooth --restore`.

## Getting it

Double-click **Smooth-Setup.exe** and choose **Install and launch**. Windows adds a Start menu shortcut for the current user. If you have version 0.4.1 or earlier, run this installer once to switch to UG88 releases. Future versions appear in **Settings → About**. The following commands are also available on a regular development build.

```
smooth.exe --try        beside the Windows taskbar, no keys taken
smooth.exe              the real thing
smooth.exe --install    copies it to your programs, with a shortcut
```

The file is not signed, so Windows may warn about it the first time. To build it yourself, get [Rust](https://rustup.rs) and the
Visual Studio C++ build tools, and run `cargo build --release`; the program is then in `target\release`.

`--quit` ends it, and `--uninstall` (or *Installed apps* in Windows) removes it. Settings, to-dos and the rest live in
`%LOCALAPPDATA%\Smooth`; `config.toml` can be edited by hand.

Needs Windows 11 on x64. So far it has run on one build of Windows, 26300.

**Updates** come from inside. When there is a new version, the pill says so; a click shows what is new, and *Update now* brings
it. Smooth is back within a second or two, with a running timer still running. If the new version does not start, the old one takes its place
again. Nothing is installed without that click, and *Settings → About* has a switch to stop looking.

## What it costs

Release build, Ryzen 7 9800X3D, Radeon RX 7900 XTX, Windows 11 build 26300, December 2026:

| | |
|---|---|
| Program file | 3.1 MB, nothing beside it |
| From starting it to seeing the bar | 120–150 ms |
| Private memory, one 1080p screen | 25 MB; 36 MB after Start has shown its apps |
| Private memory, three screens | 37 MB |
| Processor while nothing is touched | 0.4–0.9 % of one core (of sixteen), with the memory, processor and disk islands on |
| The guard process | under 1 MB |

The interface sleeps between events, and the compositor moves things at the refresh rate of each screen without it. Processor
time at rest comes from reading the load for the islands every two seconds, and from the sound wave while music plays.

## Privacy

There is no telemetry and no account. One thing is on from the start, and can be switched off under *Settings → About*: a few times a
day Smooth asks GitHub whether there is a new version. GitHub sees what it sees of every visitor, an address and the name of the program. Everything
else talks to the network only once you switch it on:

| | |
|---|---|
| New versions | a public request to [UG88 releases](https://github.com/UG88/smooth/releases) |
| Weather | what you type to find your town, then its coordinates, to [Open-Meteo](https://open-meteo.com) |
| GitHub activity | your public contributions page, once you enter a user name |
| Calendars | the `.ics` addresses you add |
| AI plan limits | the `https://` addresses you add, if any |

Login codes are found by looking at notifications on your computer, and stay there. The clipboard list, pictures included, is
a folder on your computer and nothing else. It can be switched off, and leaves out what password managers mark as private. AI plan limits come from files T3 Code and Codex keep on your computer and from the
status line of Claude Code, which you can connect in the settings; Smooth never signs in anywhere for them. The pictures of
people in notifications come from the list of notifications Windows keeps.

## Limits from anywhere

*Settings → AI limits → Something else* takes the path of a JSON file or an `https://` address. Whatever can write this
can put a limit on the bar:

```json
{
  "name": "Budget",
  "windows": [{ "label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200 }]
}
```

`used` is a percentage unless there is an `of`. `resets_at` is a date or Unix seconds, `minutes` is how long the limit runs; both
may be left out. For several accounts, give a list of these, or `{"accounts": [...]}`. The file is read again every few minutes.

## Known limits

- Virtual desktops and Win+Tab stay with Windows.
- Night light and casting have no public interface, so those tiles open the page Windows has for them.
- While a program that runs as administrator is in front, Windows keeps its keys from normal programs, so the Windows key and
  Alt+Tab behave as usual there.
- Some parts have only been tested with made-up data, because the computer they were written on does not have the hardware:
  battery, laptop brightness, joining a Wi-Fi network.
- Not tried at all: touch screens, input method editors, games in exclusive full screen, ARM64.

## The code

| | |
|---|---|
| [`crates/motion`](crates/motion) | springs that can be interrupted at any moment |
| [`crates/shapes`](crates/shapes) | colours, palettes from a wallpaper, rectangles |
| [`crates/compose`](crates/compose) | glass, shadows, text and springs on the Windows compositor |
| [`crates/core`](crates/core) | everything decided without asking Windows; fully unit-tested |
| [`crates/platform`](crates/platform) | windows, sound, media, notifications, network, taskbar |
| [`crates/shell`](crates/shell) | the program |

[docs/DESIGN.md](docs/DESIGN.md) explains how it works and why. [CONTRIBUTING.md](CONTRIBUTING.md) says how to change it.
The film and the banner above are code too: see [`film`](film).

## Licence

The program is free software under the [GNU GPL, version 3](LICENSE). `motion`, `shapes` and `compose` can be used in anything, under
MIT or Apache 2.0. Weather data by [Open-Meteo](https://open-meteo.com), CC BY 4.0.

Smooth is an independent project, not affiliated with or endorsed by Microsoft. Windows is a trademark of Microsoft.
