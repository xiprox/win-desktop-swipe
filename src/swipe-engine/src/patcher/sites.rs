//! Finds each patch site in twinui.pcshell.dll from the file on disk: the function by its public
//! symbol, then the instruction inside it by its shape. Nothing here depends on a Windows build;
//! a build whose code no longer has the expected shape gets an error for that feature only.

use std::collections::HashMap;

use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction, Mnemonic, OpKind, Register};

use super::pe::Pe;

pub const START_TOUCH_SWIPE: &str =
    "?StartTouchSwipe@VirtualDesktopGestureHandler@@UEAAJIAEBUTouchSwipeArgs@@@Z";
pub const UPDATE_SCALE: &str = "?UpdateScale@VirtualDesktopGestureContext@@QEAAXM@Z";
pub const ONE_F32: &str = "__real@3f800000";
pub const UPDATE_OFFSET: &str = "?UpdateOffset@VirtualDesktopGestureContext@@QEAAXHH@Z";
pub const WALLPAPERS: &str =
    "?ShowAndAnimateCustomWallpapers@VirtualDesktopGestureWindow@@IEAA_NXZ";
pub const CLICK_TO_DO: &str = "?IsC2DAllowedOnDeviceByPolicy@AIXPolicyHelper@@YA_NXZ";

/// Every public symbol the sites need. The mangled names carry the signatures (`_NXZ` is a bool
/// with no arguments, `XHH` is void with two ints), so finding a name also checks the patch fits.
pub const SYMBOLS: [&str; 6] = [
    START_TOUCH_SWIPE,
    UPDATE_SCALE,
    ONE_F32,
    UPDATE_OFFSET,
    WALLPAPERS,
    CLICK_TO_DO,
];

/// How far into a function the search reads. StartTouchSwipe and UpdateOffset are each under 2KB
/// on 10.0.26100.9974.
const SEARCH_BYTES: usize = 0x1800;

/// Bytes to write at an RVA, and the bytes the file has there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    pub rva: u32,
    pub original: Vec<u8>,
    pub patched: Vec<u8>,
}

/// Where the gain hook goes: the function's entry, and its first whole instructions (at least the
/// 5 bytes a jump needs), which the hook runs before jumping back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GainSite {
    pub rva: u32,
    pub prologue: Vec<u8>,
}

pub struct Sites {
    pub full_size: Result<Patch, String>,
    pub no_speed_cap: Result<Patch, String>,
    pub wallpapers: Result<Patch, String>,
    pub click_to_do: Result<Patch, String>,
    pub gain: Result<GainSite, String>,
}

pub fn find(pe: &Pe, symbols: &HashMap<String, u32>) -> Sites {
    let sym = |name: &str| {
        symbols
            .get(name)
            .copied()
            .ok_or_else(|| format!("{} isn't in Explorer's symbols", short(name)))
    };
    Sites {
        full_size: sym(START_TOUCH_SWIPE).and_then(|f| {
            full_size(pe, f, sym(UPDATE_SCALE)?, sym(ONE_F32)?)
        }),
        no_speed_cap: sym(UPDATE_OFFSET).and_then(|f| no_speed_cap(pe, f)),
        wallpapers: sym(WALLPAPERS).and_then(|f| return_false(pe, f)),
        click_to_do: sym(CLICK_TO_DO).and_then(|f| return_false(pe, f)),
        gain: sym(UPDATE_OFFSET).and_then(|f| gain(pe, f)),
    }
}

/// The readable part of a mangled name, such as `StartTouchSwipe` for error messages.
fn short(name: &str) -> &str {
    name.trim_start_matches('?').split('@').next().unwrap_or(name)
}

fn decode(pe: &Pe, rva: u32, len: usize) -> Result<Vec<Instruction>, String> {
    let bytes = pe
        .bytes(rva, len)
        .ok_or_else(|| format!("RVA {rva:#x} isn't in the file"))?;
    let mut decoder = Decoder::with_ip(64, bytes, rva as u64, DecoderOptions::NONE);
    let mut out = Vec::new();
    while decoder.can_decode() {
        out.push(decoder.decode());
    }
    Ok(out)
}

/// The file's bytes for one decoded instruction.
fn instr_bytes(pe: &Pe, i: &Instruction) -> Result<Vec<u8>, String> {
    pe.bytes(i.ip() as u32, i.len())
        .filter(|b| b.len() == i.len())
        .map(<[u8]>::to_vec)
        .ok_or_else(|| "instruction runs past its section".to_string())
}

/// The offset of an instruction's 4-byte displacement, found by re-decoding it.
fn disp_offset(bytes: &[u8], ip: u64) -> Result<usize, String> {
    let mut decoder = Decoder::with_ip(64, bytes, ip, DecoderOptions::NONE);
    let instr = decoder.decode();
    let offsets = decoder.get_constant_offsets(&instr);
    if offsets.has_displacement() && offsets.displacement_size() == 4 {
        Ok(offsets.displacement_offset())
    } else {
        Err("instruction has no 4-byte displacement".into())
    }
}

fn is_rip_load(i: &Instruction, mnemonic: Mnemonic) -> bool {
    i.mnemonic() == mnemonic
        && i.op_count() == 2
        && i.op0_kind() == OpKind::Register
        && i.op1_kind() == OpKind::Memory
        && i.is_ip_rel_memory_operand()
}

/// StartTouchSwipe shrinks the desktops to 70% while you swipe: it loads 0.7 into xmm1 and calls
/// UpdateScale. Pointing that load at the 1.0 constant instead keeps them full size. The 0.7
/// constant itself stays, in case other code shares it.
fn full_size(pe: &Pe, func: u32, update_scale: u32, one: u32) -> Result<Patch, String> {
    if pe.read_u32(one) != Some(1.0f32.to_bits()) {
        return Err("Explorer's 1.0 constant isn't 1.0".into());
    }
    let code = decode(pe, func, SEARCH_BYTES)?;
    for (n, i) in code.iter().enumerate() {
        if !is_rip_load(i, Mnemonic::Movss) || i.op0_register() != Register::XMM1 {
            continue;
        }
        let target = i.ip_rel_memory_address() as u32;
        if pe.read_u32(target) != Some(0.7f32.to_bits()) {
            continue;
        }
        let calls_scale = code[n + 1..code.len().min(n + 5)].iter().any(|c| {
            c.flow_control() == FlowControl::Call && c.near_branch_target() == update_scale as u64
        });
        if !calls_scale {
            continue;
        }
        let original = instr_bytes(pe, i)?;
        let at = disp_offset(&original, i.ip())?;
        let disp = one as i64 - i.next_ip() as i64;
        let disp = i32::try_from(disp).map_err(|_| "1.0 constant out of reach")?;
        let mut patched = original.clone();
        patched[at..at + 4].copy_from_slice(&disp.to_le_bytes());
        return Ok(Patch {
            rva: i.ip() as u32,
            original,
            patched,
        });
    }
    Err("StartTouchSwipe has no 0.7 scale load before UpdateScale".into())
}

/// UpdateOffset caps the swipe's speed at 1.5 screen widths a second: it loads 1.5, compares the
/// speed with it, and clamps unless `jbe` skips the clamp. Making that jump unconditional removes
/// the cap. The 1.5 constant stays, because other code (TouchEdgeGripperWindow) shares it.
fn no_speed_cap(pe: &Pe, func: u32) -> Result<Patch, String> {
    let code = decode(pe, func, SEARCH_BYTES)?;
    for (n, i) in code.iter().enumerate() {
        if !is_rip_load(i, Mnemonic::Movsd) || !i.op0_register().is_xmm() {
            continue;
        }
        if pe.read_u64(i.ip_rel_memory_address() as u32) != Some(1.5f64.to_bits()) {
            continue;
        }
        let limit = i.op0_register();
        let window = &code[n + 1..code.len().min(n + 16)];
        let Some(cmp) = window.iter().position(|c| {
            matches!(c.mnemonic(), Mnemonic::Comisd | Mnemonic::Ucomisd)
                && c.op_count() == 2
                && c.op1_kind() == OpKind::Register
                && c.op1_register() == limit
        }) else {
            continue;
        };
        let Some(jump) = window.get(cmp + 1) else {
            continue;
        };
        if jump.mnemonic() != Mnemonic::Jbe {
            return Err("UpdateOffset's speed comparison isn't followed by jbe".into());
        }
        let original = instr_bytes(pe, jump)?;
        let patched = match original.as_slice() {
            [0x76, rel] => vec![0xEB, *rel],
            [0x0F, 0x86, r @ ..] if r.len() == 4 => {
                // A 6-byte jbe becomes a 5-byte jmp and a nop, so the offset grows by one.
                let rel = i32::from_le_bytes(r.try_into().unwrap()) + 1;
                let mut p = vec![0xE9];
                p.extend_from_slice(&rel.to_le_bytes());
                p.push(0x90);
                p
            }
            _ => return Err("UpdateOffset's jbe has an unexpected encoding".into()),
        };
        return Ok(Patch {
            rva: jump.ip() as u32,
            original,
            patched,
        });
    }
    Err("UpdateOffset has no 1.5 speed limit".into())
}

/// `xor eax, eax; ret` at a bool function's entry: it returns false without running.
fn return_false(pe: &Pe, func: u32) -> Result<Patch, String> {
    const RETURN_FALSE: [u8; 3] = [0x31, 0xC0, 0xC3];
    let code = decode(pe, func, 16)?;
    if code.first().is_none_or(Instruction::is_invalid) {
        return Err("function entry doesn't decode".into());
    }
    let original = pe
        .bytes(func, 3)
        .filter(|b| b.len() == 3)
        .ok_or("function entry runs past its section")?
        .to_vec();
    Ok(Patch {
        rva: func,
        original,
        patched: RETURN_FALSE.to_vec(),
    })
}

/// The entry's first whole instructions that add up to at least 5 bytes. Each must run the same
/// anywhere, so none may be a jump, a call, or RIP-relative.
fn gain(pe: &Pe, func: u32) -> Result<GainSite, String> {
    let code = decode(pe, func, 32)?;
    let mut len = 0;
    for i in &code {
        if i.is_invalid()
            || i.flow_control() != FlowControl::Next
            || i.is_ip_rel_memory_operand()
        {
            return Err("UpdateOffset's entry can't be moved".into());
        }
        len += i.len();
        if len >= 5 {
            break;
        }
    }
    if len < 5 {
        return Err("UpdateOffset's entry is too short".into());
    }
    let prologue = pe
        .bytes(func, len)
        .ok_or("UpdateOffset's entry runs past its section")?
        .to_vec();
    Ok(GainSite {
        rva: func,
        prologue,
    })
}
