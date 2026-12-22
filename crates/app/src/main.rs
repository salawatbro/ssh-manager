fn main() {
    if let Err(e) = zish_app::run() {
        eprintln!("zish: {e:#}");
        std::process::exit(1);
    }
}
