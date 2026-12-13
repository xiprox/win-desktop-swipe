# Windows Desktop Swipe: technical notes

How the swipe works, what in Windows shaped it, and the Explorer patches, as measured on Windows 11 build 26300 (twinui.pcshell.dll 10.0.26100.9974) with one 5120x1440 monitor, 2026-12-12.
The prototypes behind these numbers were C# test harnesses, kept out of this repository.

## Decisions

- Stack: Rust with GPUI through `gpui-kit`: `src/swipe-engine` (patcher, hooks, injector, Logitech listener) and `src/win-desktop-swipe` (window, tray).
- Look: "Graphite instrument", dark only, chosen from `design/mockup3.html` (variant E) over a Windows 11 Settings look, a glow-and-gradient look, a warm paper look, and a plain neutral dark one.
  Flat: no gradients or glows; one signal orange (#FF5A1F) for the fader cap, a switch that's on, and recording; Segoe UI Variable Text, Cascadia Mono for the Speed readout; uppercase section labels; rules between sections.
- Window: custom title bar (drag area and close only); "Hold to swipe" is a recessed shortcut-recorder field showing the binding with a separate Record button (recording: orange outline, pulsing dot, "Press any mouse button or key", Cancel; Esc cancels); Speed is a fader with ticks; "Click shows all desktops" (a click opens Task View with Win+Tab, on by default; off, the click goes on to the app) and "Start with Windows" switches; a status line ("Explorer patched", partly, or not).
- Up and down (Task View and show desktop) is off and has no switch, because it felt unreliable in use; the engine still supports it (`Settings::allow_vertical`, forced off on load).
- Name: "Windows Desktop Swipe", plainly what it is; the repository, crate, and exe are `win-desktop-swipe`. The name lives in `swipe_engine::APP_NAME` (title, tray, Run value, settings folders); `OLD_APP_NAMES` lists earlier names ("Windows Swipe Fix", "Desktop Swipe") whose settings, symbol cache, and Run value are carried over.
- Icon: `src/win-desktop-swipe/icons/app.svg` (graphite tile with two desktops mid-swipe, cut off by its edges: the one being left in light gray, the one being swiped to in orange); `cargo run -p win-desktop-swipe --example make_icons` writes app.ico, tray.png, and preview.png.
- Tray icon; closing the window closes it to the tray; the tray menu has Open, Start with Windows, an update item, and Quit. Quitting puts Explorer's code back.
- Start with Windows is a Task Scheduler logon task at priority 4 (`autostart.rs`), not a Run-key value: the app took long to appear after sign-in with the Run key, which Windows starts late. `autostart::migrate` moves Run-key entries (current and old names) to the task, and repoints the task when the exe moves. The process raises itself to above-normal priority, and patching retries every 2s while Explorer isn't up yet.
- Updates: Velopack from the GitHub releases, as plates does it (`updates.rs`): a look 30s after start and every 6 hours, a background download, then an install that restarts the app. The window's footer shows the version (click to look now), progress, and an orange "Restart to update" when one is ready; the tray's item mirrors it. With the window closed and no swipe held, a ready update installs by itself and the app restarts in the tray with `--background`; quitting with one ready installs it on the way out. `set_auto_apply_on_startup(false)`, so a second start never installs over the running copy. The Velopack uninstall hook removes the logon task.
- Always on, no option: fingers down on press, no touch dots.
- Explorer patching is dynamic and best effort per feature (symbols plus instruction shape), never gated on a fixed build number; the status line names what's missing.

## How the swipe works

- A fake touchscreen: `CreateSyntheticPointerDevice(PT_TOUCH, 10, POINTER_FEEDBACK_NONE)`, four contacts at offsets (-150,30), (-50,0), (50,8), (150,40) from an anchor.
  A dedicated thread sends a frame every 4ms: `DOWN|INRANGE|INCONTACT`, then `UPDATE|INRANGE|INCONTACT`, then `UP`.
  The device is created per gesture and destroyed after 1.5s idle, because Windows thinks a touchscreen is attached while it exists.
- Input: `WH_MOUSE_LL` swallows the trigger and blocks `WM_MOUSEMOVE` while armed (cursor frozen); raw input with `RIDEV_INPUTSINK` gives unaccelerated deltas; if no raw input arrives after 3 hook moves, the hook's deltas drive the fingers.
  `WH_KEYBOARD_LL` is installed only while a key is the trigger or Record is waiting.
- Press-to-start: on press, the fingers go down at the monitor center and move 17px right in the next frame.
  Windows' recognizer ignores the first ~17px and then subtracts them, so this removes its dead zone and starts Explorer's ~0.1s setup before the mouse moves.
  The push direction doesn't matter: Explorer measures from where it recognized the swipe.
- Speed split: `explorerGain = max(speed, W*1.05 / (W/2 - 250))`, `fingerGain = speed / explorerGain`; fingers stay 250px from the left and right edges, 150px from top and bottom.
  This gives at least one full desktop of reach each way from center.
- Click: a release within 250ms after at most 4 mouse counts of movement is a click.
  The fingers stay still until 155ms after their last movement, then lift, then the click opens Task View (Win+Tab) or is re-sent to the app, with `SendInput`, tagged `dwExtraInfo = 0x53574950` so the hooks ignore it.
  Explorer decides flicks by the fastest speed in its last ~150ms (15 buckets of 10ms), and that includes the 17px push; sliding the fingers back or lifting sooner reads as a flick and switches desktops.
- Up and down (hidden, off): the fingers go down on the first movement instead of on press, and follow both axes.
- The process calls `SetProcessInformation(ProcessPowerThrottling)` with `EXECUTION_SPEED | IGNORE_TIMER_RESOLUTION` and state 0, plus `timeBeginPeriod(1)`.
  Without it, Windows 11 ignores the timer resolution once the window is on another desktop and finger frames arrive in 15.6ms bursts.
- Hooks don't see input while an elevated window has focus unless the app runs elevated.

## Logitech buttons

Logi Options+ takes over a button whenever it's set to anything custom, "Do nothing" included, and the mouse then reports it only as a HID++ notification on Logitech's vendor HID collection.
`src/swipe-engine/src/logitech.rs` opens those collections (usage FF00:0002 on receivers, FF43:0202 over Bluetooth) alongside Options+, asks each device for the feature index of REPROG_CONTROLS_V4 (0x1B04), and reads its divertedButtonsEvent.
It never changes the mouse's settings.
An MX Master 3 over Bluetooth answers with index 9, and its top button (CID 0x00C4) binds and holds (measured 2026-12-12).
`cargo run -p swipe-engine --example logitech` prints what it finds and every diverted press for 20s.

## Windows behavior that shaped this

- One touch swipe moves at most one desktop; past the neighbor Explorer shows empty space.
- Lifting and re-placing the fingers commits the switch at once, but the next swipe doesn't track for at least 300ms.
- `POINTER_FLAG_CANCELED` on lift is accepted and ignored: a flick still switches.
- Both desktops are live while the swipe is held halfway.
- `TouchGestureProcessor::IsQuickSwipe` (a 250ms window) has no effect on the start delay.
- Windows' `GestureRecognizer` with Explorer's settings (Hold, translate X/Y, multi-finger pan, HoldRadius 15) delivers updates within ~9ms; the recognizer isn't the cause of any delay.

## Explorer patches

All live in `twinui.pcshell.dll` inside `explorer.exe`, are written into memory with `WriteProcessMemory`, and are gone when Explorer restarts.
Each site is resolved from Microsoft's public symbols (PDB from `https://msdl.microsoft.com/download/symbols/<pdb>/<GUID><age>/<pdb>`, GUID and age from the DLL's RSDS debug entry), then the instruction is found by its shape.
The PDB is downloaded once per build; only the RVAs of the needed names are kept, in `%LOCALAPPDATA%\Windows Desktop Swipe\symbols.json`.
Before writing, the live bytes must equal the original bytes from the file on disk or the patched bytes; otherwise that feature is skipped.

| Feature | Symbol | Change |
| --- | --- | --- |
| Full size | `?StartTouchSwipe@VirtualDesktopGestureHandler@@UEAAJIAEBUTouchSwipeArgs@@@Z` | The `movss xmm1,[rip+c]` with c = float 0.7, right before `call ?UpdateScale@VirtualDesktopGestureContext@@QEAAXM@Z`: retarget its displacement to `__real@3f800000` (1.0f). |
| No speed cap | `?UpdateOffset@VirtualDesktopGestureContext@@QEAAXHH@Z` | After `movsd xmmN,[c]` with c = double 1.5, the `comisd ...,xmmN; jbe`: make the jump unconditional (76 to EB, or 0F 86 to E9 plus a nop). The 1.5 constant stays: `TouchEdgeGripperWindow::CreateXamlContent` shares it. |
| Quick start (wallpapers) | `?ShowAndAnimateCustomWallpapers@VirtualDesktopGestureWindow@@IEAA_NXZ` | `xor eax,eax; ret` (31 C0 C3). It returns "not high contrast", and makes every swipe load each neighbor's wallpaper through the thumbnail cache, synchronously on the input thread (~150-250ms). |
| Quick start (Click to Do) | `?IsC2DAllowedOnDeviceByPolicy@AIXPolicyHelper@@YA_NXZ` | `xor eax,eax; ret`. Explorer's touch handlers call it on every pointer event, and it runs an uncached hardware check (new DXCore adapter factory, GPU enumeration, policy reads). Touch then no longer feeds Click to Do's two-finger hold. |
| Swipe gain | `?UpdateOffset@VirtualDesktopGestureContext@@QEAAXHH@Z` (int delta, int velocity) | A 5-byte `jmp` at entry to a cave allocated within 2GB: `cvtsi2ss xmm4,edx; mulss xmm4,[gain]; cvtss2si edx,xmm4`, the same for r8d with xmm5, then the relocated prologue (48 8B C4 48 89 58 08 on this build), then `jmp` back. Gain float at cave+0x40, signature `SWGN` (0x4E475753) at cave+0x44 to recognize an existing cave. |

The mangled names carry the signatures (`_NXZ` = bool with no arguments, `XHH` = void with two ints), so finding a name also checks that the patch still fits.
The remaining ~100-120ms of swipe setup is window creation (including MSCTF), blur and shadow effects, a `DwmFlush`, D3D and DirectComposition setup, and gathering the neighbors' windows; press-to-start hides it.

## Files

- `src/swipe-engine/`: the engine. `cargo run -p swipe-engine --example selftest -- --keep` fakes clicks and flings (needs two desktops; `--keep` leaves Explorer patched on exit); `--example sites` prints the patch sites found in the local DLL; `--example logitech` probes Logitech mice.
- `src/win-desktop-swipe/`: the GPUI app. A debug build has a console for the engine's messages; a release build has none.
- `design/`: the HTML mockups the look was chosen from.
