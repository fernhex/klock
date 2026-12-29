use crate::config::{
    self,
    models::{AppConfig, BoardConfig, BoardPlatform, ClockConfig, ClockPlatform, ProjectConfig},
};
use crate::error::{KlockError, Result};

#[derive(Debug, Clone)]
pub struct BoardDraft {
    pub platform: BoardPlatform,
    pub base_url: String,
    pub email: String,
    pub team_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ClockDraft {
    pub platform: ClockPlatform,
    pub base_url: String,
    pub email: String,
    pub workspace_id: Option<String>,
}

fn board_platform_slug(p: &BoardPlatform) -> &'static str {
    match p {
        BoardPlatform::Jira => "jira",
        BoardPlatform::ClickUp => "clickup",
    }
}

fn clock_platform_slug(p: &ClockPlatform) -> &'static str {
    match p {
        ClockPlatform::Jira => "jira",
        ClockPlatform::Clockify => "clockify",
    }
}

pub fn duplicate_board_exists(cfg: &AppConfig, draft: &BoardDraft) -> bool {
    cfg.boards.iter().any(|b| {
        b.platform == draft.platform && b.base_url == draft.base_url && b.email == draft.email
    })
}

pub fn duplicate_clock_exists(cfg: &AppConfig, draft: &ClockDraft) -> bool {
    cfg.clocks.iter().any(|c| {
        c.platform == draft.platform && c.base_url == draft.base_url && c.email == draft.email
    })
}

pub fn login_board(cfg: &mut AppConfig, draft: BoardDraft, secret: &str) -> Result<String> {
    let id = cfg.new_integration_id(board_platform_slug(&draft.platform));
    config::store_credential(&format!("klock-{id}"), &draft.email, secret)?;
    cfg.boards.push(BoardConfig {
        id: id.clone(),
        platform: draft.platform,
        base_url: draft.base_url,
        email: draft.email,
        team_id: draft.team_id,
    });
    config::save_config(cfg)?;
    Ok(id)
}

pub fn login_clock(cfg: &mut AppConfig, draft: ClockDraft, secret: &str) -> Result<String> {
    let id = cfg.new_integration_id(clock_platform_slug(&draft.platform));
    config::store_credential(&format!("klock-{id}"), &draft.email, secret)?;
    cfg.clocks.push(ClockConfig {
        id: id.clone(),
        platform: draft.platform,
        base_url: draft.base_url,
        email: draft.email,
        workspace_id: draft.workspace_id,
    });
    config::save_config(cfg)?;
    Ok(id)
}

/// Logs out and returns the codes of the projects that were linked to the board.
pub fn logout_board(cfg: &mut AppConfig, id: &str) -> Result<Vec<String>> {
    let email = cfg
        .boards
        .iter()
        .find(|b| b.id == id)
        .map(|b| b.email.clone())
        .ok_or_else(|| KlockError::NotFound(format!("Board '{id}' not found")))?;
    let unlinked = drop_board(cfg, id);
    finish_logout(cfg, id, &email)?;
    Ok(unlinked)
}

/// Logs out and returns the codes of the projects that were linked to the clock.
pub fn logout_clock(cfg: &mut AppConfig, id: &str) -> Result<Vec<String>> {
    let email = cfg
        .clocks
        .iter()
        .find(|c| c.id == id)
        .map(|c| c.email.clone())
        .ok_or_else(|| KlockError::NotFound(format!("Clock '{id}' not found")))?;
    let unlinked = drop_clock(cfg, id);
    finish_logout(cfg, id, &email)?;
    Ok(unlinked)
}

/// Saves the config, then deletes the token unless another integration still uses it.
fn finish_logout(cfg: &AppConfig, id: &str, email: &str) -> Result<()> {
    config::save_config(cfg)?;
    if !credential_in_use(cfg, id, email) {
        let _ = config::delete_credential(&format!("klock-{id}"), email);
    }
    Ok(())
}

/// Older versions could give a board and a clock the same ID, and so one keyring entry.
fn credential_in_use(cfg: &AppConfig, id: &str, email: &str) -> bool {
    cfg.boards.iter().any(|b| b.id == id && b.email == email)
        || cfg.clocks.iter().any(|c| c.id == id && c.email == email)
}

fn drop_board(cfg: &mut AppConfig, id: &str) -> Vec<String> {
    cfg.reserve_integration_ids();
    cfg.boards.retain(|b| b.id != id);
    unlink_everywhere(cfg, id, |p| &mut p.board_ids)
}

fn drop_clock(cfg: &mut AppConfig, id: &str) -> Vec<String> {
    cfg.reserve_integration_ids();
    cfg.clocks.retain(|c| c.id != id);
    unlink_everywhere(cfg, id, |p| &mut p.clock_ids)
}

fn unlink_everywhere(
    cfg: &mut AppConfig,
    id: &str,
    links: fn(&mut ProjectConfig) -> &mut Vec<String>,
) -> Vec<String> {
    let mut unlinked = Vec::new();
    for project in &mut cfg.projects {
        let ids = links(project);
        let before = ids.len();
        ids.retain(|i| i != id);
        if ids.len() != before {
            unlinked.push(project.code.clone());
        }
    }
    unlinked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(id: &str) -> BoardConfig {
        BoardConfig {
            id: id.into(),
            platform: BoardPlatform::Jira,
            base_url: "https://example.invalid".into(),
            email: "me@example.invalid".into(),
            team_id: None,
        }
    }

    fn clock(id: &str) -> ClockConfig {
        ClockConfig {
            id: id.into(),
            platform: ClockPlatform::Clockify,
            base_url: "https://example.invalid".into(),
            email: "me@example.invalid".into(),
            workspace_id: None,
        }
    }

    fn cfg() -> AppConfig {
        AppConfig {
            boards: vec![board("jira-1")],
            clocks: vec![clock("jira-1"), clock("clockify-2")],
            projects: vec![ProjectConfig {
                code: "JP".into(),
                board_ids: vec!["jira-1".into()],
                clock_ids: vec!["jira-1".into(), "clockify-2".into()],
                platform_project_id: String::new(),
                platform_project_name: String::new(),
            }],
            ..Default::default()
        }
    }

    #[test]
    fn new_ids_never_repeat_an_id_in_use() {
        let mut cfg = cfg();
        drop_clock(&mut cfg, "jira-1");
        // The old scheme (list length + 1) gave clockify-2 again here.
        assert_eq!(cfg.new_integration_id("clockify"), "clockify-3");
        assert_eq!(cfg.new_integration_id("jira"), "jira-4");
    }

    #[test]
    fn the_id_of_a_removed_clock_is_not_reused() {
        let mut cfg = cfg();
        drop_clock(&mut cfg, "clockify-2");
        assert_eq!(cfg.new_integration_id("clockify"), "clockify-3");
    }

    #[test]
    fn first_board_and_first_clock_get_different_ids() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.new_integration_id("jira"), "jira-1");
        assert_eq!(cfg.new_integration_id("jira"), "jira-2");
    }

    #[test]
    fn dropping_a_clock_unlinks_it_but_not_a_board_with_the_same_id() {
        let mut cfg = cfg();
        assert_eq!(drop_clock(&mut cfg, "jira-1"), vec!["JP".to_string()]);
        assert_eq!(cfg.projects[0].clock_ids, vec!["clockify-2".to_string()]);
        assert_eq!(cfg.projects[0].board_ids, vec!["jira-1".to_string()]);
    }

    #[test]
    fn a_shared_token_is_kept_until_its_last_user_logs_out() {
        let mut cfg = cfg();
        drop_clock(&mut cfg, "jira-1");
        assert!(credential_in_use(&cfg, "jira-1", "me@example.invalid"));
        drop_board(&mut cfg, "jira-1");
        assert!(!credential_in_use(&cfg, "jira-1", "me@example.invalid"));
    }
}
