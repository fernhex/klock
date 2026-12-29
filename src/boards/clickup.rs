use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;

use super::{Board, RemoteProject, RemoteTask};
use crate::error::{KlockError, Result};
use crate::utils::http;

const DEFAULT_API: &str = "https://api.clickup.com/api/v2";

/// Tasks in a full page of the task search.
const PAGE_SIZE: usize = 100;
/// Stops the paging if ClickUp never says which page is the last one.
const MAX_PAGES: u32 = 50;

pub struct ClickUpBoard {
    base_url: String,
    api_token: String,
    team_id: String,
    client: Client,
}

impl ClickUpBoard {
    pub fn new(api_token: String, team_id: String) -> Self {
        Self::with_base_url(DEFAULT_API.to_string(), api_token, team_id)
    }

    /// `base_url` has no trailing slash, e.g. `https://api.clickup.com/api/v2`.
    pub fn with_base_url(base_url: String, api_token: String, team_id: String) -> Self {
        Self {
            base_url,
            api_token,
            team_id,
            client: http::client(),
        }
    }
}

#[derive(Deserialize)]
struct SpacesResponse {
    spaces: Vec<ClickUpSpace>,
}

#[derive(Deserialize)]
struct ClickUpSpace {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct TasksResponse {
    tasks: Vec<ClickUpTask>,
    #[serde(default)]
    last_page: Option<bool>,
}

#[derive(Deserialize)]
struct ClickUpTask {
    id: String,
    name: String,
    status: ClickUpStatus,
    assignees: Vec<ClickUpAssignee>,
}

#[derive(Deserialize)]
struct ClickUpStatus {
    status: String,
    /// "open", "custom", "done" or "closed".
    #[serde(rename = "type", default)]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct ClickUpAssignee {
    id: u64,
}

#[derive(Deserialize)]
struct UserResponse {
    user: ClickUpUser,
}

#[derive(Deserialize)]
struct ClickUpUser {
    id: u64,
}

impl ClickUpBoard {
    async fn current_user_id(&self) -> Result<u64> {
        let resp = self
            .client
            .get(format!("{}/user", self.base_url))
            .header("Authorization", &self.api_token)
            .send()
            .await
            .map_err(|e| KlockError::NetworkError(e.to_string()))?;

        if !resp.status().is_success() {
            return Err(KlockError::PlatformError(format!(
                "ClickUp returned {}: {}",
                resp.status(),
                resp.text().await.unwrap_or_default()
            )));
        }

        let result: UserResponse = resp
            .json()
            .await
            .map_err(|e| KlockError::NetworkError(e.to_string()))?;
        Ok(result.user.id)
    }
}

/// Query for the team task search: my open tasks in the project's space.
fn task_query(space_id: &str, query: &str, my_id: u64) -> Vec<(&'static str, String)> {
    let mut q = vec![
        ("assignees[]", my_id.to_string()),
        ("include_closed", "false".to_string()),
    ];
    if !space_id.is_empty() {
        q.push(("space_ids[]", space_id.to_string()));
    }
    let query = query.trim();
    if !query.is_empty() {
        q.push(("query", query.to_string()));
    }
    q
}

/// A task belongs in the picker if it is assigned to me and its status is not done or closed.
fn is_my_open_task(task: &ClickUpTask, my_id: u64) -> bool {
    let done = matches!(task.status.kind.as_deref(), Some("done") | Some("closed"));
    !done && task.assignees.iter().any(|a| a.id == my_id)
}

#[async_trait]
impl Board for ClickUpBoard {
    async fn search_projects(&self, query: &str) -> Result<Vec<RemoteProject>> {
        let url = format!("{}/team/{}/space", self.base_url, self.team_id);
        let resp = self
            .client
            .get(&url)
            .header("Authorization", &self.api_token)
            .send()
            .await
            .map_err(|e| KlockError::NetworkError(e.to_string()))?;

        if !resp.status().is_success() {
            return Err(KlockError::PlatformError(format!(
                "ClickUp returned {}: {}",
                resp.status(),
                resp.text().await.unwrap_or_default()
            )));
        }

        let result: SpacesResponse = resp
            .json()
            .await
            .map_err(|e| KlockError::NetworkError(e.to_string()))?;

        let q = query.to_lowercase();
        Ok(result
            .spaces
            .into_iter()
            .filter(|s| q.is_empty() || s.name.to_lowercase().contains(&q))
            .map(|s| RemoteProject {
                id: s.id.clone(),
                key: s.id,
                name: s.name,
            })
            .collect())
    }

    async fn search_tasks(&self, project_id: &str, query: &str) -> Result<Vec<RemoteTask>> {
        let my_id = self.current_user_id().await?;
        let url = format!("{}/team/{}/task", self.base_url, self.team_id);
        let query = task_query(project_id, query, my_id);
        let mut tasks = Vec::new();
        for page in 0..MAX_PAGES {
            let resp = self
                .client
                .get(&url)
                .query(&query)
                .query(&[("page", page)])
                .header("Authorization", &self.api_token)
                .send()
                .await
                .map_err(|e| KlockError::NetworkError(e.to_string()))?;

            if !resp.status().is_success() {
                return Err(KlockError::PlatformError(format!(
                    "ClickUp returned {}: {}",
                    resp.status(),
                    resp.text().await.unwrap_or_default()
                )));
            }

            let result: TasksResponse = resp
                .json()
                .await
                .map_err(|e| KlockError::NetworkError(e.to_string()))?;
            let got = result.tasks.len();
            tasks.extend(result.tasks);
            if got == 0 || result.last_page.unwrap_or(got < PAGE_SIZE) {
                break;
            }
        }

        Ok(tasks
            .into_iter()
            .filter(|t| is_my_open_task(t, my_id))
            .map(|t| RemoteTask {
                id: t.id.clone(),
                key: t.id,
                title: t.name,
                status: t.status.status,
            })
            .collect())
    }
}

/// HTTP tests against a local mock server (no real ClickUp).
#[cfg(test)]
mod http_tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn board(server: &MockServer) -> ClickUpBoard {
        ClickUpBoard::with_base_url(server.uri(), "token".into(), "42".into())
    }

    async fn server_with_user() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/user"))
            .and(header("Authorization", "token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "user": { "id": 7 } })))
            .mount(&server)
            .await;
        server
    }

    fn task(id: &str, assignee: u64) -> serde_json::Value {
        json!({
            "id": id,
            "name": format!("Task {id}"),
            "status": { "status": "to do", "type": "open" },
            "assignees": [{ "id": assignee }]
        })
    }

    async fn mock_page(server: &MockServer, page: &str, body: serde_json::Value) {
        Mock::given(method("GET"))
            .and(path("/team/42/task"))
            .and(header("Authorization", "token"))
            .and(query_param("space_ids[]", "901"))
            .and(query_param("assignees[]", "7"))
            .and(query_param("page", page))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .expect(1)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn task_search_reads_every_page() {
        let server = server_with_user().await;
        mock_page(
            &server,
            "0",
            json!({ "tasks": [task("a", 7), task("x", 3)], "last_page": false }),
        )
        .await;
        mock_page(
            &server,
            "1",
            json!({ "tasks": [task("b", 7)], "last_page": true }),
        )
        .await;

        let found = board(&server).search_tasks("901", "").await.unwrap();
        let ids: Vec<&str> = found.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b"]);
    }

    #[tokio::test]
    async fn short_page_without_last_page_ends_the_search() {
        let server = server_with_user().await;
        mock_page(&server, "0", json!({ "tasks": [task("a", 7)] })).await;
        assert_eq!(
            board(&server).search_tasks("901", "").await.unwrap().len(),
            1
        );
    }

    #[tokio::test]
    async fn project_search_filters_spaces_by_name() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/team/42/space"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "spaces": [{ "id": "1", "name": "Web App" }, { "id": "2", "name": "Ops" }]
            })))
            .mount(&server)
            .await;
        let found = board(&server).search_projects("web").await.unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "1");
    }

    #[tokio::test]
    async fn errors_carry_the_status_and_body() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/user"))
            .respond_with(ResponseTemplate::new(401).set_body_string("Token invalid"))
            .mount(&server)
            .await;
        let err = board(&server)
            .search_tasks("901", "")
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("401") && err.contains("Token invalid"),
            "{err}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(json: &str) -> ClickUpTask {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn keeps_my_task_in_an_open_or_custom_status() {
        let open = task(
            r#"{"id":"a","name":"A","status":{"status":"to do","type":"open"},
                "assignees":[{"id":7,"username":"me"}]}"#,
        );
        let custom = task(
            r#"{"id":"b","name":"B","status":{"status":"in review","type":"custom"},
                "assignees":[{"id":3,"username":"x"},{"id":7,"username":"me"}]}"#,
        );
        assert!(is_my_open_task(&open, 7));
        assert!(is_my_open_task(&custom, 7));
    }

    #[test]
    fn drops_done_and_closed_tasks() {
        let done = task(
            r#"{"id":"a","name":"A","status":{"status":"complete","type":"done"},
                "assignees":[{"id":7,"username":"me"}]}"#,
        );
        let closed = task(
            r#"{"id":"b","name":"B","status":{"status":"closed","type":"closed"},
                "assignees":[{"id":7,"username":"me"}]}"#,
        );
        assert!(!is_my_open_task(&done, 7));
        assert!(!is_my_open_task(&closed, 7));
    }

    #[test]
    fn drops_tasks_not_assigned_to_me() {
        let other = task(
            r#"{"id":"a","name":"A","status":{"status":"to do","type":"open"},
                "assignees":[{"id":3,"username":"x"}]}"#,
        );
        let unassigned = task(
            r#"{"id":"b","name":"B","status":{"status":"to do","type":"open"},"assignees":[]}"#,
        );
        assert!(!is_my_open_task(&other, 7));
        assert!(!is_my_open_task(&unassigned, 7));
    }

    #[test]
    fn query_limits_to_my_open_tasks_in_the_space() {
        assert_eq!(
            task_query("901", " login ", 7),
            vec![
                ("assignees[]", "7".to_string()),
                ("include_closed", "false".to_string()),
                ("space_ids[]", "901".to_string()),
                ("query", "login".to_string()),
            ]
        );
    }

    #[test]
    fn query_skips_blank_space_and_search_text() {
        assert_eq!(
            task_query("", "  ", 7),
            vec![
                ("assignees[]", "7".to_string()),
                ("include_closed", "false".to_string()),
            ]
        );
    }

    #[test]
    fn status_without_a_type_counts_as_open() {
        let t = task(
            r#"{"id":"a","name":"A","status":{"status":"to do"},
                "assignees":[{"id":7,"username":"me"}]}"#,
        );
        assert!(is_my_open_task(&t, 7));
    }
}
