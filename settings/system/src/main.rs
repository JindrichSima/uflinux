mod boot;
mod nvidia;
mod operations;
mod power;
mod printing;
mod routes;
fn main() {
    let result = if std::env::args().skip(1).eq(["--setup-nvidia"]) {
        nvidia::setup()
    } else {
        operations::run()
    };
    if let Err(error) = result {
        eprintln!("uflinux-settings-system: {error}");
        std::process::exit(1);
    }
}
