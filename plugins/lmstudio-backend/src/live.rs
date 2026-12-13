//! Explicitly built operator qualification. No simulation or observation methods.
mod framing;
mod profile;
use profile::Profile;
mod native {
    #[cfg(not(test))]
    #[path = "live_adapter.rs"]
    mod adapter;
    pub(crate) mod lifecycle;
    #[cfg(test)]
    mod peer;
    pub(crate) mod wire;
}
#[cfg(not(test))]
fn main() {
    if native::lifecycle::bridge::serve().is_err() {
        std::process::exit(1)
    }
}
