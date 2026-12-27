//! Shared transactional project settings operations consumed identically by `modelrelay-cli`
//! and `modelrelay-ui` (zero UI/CLI framework dependencies).
use crate::OpsResult;
pub use modelrelay_mcp::project_settings::{
    LoadedProjectSettings, PROJECT_SETTINGS_SCHEMA, ProjectSettings, ProjectSettingsApplied,
    ProjectSettingsPlan, REPO_SETTINGS_DIR, REPO_SETTINGS_REL_PATH, ScopeSettings, SettingsDiff,
    SettingsScope, WorkspaceRule, is_modelrelay_metadata_path, normalize_and_validate,
    serialize_canonical, workspaces_for_role,
};
use std::path::{Path, PathBuf};

fn resolve_install_dir(install_dir: Option<&Path>) -> Option<PathBuf> {
    install_dir.map(Path::to_path_buf).or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
    })
}

pub fn load(project: &Path, install_dir: Option<&Path>) -> OpsResult<LoadedProjectSettings> {
    let dir = resolve_install_dir(install_dir);
    modelrelay_mcp::project_settings::load_effective(project, dir.as_deref())
}

pub fn plan(
    project: &Path,
    install_dir: Option<&Path>,
    scope: SettingsScope,
    proposed: ProjectSettings,
) -> OpsResult<ProjectSettingsPlan> {
    let dir = resolve_install_dir(install_dir);
    modelrelay_mcp::project_settings::plan_update(project, dir.as_deref(), scope, proposed)
}

pub fn apply(
    project: &Path,
    install_dir: Option<&Path>,
    scope: SettingsScope,
    proposed: ProjectSettings,
    expected_proposal_hash: &str,
) -> OpsResult<ProjectSettingsApplied> {
    let dir = resolve_install_dir(install_dir);
    modelrelay_mcp::project_settings::apply_update(
        project,
        dir.as_deref(),
        scope,
        proposed,
        expected_proposal_hash,
    )
}
