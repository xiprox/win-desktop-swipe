//! The few parts of a 64-bit PE file the patcher reads: sections (to turn an RVA into a file
//! offset), the CodeView record (to name the matching PDB), and the header fields that tell
//! whether the file on disk is the one a process loaded.

pub struct Pe<'a> {
    pub data: &'a [u8],
    sections: Vec<Section>,
    pub identity: Identity,
    debug_dir: (u32, u32),
}

/// TimeDateStamp and SizeOfImage: equal in the file and in memory when they're the same build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub time_date_stamp: u32,
    pub size_of_image: u32,
}

struct Section {
    va: u32,
    raw_ptr: u32,
    raw_size: u32,
}

pub struct CodeView {
    pub guid: [u8; 16],
    pub age: u32,
    pub pdb_name: String,
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// The NT headers' offset and the identity fields, from the first page of an image, in a file or
/// in memory.
pub fn identity(headers: &[u8]) -> Option<(usize, Identity)> {
    let nt = u32_at(headers, 0x3C)? as usize;
    if headers.get(nt..nt + 4)? != b"PE\0\0" {
        return None;
    }
    let opt = nt + 24;
    if u16_at(headers, opt)? != 0x20B {
        return None; // not PE32+
    }
    Some((
        nt,
        Identity {
            time_date_stamp: u32_at(headers, nt + 8)?,
            size_of_image: u32_at(headers, opt + 56)?,
        },
    ))
}

impl<'a> Pe<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Pe<'a>, String> {
        let bad = || "not a 64-bit PE file".to_string();
        let (nt, identity) = identity(data).ok_or_else(bad)?;
        let sections_count = u16_at(data, nt + 6).ok_or_else(bad)? as usize;
        let opt_size = u16_at(data, nt + 20).ok_or_else(bad)? as usize;
        let opt = nt + 24;
        let dirs = u32_at(data, opt + 108).ok_or_else(bad)? as usize;
        let debug_dir = if dirs > 6 {
            (
                u32_at(data, opt + 112 + 6 * 8).ok_or_else(bad)?,
                u32_at(data, opt + 112 + 6 * 8 + 4).ok_or_else(bad)?,
            )
        } else {
            (0, 0)
        };
        let table = opt + opt_size;
        let mut sections = Vec::with_capacity(sections_count);
        for i in 0..sections_count {
            let s = table + i * 40;
            sections.push(Section {
                va: u32_at(data, s + 12).ok_or_else(bad)?,
                raw_size: u32_at(data, s + 16).ok_or_else(bad)?,
                raw_ptr: u32_at(data, s + 20).ok_or_else(bad)?,
            });
        }
        Ok(Pe {
            data,
            sections,
            identity,
            debug_dir,
        })
    }

    /// The file offset of `rva`, and how many bytes of its section follow it in the file.
    pub fn offset(&self, rva: u32) -> Option<(usize, usize)> {
        self.sections.iter().find_map(|s| {
            let into = rva.checked_sub(s.va)?;
            (into < s.raw_size).then(|| {
                let at = (s.raw_ptr + into) as usize;
                (at, (s.raw_size - into) as usize)
            })
        })
    }

    /// Up to `len` bytes at `rva`, cut at the end of its section.
    pub fn bytes(&self, rva: u32, len: usize) -> Option<&'a [u8]> {
        let (at, left) = self.offset(rva)?;
        self.data.get(at..at + len.min(left))
    }

    pub fn read_u32(&self, rva: u32) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(rva, 4)?.try_into().ok()?))
    }

    pub fn read_u64(&self, rva: u32) -> Option<u64> {
        Some(u64::from_le_bytes(self.bytes(rva, 8)?.try_into().ok()?))
    }

    pub fn codeview(&self) -> Option<CodeView> {
        let (rva, size) = self.debug_dir;
        let dir = self.bytes(rva, size as usize)?;
        for entry in dir.chunks_exact(28) {
            if u32_at(entry, 12)? != 2 {
                continue; // not IMAGE_DEBUG_TYPE_CODEVIEW
            }
            let len = u32_at(entry, 16)? as usize;
            let at = u32_at(entry, 24)? as usize;
            let record = self.data.get(at..at + len)?;
            if record.get(..4)? != b"RSDS" {
                continue;
            }
            let guid: [u8; 16] = record.get(4..20)?.try_into().ok()?;
            let age = u32_at(record, 20)?;
            let path = record.get(24..)?;
            let path = &path[..path.iter().position(|&b| b == 0).unwrap_or(path.len())];
            let path = String::from_utf8_lossy(path);
            let pdb_name = path.rsplit(['\\', '/']).next()?.to_string();
            return Some(CodeView {
                guid,
                age,
                pdb_name,
            });
        }
        None
    }
}

impl CodeView {
    /// The symbol server's folder name for this PDB: the GUID as one uppercase hex string with
    /// its first three fields in their usual order, then the age in hex.
    pub fn key(&self) -> String {
        let g = &self.guid;
        let mut key = format!(
            "{:08X}{:04X}{:04X}",
            u32::from_le_bytes([g[0], g[1], g[2], g[3]]),
            u16::from_le_bytes([g[4], g[5]]),
            u16::from_le_bytes([g[6], g[7]]),
        );
        for b in &g[8..] {
            key.push_str(&format!("{b:02X}"));
        }
        key.push_str(&format!("{:X}", self.age));
        key
    }
}
