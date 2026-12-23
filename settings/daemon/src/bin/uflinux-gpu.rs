//! Optional interface for the independently packaged Files and Store clients.
use settings_core::graphics;
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, id, path] if cmd == "entry" => {
            if let Some(key) = graphics::entry(std::path::Path::new(path), id) {
                print!("{}", key.to_data());
            }
        }
        [cmd, scope, app] if cmd == "flatpak" => {
            if let Some(choice) = graphics::load().get(&format!("flatpak:{scope}:{app}")) {
                for var in graphics::environment(&graphics::devices(), choice) {
                    println!("--env={var}");
                }
            }
        }
        _ => std::process::exit(2),
    }
}
