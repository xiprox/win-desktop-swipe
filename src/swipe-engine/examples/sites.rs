//! Prints the patch sites found in a twinui.pcshell.dll, using the cached symbols.
//! `cargo run -p swipe-engine --example sites -- [path\to\twinui.pcshell.dll]`

use std::collections::HashMap;

use swipe_engine::patcher::{pe::Pe, sites};

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| r"C:\Windows\System32\twinui.pcshell.dll".into());
    let data = std::fs::read(&path).expect("the DLL should be readable");
    let pe = Pe::parse(&data).expect("the DLL should parse");
    let cv = pe.codeview().expect("the DLL should name its PDB");
    let cache = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap())
        .join(swipe_engine::APP_NAME)
        .join("symbols.json");
    let cache: HashMap<String, HashMap<String, Option<u32>>> =
        serde_json::from_str(&std::fs::read_to_string(cache).expect("run the engine once first"))
            .unwrap();
    let names = &cache[&format!("{}/{}", cv.pdb_name, cv.key())];
    let symbols: HashMap<String, u32> = names
        .iter()
        .filter_map(|(k, v)| v.map(|r| (k.clone(), r)))
        .collect();
    let s = sites::find(&pe, &symbols);
    let show = |name: &str, p: &Result<sites::Patch, String>| match p {
        Ok(p) => println!(
            "{name:14} {:#09x}  {:02X?} -> {:02X?}",
            p.rva, p.original, p.patched
        ),
        Err(e) => println!("{name:14} off: {e}"),
    };
    show("full size", &s.full_size);
    show("no speed cap", &s.no_speed_cap);
    show("wallpapers", &s.wallpapers);
    show("click to do", &s.click_to_do);
    match &s.gain {
        Ok(g) => println!("{:14} {:#09x}  prologue {:02X?}", "gain", g.rva, g.prologue),
        Err(e) => println!("gain           off: {e}"),
    }
}
