//! Public symbols for one build of twinui.pcshell.dll, from Microsoft's symbol server.
//! The PDB is about 30MB, so it's downloaded once per build: the RVAs of the names in
//! `sites::SYMBOLS` go into `%LOCALAPPDATA%\Windows Desktop Swipe\symbols.json`, keyed by the PDB's name,
//! GUID, and age, and the PDB is deleted.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use pdb::FallibleIterator;

use super::pe::CodeView;
use super::sites::SYMBOLS;

const SERVER: &str = "msdl.microsoft.com";

fn data_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(crate::APP_NAME))
}

/// Each build's names, with `null` for a name its PDB doesn't have, so a missing name isn't
/// downloaded again.
type Cache = BTreeMap<String, BTreeMap<String, Option<u32>>>;

fn read_cache(path: &Path) -> Cache {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// The RVAs of `SYMBOLS` for the DLL `cv` describes. `progress` hears when a download starts.
pub fn resolve(cv: &CodeView, progress: &dyn Fn(&str)) -> Result<HashMap<String, u32>, String> {
    let dir = data_dir().ok_or("LOCALAPPDATA isn't set")?;
    let cache_path = dir.join("symbols.json");
    let id = format!("{}/{}", cv.pdb_name, cv.key());
    let mut cache = read_cache(&cache_path);
    let complete = |names: &BTreeMap<String, Option<u32>>| {
        SYMBOLS.iter().all(|s| names.contains_key(*s))
    };
    if let Some(names) = cache.get(&id)
        && complete(names)
    {
        return Ok(found(names));
    }
    // A cache under one of the app's old names saves downloading the same PDB again.
    let old = crate::OLD_APP_NAMES.iter().find_map(|name| {
        let path = dir.parent()?.join(name).join("symbols.json");
        read_cache(&path).remove(&id).filter(complete)
    });
    if let Some(names) = old {
        let resolved = found(&names);
        cache.insert(id, names);
        if std::fs::create_dir_all(&dir).is_ok()
            && let Ok(text) = serde_json::to_string_pretty(&cache)
        {
            let _ = std::fs::write(&cache_path, text);
        }
        return Ok(resolved);
    }

    progress("Downloading Explorer's symbols (once per Windows update)…");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let pdb_path = dir.join(format!("{}-{}", cv.key(), cv.pdb_name));
    let url_path = format!(
        "/download/symbols/{}/{}/{}",
        cv.pdb_name,
        cv.key(),
        cv.pdb_name
    );
    download(&url_path, &pdb_path).map_err(|e| format!("couldn't download symbols: {e}"))?;
    let names = read_publics(&pdb_path);
    let _ = std::fs::remove_file(&pdb_path);
    let names = names?;

    let resolved = found(&names);
    cache.insert(id, names);
    if let Ok(text) = serde_json::to_string_pretty(&cache) {
        let _ = std::fs::write(&cache_path, text);
    }
    Ok(resolved)
}

fn found(names: &BTreeMap<String, Option<u32>>) -> HashMap<String, u32> {
    names
        .iter()
        .filter_map(|(k, v)| v.map(|rva| (k.clone(), rva)))
        .collect()
}

fn read_publics(path: &Path) -> Result<BTreeMap<String, Option<u32>>, String> {
    let bad = |e: pdb::Error| format!("couldn't read symbols: {e}");
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut pdb = pdb::PDB::open(file).map_err(bad)?;
    let table = pdb.global_symbols().map_err(bad)?;
    let map = pdb.address_map().map_err(bad)?;
    let mut names: BTreeMap<String, Option<u32>> =
        SYMBOLS.iter().map(|s| (s.to_string(), None)).collect();
    let mut symbols = table.iter();
    while let Some(symbol) = symbols.next().map_err(bad)? {
        if let Ok(pdb::SymbolData::Public(public)) = symbol.parse() {
            let name = public.name.to_string();
            if let Some(slot) = names.get_mut(name.as_ref()) {
                *slot = public.offset.to_rva(&map).map(|r| r.0);
            }
        }
    }
    Ok(names)
}

/// Downloads `https://msdl.microsoft.com<path>` to `to` with WinHTTP, which follows the server's
/// redirect to its storage host.
#[cfg(windows)]
fn download(path: &str, to: &Path) -> Result<(), String> {
    use windows::Win32::Networking::WinHttp::*;
    use windows::core::{HSTRING, PCWSTR};

    struct Handle(*mut core::ffi::c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }
    let check = |h: *mut core::ffi::c_void, what: &str| {
        if h.is_null() {
            Err(format!("{what} failed: {}", windows::core::Error::from_thread()))
        } else {
            Ok(Handle(h))
        }
    };

    let part = to.with_extension("part");
    unsafe {
        let session = check(
            WinHttpOpen(
                &HSTRING::from("WinDesktopSwipe/1.0"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ),
            "WinHttpOpen",
        )?;
        let connect = check(
            WinHttpConnect(session.0, &HSTRING::from(SERVER), 443, 0),
            "WinHttpConnect",
        )?;
        let request = check(
            WinHttpOpenRequest(
                connect.0,
                &HSTRING::from("GET"),
                &HSTRING::from(path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ),
            "WinHttpOpenRequest",
        )?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(|e| e.to_string())?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|e| e.to_string())?;
        let mut status: u32 = 0;
        let mut size = 4u32;
        let mut index = 0u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut _),
            &mut size,
            &mut index,
        )
        .map_err(|e| e.to_string())?;
        if status != 200 {
            return Err(format!("the symbol server answered {status}"));
        }
        let mut file = File::create(&part).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let mut read = 0u32;
            WinHttpReadData(
                request.0,
                buf.as_mut_ptr() as *mut _,
                buf.len() as u32,
                &mut read,
            )
            .map_err(|e| e.to_string())?;
            if read == 0 {
                break;
            }
            file.write_all(&buf[..read as usize])
                .map_err(|e| e.to_string())?;
        }
    }
    std::fs::rename(&part, to).map_err(|e| e.to_string())
}

#[cfg(not(windows))]
fn download(_: &str, _: &Path) -> Result<(), String> {
    Err("only on Windows".into())
}
