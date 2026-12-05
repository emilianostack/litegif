# ADR-012: Background mode and global shortcuts (`Alt+Shift+1/2/3`)

Date: 2026-12-05 · Status: accepted · Story: H-018

## Context
The user wants to keep LiteGif running in the background and record with global key
combinations, like the macOS screenshot shortcuts: one for an area, one for a window and one for
the full screen; pressing once starts and pressing again stops. The keys must exist on the 3
systems, must not clash with operating-system shortcuts and must be easy to use.

## Decision
1. **Default keys**

   | Action | Windows / Linux (X11) | macOS |
   | --- | --- | --- |
   | Area (select, then it records) | `Alt+Shift+1` | `⌃⇧1` (Ctrl+Shift+1) |
   | Foreground window | `Alt+Shift+2` | `⌃⇧2` |
   | Full screen | `Alt+Shift+3` | `⌃⇧3` |

   Avoided: `Ctrl+Alt+…` (it is AltGr on the Brazilian ABNT2 layout and types ¹²³), `Win+Shift+S`,
   `Win+Alt+R`, `Alt+PrtScn`, `Win+Shift+number` (taskbar), `Ctrl+Shift+7/8` (lists in Gmail/Docs)
   and `⌘⇧3/4/5/6` (macOS screenshots). `Alt+Shift` alone switches the keyboard layout on Windows
   when more than one layout is installed, but only when no other key is pressed with it, so
   `Alt+Shift+digit` does not trigger the switch.
2. **Crates**: `global-hotkey 0.9.0` (Windows `RegisterHotKey`, macOS Carbon, Linux X11 via
   `x11rb`, no GTK) and `tray-icon 0.26.1` on Windows/macOS only, without default features. On
   Linux the tray would require GTK/libappindicator, so there is no icon.
3. **Background = minimized window, never hidden.** Experiment on Windows: with `Visible(false)`
   eframe stops calling `update()` and does not even apply commands from other threads; minimized
   or off-screen it keeps running. A shortcut recording minimizes LiteGif, waits 400 ms (end of the
   animation) and records without a countdown; when it stops, the window is restored with the
   editor.
4. Closing the window with "keep running in the background" on (default on Windows/macOS)
   minimizes it; the tray has Open, the 3 recording modes and Quit. On Linux the option is off by
   default.
5. **Wayland**: the protocol offers no global shortcuts for apps; we detect it
   (`XDG_SESSION_TYPE`/`WAYLAND_DISPLAY`) and explain the limitation instead of registering through
   XWayland.
6. Targets: the foreground window (`GetForegroundWindow` on Windows; elsewhere the first listed
   window that is not LiteGif) and the monitor under the cursor (`GetCursorPos` on Windows;
   elsewhere the primary monitor). If a shortcut is already taken, the others keep working and the
   capture screen says so.
7. `litegif --background` starts minimized (for system startup items).

## Consequences
- Windows release binary ~6.0 MB (+~0.3 MB).
- The minimized window stays in the taskbar/Dock (native, predictable behavior).
- A recording shortcut pressed from the editor discards the open recording (it assumes explicit
  intent).
- Future: configurable keys, launch at login, cursor-based target on macOS/Linux and a
  `litegif --toggle` command for system shortcuts on Wayland (requires a single instance/IPC).
