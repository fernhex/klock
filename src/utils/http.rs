use std::time::Duration;

use reqwest::Client;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// For a whole request, including reading the response.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The client for every board and clock. reqwest has no timeout of its own, so a stalled
/// connection would otherwise hang a push for good.
pub fn client() -> Client {
    client_with(REQUEST_TIMEOUT)
}

fn client_with(timeout: Duration) -> Client {
    Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(timeout)
        .build()
        .expect("TLS backend starts")
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{matchers::any, Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn a_stalled_server_times_out() {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
            .mount(&server)
            .await;
        let err = client_with(Duration::from_millis(50))
            .get(server.uri())
            .send()
            .await
            .unwrap_err();
        assert!(err.is_timeout());
    }
}
