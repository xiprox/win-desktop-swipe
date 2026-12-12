//! The Graphite look: a dark instrument panel with one signal color. Everything is flat; depth
//! comes from the recessed recorder field and the rules between sections.

pub const BG: u32 = 0x1B1C1E;
/// The rules between sections, and the fainter ones between rows inside a section.
pub const RULE: u32 = 0x2A2B2F;
pub const RULE_SOFT: u32 = 0x26272B;
pub const TEXT: u32 = 0xECECEB;
pub const MUTED: u32 = 0x85878C;
pub const TITLE: u32 = 0x7F8186;
pub const STATUS_TEXT: u32 = 0xA3A5AA;

/// The recorder field is recessed: darker than the panel, with its own stroke.
pub const FIELD: u32 = 0x131416;
pub const FIELD_STROKE: u32 = 0x2D2F33;
pub const BUTTON: u32 = 0x26282C;
pub const BUTTON_HOVER: u32 = 0x303237;
pub const BUTTON_TEXT: u32 = 0xDCDCDB;

/// The one color: the fader cap, a switch that's on, and recording.
pub const SIGNAL: u32 = 0xFF5A1F;
pub const SIGNAL_TEXT: u32 = 0xFF8A5C;

pub const TRACK: u32 = 0x3B3D42;
pub const TICK: u32 = 0x45474C;
pub const TICK_MAJOR: u32 = 0x6D6F75;
pub const SWITCH_STROKE: u32 = 0x55575D;
pub const SWITCH_STROKE_HOVER: u32 = 0x7A7C82;
pub const SWITCH_KNOB: u32 = 0x6D6F75;

pub const OK: u32 = 0x3CCF6E;
pub const CAUTION: u32 = 0xF2B33D;
pub const CRITICAL: u32 = 0xFF6B6B;

pub const SANS: &str = "Segoe UI Variable Text";
pub const MONO: &str = "Cascadia Mono";
/// Windows 11's caption glyphs, from the font its own title bars use.
pub const ICONS: &str = "Segoe Fluent Icons";
