//! Lists the Logitech HID++ collections the engine opens, the feature index each device uses for
//! reprogrammable controls, and every diverted button press, for 20 seconds.
//! `cargo run -p swipe-engine --example logitech`

fn main() {
    println!("Listening for 20s; press buttons Logi Options+ has taken over (such as the top button).");
    swipe_engine::logitech::diagnose(20);
}
