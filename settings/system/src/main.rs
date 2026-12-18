mod boot;
mod monitor;
mod nvidia;
mod operations;
mod power;
mod printing;
mod routes;
fn main() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let result = match arguments.as_slice() {
        [argument, input] if argument == "--monitor-worker" => monitor::worker(input),
        [argument] if argument == "--setup-nvidia" => nvidia::setup(),
        [argument] if argument == "--prepare-nvidia-initramfs" => {
            nvidia::prepare_installer_initramfs()
        }
        [argument] if argument == "--migrate-nvidia-unlock" => nvidia::migrate_gpu_unlock(),
        _ => operations::run(),
    };
    if let Err(error) = result {
        eprintln!("uflinux-settings-system: {error}");
        std::process::exit(1);
    }
}
