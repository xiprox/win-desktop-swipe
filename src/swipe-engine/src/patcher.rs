//! Patches Explorer's touchscreen desktop swipe in memory, per feature and best effort.
//!
//! Each site is resolved for the twinui.pcshell.dll Explorer has loaded (`sites`), and its bytes
//! in Explorer must equal the file's original bytes or the patched ones before anything is
//! written; a feature whose site doesn't fit is reported off and the rest still apply. The
//! patches are gone when Explorer restarts, so the engine calls `ensure` every few seconds.

pub mod pe;
mod remote;
pub mod sites;
mod symbols;

use remote::Remote;
use sites::{GainSite, Patch};

const DLL: &str = "twinui.pcshell.dll";

// The gain hook's memory: code at the start, the gain as an f32 at +0x40, and "SWGN" at +0x44 so
// a later run (or the C# playground, which uses the same layout) recognizes its own hook.
const CAVE_SIZE: usize = 0x1000;
const CAVE_GAIN: usize = 0x40;
const CAVE_SIGNATURE: usize = 0x44;
const SIGNATURE: u32 = 0x4E47_5753;

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    On,
    Off(String),
}

impl State {
    pub fn is_on(&self) -> bool {
        matches!(self, State::On)
    }
}

/// What's patched in the Explorer the patcher last connected to.
#[derive(Clone, Debug, PartialEq)]
pub struct Features {
    /// The desktops stay full size during the swipe instead of 70%.
    pub full_size: State,
    /// No cap on how fast the desktops follow.
    pub no_speed_cap: State,
    /// Explorer skips loading each desktop's wallpaper when a swipe starts.
    pub wallpapers: State,
    /// Explorer skips its Click to Do hardware check on every touch event.
    pub click_to_do: State,
    /// Explorer multiplies the swipe's movement by the engine's gain.
    pub gain: State,
}

struct Applied {
    addr: usize,
    original: Vec<u8>,
    patched: Vec<u8>,
}

struct Connection {
    remote: Remote,
    features: Features,
    cave: Option<usize>,
    gain: f32,
    /// Patches this run wrote or found in place, to undo on quit.
    applied: Vec<Applied>,
}

#[derive(Default)]
pub struct Patcher {
    conn: Option<Connection>,
}

impl Patcher {
    pub fn new() -> Patcher {
        Patcher::default()
    }

    /// Whether the last `ensure` left a connection to a running Explorer.
    pub fn is_current(&self) -> bool {
        self.conn.as_ref().is_some_and(|c| c.remote.is_alive())
    }

    /// Patches Explorer unless the Explorer patched last is still running. `progress` hears about
    /// slow steps, such as a symbol download.
    pub fn ensure(&mut self, gain: f32, progress: &dyn Fn(&str)) -> Result<Features, String> {
        if let Some(c) = &self.conn
            && c.remote.is_alive()
        {
            return Ok(c.features.clone());
        }
        self.conn = None;
        let conn = connect(gain, progress)?;
        let features = conn.features.clone();
        self.conn = Some(conn);
        Ok(features)
    }

    /// Sets the gain the hook multiplies by, if the hook is in.
    pub fn set_gain(&mut self, gain: f32) -> Result<(), String> {
        let Some(c) = &mut self.conn else {
            return Ok(());
        };
        let Some(cave) = c.cave else {
            return Ok(());
        };
        if c.gain != gain {
            c.remote.write(cave + CAVE_GAIN, &gain.to_le_bytes())?;
            c.gain = gain;
        }
        Ok(())
    }

    /// Puts back the original bytes of everything this run patched, where Explorer still has the
    /// patched bytes. The hook's memory stays allocated, since a thread could be inside it.
    pub fn restore(&mut self) {
        let Some(c) = self.conn.take() else {
            return;
        };
        if !c.remote.is_alive() {
            return;
        }
        for a in c.applied.iter().rev() {
            if c.remote.read(a.addr, a.patched.len()).ok().as_deref() == Some(&a.patched[..]) {
                let _ = c.remote.write_protected(a.addr, &a.original);
            }
        }
    }
}

fn connect(gain: f32, progress: &dyn Fn(&str)) -> Result<Connection, String> {
    let (pid, module) = remote::find_explorer(DLL)?;
    let remote = Remote::open(pid)?;
    let file = std::fs::read(&module.path)
        .map_err(|e| format!("couldn't read {}: {e}", module.path))?;
    let pe = pe::Pe::parse(&file)?;
    let headers = remote.read(module.base, 0x1000)?;
    let live = pe::identity(&headers)
        .ok_or("Explorer's copy of twinui.pcshell.dll has no PE header")?
        .1;
    if live != pe.identity {
        return Err(
            "Explorer runs a different twinui.pcshell.dll than the one on disk (restart Windows to finish an update)"
                .into(),
        );
    }
    let cv = pe
        .codeview()
        .ok_or("twinui.pcshell.dll names no PDB")?;
    let symbols = symbols::resolve(&cv, progress)?;
    let sites = sites::find(&pe, &symbols);

    let base = module.base;
    let mut applied = Vec::new();
    let mut apply = |site: Result<Patch, String>| -> State {
        match site.and_then(|p| apply_patch(&remote, base, &p)) {
            Ok(a) => {
                applied.push(a);
                State::On
            }
            Err(e) => State::Off(e),
        }
    };
    let full_size = apply(sites.full_size);
    let no_speed_cap = apply(sites.no_speed_cap);
    let wallpapers = apply(sites.wallpapers);
    let click_to_do = apply(sites.click_to_do);
    let (gain_state, cave) = match sites.gain.and_then(|s| hook_gain(&remote, base, &s, gain))
    {
        Ok((cave, a)) => {
            applied.extend(a);
            (State::On, Some(cave))
        }
        Err(e) => (State::Off(e), None),
    };
    Ok(Connection {
        remote,
        features: Features {
            full_size,
            no_speed_cap,
            wallpapers,
            click_to_do,
            gain: gain_state,
        },
        cave,
        gain,
        applied,
    })
}

fn apply_patch(remote: &Remote, base: usize, p: &Patch) -> Result<Applied, String> {
    let addr = base + p.rva as usize;
    let live = remote.read(addr, p.original.len())?;
    if live != p.patched {
        if live != p.original {
            return Err("Explorer's code there isn't what the file has".into());
        }
        remote.write_protected(addr, &p.patched)?;
        if remote.read(addr, p.patched.len())? != p.patched {
            return Err("the patch didn't stick".into());
        }
    }
    Ok(Applied {
        addr,
        original: p.original.clone(),
        patched: p.patched.clone(),
    })
}

/// Puts the gain hook in, or finds the one an earlier run left, and sets its gain. Returns the
/// hook's memory, and the entry jump to undo on quit if this run wrote it.
fn hook_gain(
    remote: &Remote,
    base: usize,
    site: &GainSite,
    gain: f32,
) -> Result<(usize, Option<Applied>), String> {
    let entry = base + site.rva as usize;
    let len = site.prologue.len();
    let live = remote.read(entry, len)?;
    if live[0] == 0xE9 {
        let rel = i32::from_le_bytes(live[1..5].try_into().unwrap());
        let cave = (entry as i64 + 5 + rel as i64) as usize;
        let sig = remote.read(cave + CAVE_SIGNATURE, 4).ok();
        if sig.as_deref() != Some(&SIGNATURE.to_le_bytes()[..]) {
            return Err("something else already hooks UpdateOffset".into());
        }
        remote.write(cave + CAVE_GAIN, &gain.to_le_bytes())?;
        // The cave runs the original prologue, so putting it back undoes the hook.
        let undo = Applied {
            addr: entry,
            original: site.prologue.clone(),
            patched: live,
        };
        return Ok((cave, Some(undo)));
    }
    if live != site.prologue {
        return Err("UpdateOffset's entry isn't what the file has".into());
    }
    let cave = remote.alloc_near(entry, CAVE_SIZE)?;
    remote.write(cave, &build_cave(cave, entry, &site.prologue, gain)?)?;
    let rel = i32::try_from(cave as i64 - (entry as i64 + 5))
        .map_err(|_| "hook memory out of reach")?;
    let mut jump = vec![0xE9];
    jump.extend_from_slice(&rel.to_le_bytes());
    jump.resize(len, 0x90);
    remote.write_protected(entry, &jump)?;
    Ok((
        cave,
        Some(Applied {
            addr: entry,
            original: site.prologue.clone(),
            patched: jump,
        }),
    ))
}

/// The hook: scale UpdateOffset's delta (edx) and velocity (r8d) by the gain, run the prologue the
/// entry jump replaced, and jump back past it. xmm4 and xmm5 are volatile in the x64 calling
/// convention, and UpdateOffset(int, int) takes no float arguments, so the hook can use them.
fn build_cave(cave: usize, entry: usize, prologue: &[u8], gain: f32) -> Result<Vec<u8>, String> {
    let mut code = vec![0xCCu8; CAVE_GAIN + 8];
    let mut i = 0;
    let emit = |code: &mut Vec<u8>, bytes: &[u8], i: &mut usize| {
        code[*i..*i + bytes.len()].copy_from_slice(bytes);
        *i += bytes.len();
    };
    let rip_to_gain = |i: usize| ((CAVE_GAIN as i64) - (i as i64 + 4)) as i32;

    emit(&mut code, &[0xF3, 0x0F, 0x2A, 0xE2], &mut i); // cvtsi2ss xmm4, edx
    emit(&mut code, &[0xF3, 0x0F, 0x59, 0x25], &mut i); // mulss xmm4, [rip+gain]
    let d = rip_to_gain(i).to_le_bytes();
    emit(&mut code, &d, &mut i);
    emit(&mut code, &[0xF3, 0x0F, 0x2D, 0xD4], &mut i); // cvtss2si edx, xmm4
    emit(&mut code, &[0xF3, 0x41, 0x0F, 0x2A, 0xE8], &mut i); // cvtsi2ss xmm5, r8d
    emit(&mut code, &[0xF3, 0x0F, 0x59, 0x2D], &mut i); // mulss xmm5, [rip+gain]
    let d = rip_to_gain(i).to_le_bytes();
    emit(&mut code, &d, &mut i);
    emit(&mut code, &[0xF3, 0x44, 0x0F, 0x2D, 0xC5], &mut i); // cvtss2si r8d, xmm5
    if i + prologue.len() + 5 > CAVE_GAIN {
        return Err("UpdateOffset's prologue is too long for the hook".into());
    }
    emit(&mut code, prologue, &mut i);
    emit(&mut code, &[0xE9], &mut i); // jmp entry + prologue
    let back = (entry + prologue.len()) as i64 - (cave as i64 + i as i64 + 4);
    let back = i32::try_from(back).map_err(|_| "hook memory out of reach")?;
    emit(&mut code, &back.to_le_bytes(), &mut i);

    code[CAVE_GAIN..CAVE_GAIN + 4].copy_from_slice(&gain.to_le_bytes());
    code[CAVE_SIGNATURE..CAVE_SIGNATURE + 4].copy_from_slice(&SIGNATURE.to_le_bytes());
    Ok(code)
}
