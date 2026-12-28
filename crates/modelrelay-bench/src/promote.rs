//! Transactional promotion of a winning benchmark candidate into `config/relay.json` +
//! `config/pins.json` via `modelrelay_ops::config_mgr`, with linked route limit checks and
//! stale managed-provider advisories.
use crate::{
    spec::RankGoal,
    spill::{CandidateStatus, CandidateSummary, classify_and_rank, recommended_candidate},
    store::RunSummary,
};
use modelrelay_core::control;
use modelrelay_ops::{
    config_mgr::{
        ConfigApplyResult, ConfigPlan, apply_config_plan, load_operator_config,
        plan_config_change_with_cancel,
    },
    provider::{
        Action as ProviderAction, IntegrationDelivery, Options as ProviderOptions,
        Target as ProviderTarget, prepare as prepare_provider,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct PromoteOptions {
    pub target_profile: String,
    pub candidate_id: Option<String>,
    pub goal: RankGoal,
    pub route_input_limit: Option<u32>,
    pub route_output_cap: Option<u32>,
    pub allow_spill_risk: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PromoteAdvisory {
    pub provider_id: String,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct PromotePlan {
    pub candidate: CandidateSummary,
    pub target_profile: String,
    pub config_plan: ConfigPlan,
    pub diff_summary: Vec<String>,
    pub advisories: Vec<PromoteAdvisory>,
}

/// Build a validated transactional `PromotePlan` without mutating any config file.
pub fn build_promote_plan(
    install_dir: &Path,
    summary: &RunSummary,
    opts: &PromoteOptions,
) -> Result<PromotePlan, String> {
    let mut cands = summary.candidates.clone();
    if cands.is_empty() {
        return Err("benchmark summary contains no candidates to promote".into());
    }
    // Recompute ranking for the requested goal so `--goal` selection is exact.
    classify_and_rank(&mut cands, &crate::spec::SpillPolicy::default(), opts.goal);

    let chosen = if let Some(cid) = &opts.candidate_id {
        cands
            .iter()
            .find(|c| c.id == *cid || c.label == *cid)
            .cloned()
            .ok_or_else(|| format!("candidate `{cid}` not found in run `{}`", summary.run_id))?
    } else {
        recommended_candidate(&cands).cloned().ok_or_else(|| {
            "no passing candidate eligible for automatic recommendation (all failed or spill_risk)"
                .to_owned()
        })?
    };

    match chosen.status {
        CandidateStatus::Failed => {
            return Err(format!(
                "refusing to promote failed candidate `{}` ({})",
                chosen.label,
                chosen.status_reasons.join("; ")
            ));
        }
        CandidateStatus::SpillRisk if !opts.allow_spill_risk => {
            return Err(format!(
                "refusing to promote spill_risk candidate `{}` ({}) — pass --allow-spill-risk to override",
                chosen.label,
                chosen.status_reasons.join("; ")
            ));
        }
        _ => {}
    }

    let loaded = load_operator_config(install_dir)?
        .ok_or_else(|| "no operator config/relay.json found to promote into".to_owned())?;
    let mut relay = loaded.relay.clone();
    let pins = loaded.pins.clone();

    let Some(prof) = relay
        .profiles
        .iter_mut()
        .find(|p| p.id == opts.target_profile)
    else {
        return Err(format!(
            "target profile `{}` not found in config/relay.json",
            opts.target_profile
        ));
    };

    let mut diff_summary = Vec::new();
    if prof.context != chosen.context {
        diff_summary.push(format!(
            "profile `{}` context: {} -> {}",
            prof.id, prof.context, chosen.context
        ));
    }
    if prof.max_parallel != chosen.max_parallel {
        diff_summary.push(format!(
            "profile `{}` max_parallel: {} -> {}",
            prof.id, prof.max_parallel, chosen.max_parallel
        ));
    }
    if prof.unified_kv_cache != chosen.unified_kv_cache {
        diff_summary.push(format!(
            "profile `{}` unified_kv_cache: {} -> {}",
            prof.id, prof.unified_kv_cache, chosen.unified_kv_cache
        ));
    }

    let new_settings_str = serde_json::to_string(&chosen.settings).map_err(|e| e.to_string())?;
    if prof.settings.get() != new_settings_str {
        diff_summary.push(format!(
            "profile `{}` settings updated from `{}`",
            prof.id, chosen.label
        ));
    }

    prof.context = chosen.context;
    prof.max_parallel = chosen.max_parallel;
    prof.unified_kv_cache = chosen.unified_kv_cache;
    prof.settings = RawValue::from_string(new_settings_str).map_err(|e| e.to_string())?;

    // Check and optionally adjust linked routes referencing this profile.
    for route in &mut relay.routes {
        if route.profile != opts.target_profile {
            continue;
        }
        if let Some(new_cap) = opts.route_output_cap
            && route.output_cap != new_cap
        {
            diff_summary.push(format!(
                "route `{}` output_cap: {} -> {}",
                route.id, route.output_cap, new_cap
            ));
            route.output_cap = new_cap;
        }
        if let Some(new_in) = opts.route_input_limit
            && route.input_limit != Some(new_in)
        {
            diff_summary.push(format!(
                "route `{}` input_limit: {:?} -> Some({new_in})",
                route.id, route.input_limit
            ));
            route.input_limit = Some(new_in);
        }
        if route.output_cap >= chosen.context {
            return Err(format!(
                "linked route `{}` output_cap ({}) must be < new context ({})",
                route.id, route.output_cap, chosen.context
            ));
        }
        if let Some(in_lim) = route.input_limit
            && in_lim.saturating_add(route.output_cap) > chosen.context
        {
            return Err(format!(
                "linked route `{}` input_limit ({in_lim}) + output_cap ({}) exceeds new context ({}) — pass --input-limit / --output-cap",
                route.id, route.output_cap, chosen.context
            ));
        }
    }

    let plugins_dir = install_dir.join("plugins");
    let config_plan = plan_config_change_with_cancel(
        install_dir,
        &plugins_dir,
        &relay,
        pins.allow_remote_backend,
        pins.cancel_mode,
        pins.desktop,
        true,
    )?;

    let mut advisories = Vec::new();
    if !config_plan.is_noop && check_managed_opencode_exists(install_dir) {
        advisories.push(PromoteAdvisory {
            provider_id: "opencode".into(),
            message: "Managed OpenCode provider config detected — run `modelrelay provider update opencode --target provider` after applying to sync updated route context/limits.".into(),
        });
    }

    Ok(PromotePlan {
        candidate: chosen,
        target_profile: opts.target_profile.clone(),
        config_plan,
        diff_summary,
        advisories,
    })
}

/// Apply a previously previewed `PromotePlan`, failing closed if the relay daemon is running.
pub fn apply_promote_plan(
    install_dir: &Path,
    plan: &PromotePlan,
) -> Result<ConfigApplyResult, String> {
    let running = !control::runs().unwrap_or_default().is_empty();
    apply_config_plan(install_dir, &plan.config_plan, running)
}

fn check_managed_opencode_exists(install_dir: &Path) -> bool {
    let plugins_dir = install_dir.join("plugins");
    let opts = ProviderOptions {
        plugin: "opencode".into(),
        target: ProviderTarget::Provider,
        config: None,
        relay_url: "http://127.0.0.1:1236/v1".into(),
        mcp_role: None,
        plugins_dir: Some(plugins_dir),
        installation_dir: Some(install_dir.to_path_buf()),
        modelrelay_exe: None,
    };
    prepare_provider(ProviderAction::Status, &opts).is_ok_and(|prep| {
        matches!(
            prep.preview.delivery,
            IntegrationDelivery::ManagedFile { owned: true, .. }
        )
    })
}
