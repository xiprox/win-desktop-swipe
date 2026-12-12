<h1><img src="src/windows-swipe-fix/icons/app.svg" alt="" width="44" align="top"> Windows Swipe Fix</h1>

macOS-like virtual desktop switching on Windows 11.
Hold a mouse button or key and move the mouse, and your desktops slide along with it, gradually, the way a swipe on a Mac trackpad moves between Spaces.
Hold it halfway and both desktops stay live; let go to settle on the nearer one, or flick to switch.

![The Windows Swipe Fix window: the bound button, the Speed fader, the Click shows all desktops and Start with Windows switches, and a green "Explorer patched" line](.github/readme/window.png)

## How it works

Windows already has gradual desktop switching, but only for four fingers on a touchscreen.
So Windows Swipe Fix pretends to be a touchscreen: when you press your button, a fake touchscreen puts four fingers down, and as you move the mouse, the fingers move with it.
The swipe you see is Windows' own, while your cursor stays put.

## What it fixes in Windows along the way

Windows' touch swipe was never meant for this, and it shows.
Windows Swipe Fix patches Explorer in memory to fix it:

- **No gradual switching without touch.**
  Without a touchpad or touchscreen, Windows can only jump between desktops (Ctrl+Win+Arrow); there's no way to drag the next one in.
- **The desktops shrink to 70% while you drag.**
  They stay full size.
- **The desktops can't keep up with your hand.**
  Explorer caps how fast they follow at 1.5 screen widths a second; the cap is gone.
- **Every swipe starts a quarter of a second late.**
  Before anything moves, Explorer loads every neighboring desktop's wallpaper through the thumbnail cache, on the same thread that handles your input.
  It skips that load.
- **Every touch event runs a hardware check.**
  Explorer asks whether Click to Do is allowed on every touch event, and the answer isn't cached: each time, it creates a new DirectX adapter factory, enumerates your GPUs, and reads policies.
  It skips the check, so fake touch no longer feeds Click to Do's two-finger press.
- **The first 17 pixels of every swipe are ignored.**
  Windows waits for that much movement before it starts the swipe, and then drops it.
  The fake fingers jump past it the moment you press, so the desktops follow from the first pixel.
- **One swipe can't reach the next desktop.**
  Fingers that start in the middle of the screen run out of room halfway to the next desktop.
  A hook in Explorer multiplies the swipe, so one swipe reaches a whole desktop at any Speed.
- **Background apps get throttled.**
  Once its window is hidden or on another desktop, Windows 11 slows an app's timers, and the fake fingers' movement turns choppy.
  The app opts out of that throttling.

## Everything else

- **Any button or key.**
  Click Record and press it: a mouse button other than the left one, or any key.
- **Logitech buttons.**
  Logi Options+ hides buttons like the MX Master's top button from Windows entirely; set the button to "Do nothing" in Options+, and Windows Swipe Fix reads it straight from the mouse.
- **Click for all desktops.**
  A click of the button, without moving, opens Task View, which shows every desktop.
  With that switch off, the click goes to the app under the cursor.
- **Speed.**
  One fader sets how far the desktops move for the same mouse movement.
- **Start with Windows.**
  It lives in the notification area; closing the window keeps it running.

## How to install it

Windows Swipe Fix runs on Windows 11 (x64).

1. Download `windows-swipe-fix.exe` from the [latest release](https://github.com/xiprox/windows-swipe-fix/releases/latest).
2. Run it.
   It isn't signed, so the first time, Windows SmartScreen stops it: click "More info", then "Run anyway".
3. Click Record, and press the button or key you want to hold.

## Good to know

- The patches live in Explorer's memory, never on disk, and go away when Explorer restarts; Windows Swipe Fix applies them again, and puts Explorer's code back when you quit.
- To find them, it downloads Microsoft's public symbols for `twinui.pcshell.dll` once per Windows update (about 30MB, from `msdl.microsoft.com`), and keeps only the few addresses it needs.
  It checks every byte before writing, and skips any patch that doesn't fit your Windows build; the window's last line says which.
- Some antivirus tools flag programs that write into another program's memory, which is what the patches do.
- While a window running as administrator has focus, Windows hides the mouse from Windows Swipe Fix, unless it runs as administrator too.

[NOTES.md](NOTES.md) has the measurements and the details of each patch.

## How to build it

With stable Rust installed, run this from the repository's root:

```bash
cargo run --release -p windows-swipe-fix
```

`src/` holds the Cargo workspace: `windows-swipe-fix` is the app (window and tray), and `swipe-engine` does the work (input hooks, the fake touchscreen, the Explorer patches, and Logitech buttons).

## License

[MIT](LICENSE)
