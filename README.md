<h1><img src="src/windows-swipe-fix/icons/app.svg" alt="" width="44" align="top"> Windows Swipe Fix</h1>

Swipe between virtual desktops with your mouse, the way four fingers on a touchscreen do: hold a button or key, move the mouse, and the desktops follow your hand.

![The Windows Swipe Fix window: the bound button, the Speed fader, the Click shows all desktops and Start with Windows switches, and a green "Explorer patched" line](.github/readme/window.png)

## What it does

- **Hold and move.**
  Hold your chosen button or key and move the mouse sideways, and Windows' own four-finger touchscreen swipe follows it, with both desktops live while you're halfway.
  Let go to settle on the nearer desktop, or flick to switch.
- **Any button or key.**
  Click Record and press it: a mouse button other than the left one, or any key.
  Logitech buttons that Logi Options+ keeps from Windows, such as the MX Master's top button, work too, as long as Options+ is running and the button is set to "Do nothing" there.
- **Click for all desktops.**
  A click of the button, without moving, opens Task View, which shows every desktop.
  With that switch off, the click goes to the app under the cursor instead.
- **Speed.**
  One fader sets how far the desktops move for the same mouse movement.
- **Windows' swipe, fixed for a mouse.**
  Out of the box, the touchscreen swipe shrinks the desktops to 70%, caps how fast they follow, and starts a quarter of a second late.
  Windows Swipe Fix patches Explorer so the desktops stay full size, follow at any speed, and start at once, and so one swipe can reach a whole desktop.

## How to install it

Windows Swipe Fix runs on Windows 11 (x64).

1. Download `windows-swipe-fix.exe` from the [latest release](https://github.com/xiprox/windows-swipe-fix/releases/latest).
2. Run it.
   It isn't signed, so the first time, Windows SmartScreen stops it: click "More info", then "Run anyway".
3. Click Record, and press the button or key you want to hold.

It lives in the notification area: closing the window keeps it running, and its icon's menu turns Start with Windows on or off and quits it.

## How it works

- A fake touchscreen, made with Windows' synthetic pointer API, puts four fingers down when you press and moves them as you move the mouse, so the swipe is Windows' own.
  The cursor stays put while you hold the button.
- The patches are written into Explorer's memory, never to disk, and go away when Explorer restarts; Windows Swipe Fix applies them again, and puts Explorer's code back when you quit.
  To find them, it downloads Microsoft's public symbols for `twinui.pcshell.dll` once per Windows update (about 30MB, from `msdl.microsoft.com`), and keeps only the few addresses it needs.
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
