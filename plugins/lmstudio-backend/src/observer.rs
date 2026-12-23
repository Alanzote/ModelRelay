//! Read-only observation adapter (`lmstudio-observer`).
//! Lifecycle mutation code is not linked; uses `modelrelay-plugin-sdk`'s typed `ObserverPlugin`.
mod native {
    pub(crate) mod observation;
    pub(crate) mod wire;
}
mod profile;
use modelrelay_plugin_sdk::backend::{
    EndpointParams, ObservationReply, ObserverPlugin, Residency, serve_observer,
};
use profile::Profile;

#[derive(Default)]
struct LmStudioObserver {
    profiles: Vec<Profile>,
}

impl ObserverPlugin for LmStudioObserver {
    fn id(&self) -> &'static str {
        "lmstudio-observer"
    }

    fn validate(&mut self, raw_params: &str) -> bool {
        let Some(p) = Profile::parse(raw_params) else {
            return false;
        };
        self.profiles.push(p);
        true
    }

    fn inspect(&mut self, params: EndpointParams) -> Option<ObservationReply> {
        let observed = native::observation::inspect(params.endpoint).ok()?;
        let mut matches = Vec::new();
        let state = if let Some(model) = observed.model {
            if observed.load.is_empty() || observed.prediction.is_empty() {
                return None;
            }
            for (index, p) in self.profiles.iter().enumerate() {
                if p.model == model
                    && p.load == observed.load
                    && p.prediction == observed.prediction
                {
                    matches.push(index);
                }
            }
            Residency::Resident
        } else {
            Residency::Empty
        };
        Some(ObservationReply {
            endpoint: params.endpoint,
            state,
            load_fields: observed.load.len(),
            prediction_fields: observed.prediction.len(),
            matches,
        })
    }
}

fn main() {
    let mut observer = LmStudioObserver::default();
    if serve_observer(&mut observer).is_err() {
        std::process::exit(1);
    }
}
