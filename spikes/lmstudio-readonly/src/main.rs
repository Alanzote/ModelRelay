fn main() {
    match modelrelay_lmstudio_readonly_protocol_spike::transport::probe() {
        Ok(snapshot) => {
            let result = std::fs::create_dir_all("local/protocol-spike").and_then(|()| {
                std::fs::write(
                    "local/protocol-spike/rust-readonly.json",
                    snapshot.to_string(),
                )
            });
            if result.is_err() {
                eprintln!("Local evidence write failed");
                std::process::exit(1);
            }
            println!("Rust read-only snapshot saved locally");
        }
        Err(_) => {
            eprintln!("Rust read-only probe failed; details suppressed");
            std::process::exit(1);
        }
    }
}
