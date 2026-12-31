# Changes

What is under a version here becomes the text of its release, and what the program shows before it updates. So it is written for
those who use Smooth: what they will notice, in plain words.

## 0.5.3

### Dynamic Island

- The island sits opposite the taskbar. Hover to open it or click to keep it open. Turn it off in Settings → Bar to put the pill back on the taskbar.
- When idle, the island shrinks to a small, shadowless handle. During playback, hover over the sound bars to pause. Open Music for seeking, player switching and volume controls.
- Use Tools for system stats, weather, screenshots and shortcuts. Quick notes stay on your PC.

### Clock and reminders

- Start a preset timer, record stopwatch laps or run a focus session. Timer, focus and calendar alerts ring for four seconds. Dismiss an alert or snooze it for five minutes.
- Preview sounds and choose which alerts you hear in Settings → Notifications.

### Network status

- The taskbar and Quick Settings now show Ethernet when the wired connection is in use. Wi-Fi controls stay available when both adapters are connected.

Independent UG88 edition of fursonek/smooth, modified December 31, 2026. Distributed under GNU GPL v3 without warranty. The installer and release include the matching source and licenses.

## 0.5.2

### Smoother settings and panels

- Switching sections keeps the sidebar steady. Changing the theme, accent or taskbar position keeps your place on the page.
- Panels settle without bouncing. Highlights glide between nearby controls and skip long jumps.

### Taskbar and app menus

- Right-click a hidden icon to open its app's menu. Click elsewhere inside Quick Settings to dismiss just the menu.
- Switch between menus or activate another taskbar control in one click. Press Ctrl+Shift+C to copy an open standard tray menu as an image.
- Alt+Tab now keeps the window you select with the mouse when you release Alt. Maximized windows leave the reserved taskbar area accessible.

### Calendar

- Browse earlier dates and review past events. For today or a future date, type an event and click + or press Enter to add it.

Independent UG88 edition of fursonek/smooth, modified December 30, 2026. Distributed under GNU GPL v3 without warranty. The installer and release include the matching source and licenses.

## 0.5.1

Independent UG88 edition of fursonek/smooth, modified December 26, 2026. Copyright belongs to the respective contributors. Distributed under GNU GPL v3 without warranty. The matching source and licenses are available from this release and the installer.

### More reliable updates

- Smooth can still check for updates when GitHub limits anonymous API requests. It verifies the installer name, version, size and SHA-256 before replacing the running copy.
- Open Settings → About to check now. You choose when to install an update.

If you have version 0.4.1 or earlier, run Smooth-Setup.exe once to switch to the UG88 update feed.

## 0.5.0

### First UG88 release

- Install Smooth with a single Windows 11 x64 setup file. Open Settings → About to check for updates from UG88/smooth.
- Use the Wi-Fi tile for the Windows picker or open its arrow for saved networks, manual entry and QR sharing.
- Turn on the optional live list to see nearby networks after granting Windows location access.
- Long Wi-Fi names now leave space for the arrow. Smooth also restores the taskbar and restarts quietly after interruptions.

If you have a 0.4.1 build, run Smooth-Setup.exe once to switch to the UG88 update feed.

## 0.4.1

### Fixed

- Maximized windows end where the bar begins. The space for the bar was not kept before, so it covered their edge.
- Pinned programs like Steam and Proton VPN have their icon back, and open with a click.
- Icons of programs in the background stay in the list. Some of them, Proton VPN for one, were gone after a moment.
- Windows of programs that run as administrator come back when you click them on the bar.
- Pins keep the order they have on the Windows taskbar, also when some of the programs are open already.
- Smooth no longer closes right after its start on some versions of Windows when there are a few notifications.
- The bar no longer waits for the Windows taskbar to answer. That could make it hang, most of all on older versions of Windows 11.
- Events that repeat every month show all their dates, and "the second Tuesday" or "the last working day" are understood.

### Better

- Win+B goes to the icons of programs in the background. The arrow keys move between them, and Shift+F10 or the menu key opens their
  menu.

Most of this comes from people who found the cause or sent the fix. Thank you @sakazux, @sh-ayu, @pyrosensei, @pabloescobar-reborn,
@sivasaiboggu and @MortezaFp!

## 0.4.0

### New

- Win+V opens what you copied: texts, links, colours, files, and pictures large enough to see. Type to search, and Enter puts it
  right where you were typing. What you need often can be kept for good.
- A screenshot flies into the pill and waits there for a few seconds. Drag it into a chat or a folder, or point at it for a closer
  look and draw on it. It goes away by itself and stays in the list. If you would rather not see it, there is a switch under
  *Settings → Notifications*.
- Everything in the list can be dragged out into any program.

### Better

- The bar no longer comes out over a game or a video in full screen when the pointer gets to the edge of the screen.

## 0.3.1

### Better

- A program started from Start, from search or from the bar has the keyboard at once. Before, you often had to click into it first,
  most of all with browsers.

## 0.3.0

### New

- The menu of an app in Start and in search opens the location of its file, and uninstalls it after a question. Apps from the Store
  also have a way to their settings there.
- The menu of an app on the bar opens the location of its file too.

### Better

- Menus over a panel are frosted, so that the text under them no longer shines through.

## 0.2.0

The first version to download, and the first that can replace itself with the next one.

### New

- Smooth looks for new versions. The pill says when there is one, a click shows what is new, and one more click brings it. If the
  new version does not start, the old one takes its place again.
- Windows can be moved by dragging their preview out of the bar, also to another screen.
- The agents of T3 Code can speak up in the pill when they need an answer. It is off until you switch it on under Notifications.
- Apps found by searching can be pinned to Start.

### Better

- Alt+Tab lays windows out wider than tall, so two or three of them are next to each other.
- A bar that hides comes back faster, and spreads out from where the pointer is.
- AI limits take less room: small rings on the bar, everything else after a click.
