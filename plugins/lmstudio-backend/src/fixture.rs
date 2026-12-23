//! Offline test stub (`lmstudio-fixture`). The native socket always belongs to the embedded peer.
mod framing;
#[path = "../../../tests/fixtures/http_request.rs"]
mod http_request;
mod profile;
use profile::Profile;
mod native {
    #[cfg(not(test))]
    #[path = "fixture_adapter.rs"]
    mod adapter;
    pub(crate) mod lifecycle;
    mod peer;
    pub(crate) mod wire;
}

#[cfg(not(test))]
fn main() {
    if native::lifecycle::bridge::serve().is_err() {
        std::process::exit(1)
    }
}
