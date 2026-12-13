<h1><img src="src/win-desktop-swipe/icons/app.svg" alt="" width="44" align="top"> Windows Desktop Swipe</h1>

macOS-like virtual desktop switching on Windows 11.
Hold a mouse button or key and move the mouse, and your desktops slide along with it, gradually, the way a swipe on a Mac trackpad moves between Spaces.
Hold it halfway and both desktops stay live; let go to settle on the nearer one, or flick to switch.

![The Windows Desktop Swipe window: the bound button, the Speed fader, the Click shows all desktops and Start with Windows switches, and a green "Explorer patched" line](.github/readme/window.png)

## How it works

Without a touchpad or touchscreen, Windows can only jump between desktops (Ctrl+Win+Arrow).
Gradual switching exists only as the four-finger touchscreen swipe, so Windows Desktop Swipe pretends to be a touchscreen: when you press your button, a fake touchscreen puts four fingers down, and as you move the mouse, the fingers move with it.
The swipe you see is Windows' own, while your cursor stays put.

To make a mouse drive it well:

- Windows ignores the first 17 pixels of every swipe and then drops them, so the fake fingers jump past them the moment you press, and the desktops follow from the first pixel.
- Fingers that start in the middle of the screen run out of room halfway to the next desktop, so a hook in Explorer multiplies the swipe, and one swipe reaches a whole desktop at any Speed.
- Windows 11 slows the timers of an app whose window is hidden, which made the fingers stutter, so the app opts out of that throttling.

## What it fixes in Windows

Windows' four-finger swipe is broken for touchscreen users too.
Windows Desktop Swipe patches Explorer in memory to fix it:

- **Every swipe starts a quarter of a second late.**
  Before anything moves, Explorer loads every neighboring desktop's wallpaper through the thumbnail cache, on the same thread that handles your input.
  Windows Desktop Swipe skips the load.
- **Every touch event runs an AI hardware check.**
  On every single touch event, Explorer asks whether Click to Do, Windows' AI feature, is allowed on your PC, and never caches the answer: each time, it creates a new DirectX adapter factory, enumerates your GPUs, and reads policies.
  Windows Desktop Swipe skips the check, so touch no longer feeds Click to Do's two-finger press.
- **The desktops shrink to 70% while you drag.**
  They stay full size.
- **The desktops can't keep up with your hand.**
  Explorer caps how fast they follow at 1.5 screen widths a second.
  The cap is gone.

## Everything else

- **Any button or key.**
  Click Record and press it: a mouse button other than the left one, or any key.
- **Logitech buttons.**
  Logi Options+ hides buttons like the MX Master's top button from Windows entirely; set the button to "Do nothing" in Options+, and Windows Desktop Swipe reads it straight from the mouse.
- **Click for all desktops.**
  A click of the button, without moving, opens Task View, which shows every desktop.
  With that switch off, the click goes to the app under the cursor.
- **Speed.**
  One fader sets how far the desktops move for the same mouse movement.
- **Start with Windows.**
  It starts right as you sign in, through a Task Scheduler logon task rather than the Run key Windows holds back, and lives in the notification area; closing the window keeps it running.
- **Updates itself.**
  It looks for a new release now and then and downloads it in the background.
  With the window closed, it installs the update and restarts in the tray in about a second; with the window open, the window offers Restart to update.

## How to install it

Windows Desktop Swipe runs on Windows 11 (x64).

1. Download `win-desktop-swipe-win-x64-Setup.exe` from the [latest release](https://github.com/xiprox/win-desktop-swipe/releases/latest).
2. Run it.
   It isn't signed, so the first time, Windows SmartScreen stops it: click "More info", then "Run anyway".
   It installs into your user folder, without asking for administrator rights, and adds a Start menu shortcut.
3. Click Record, and press the button or key you want to hold.

To uninstall it, use Settings > Apps > Installed apps.

## Good to know

- The patches live in Explorer's memory, never on disk, and go away when Explorer restarts; Windows Desktop Swipe applies them again, and puts Explorer's code back when you quit.
- To find them, it downloads Microsoft's public symbols for `twinui.pcshell.dll` once per Windows update (about 30MB, from `msdl.microsoft.com`), and keeps only the few addresses it needs.
  It checks every byte before writing, and skips any patch that doesn't fit your Windows build; the window's last line says which.
- Some antivirus tools flag programs that write into another program's memory, which is what the patches do.
- While a window running as administrator has focus, Windows hides the mouse from Windows Desktop Swipe, unless it runs as administrator too.

[NOTES.md](NOTES.md) has the measurements and the details of each patch.

## How to build it

With stable Rust installed, run this from the repository's root:

```bash
cargo run --release -p win-desktop-swipe
```

`src/` holds the Cargo workspace: `win-desktop-swipe` is the app (window and tray), and `swipe-engine` does the work (input hooks, the fake touchscreen, the Explorer patches, and Logitech buttons).

## License

[MIT](LICENSE)
