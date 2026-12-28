//! Primary supervised LM Studio lifecycle backend plugin (`lmstudio-backend`).
//! No simulation or read-only observation methods are linked into this binary.
mod framing;
mod profile;
use profile::Profile;
mod native {
    #[path = "live_adapter.rs"]
    mod adapter;
    pub(crate) mod lifecycle;
    #[cfg(test)]
    mod peer;
    pub(crate) mod raw_engine;
    pub(crate) mod wire;
}
fn main() {
    if native::lifecycle::bridge::serve().is_err() {
        std::process::exit(1)
    }
}
