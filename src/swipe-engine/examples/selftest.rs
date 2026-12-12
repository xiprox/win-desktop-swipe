//! Runs the engine without a window and fakes clicks and flings with the saved trigger.
//! `cargo run -p swipe-engine --example selftest`

use swipe_engine::settings::Settings;
use swipe_engine::{Engine, Event};

fn main() {
    let engine = Engine::start(Settings::load(), |event| match event {
        Event::Status(s) => println!("status: {s:?}"),
        other => println!("event: {other:?}"),
    });
    if std::env::args().any(|a| a == "--keep") {
        engine.keep_patches_on_quit();
    }
    let ok = swipe_engine::selftest::run(&engine, &|line| println!("{line}"));
    println!("{}", if ok { "PASS" } else { "FAIL" });
    drop(engine);
    std::process::exit(if ok { 0 } else { 1 });
}
