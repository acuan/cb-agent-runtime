use std::time::Duration;
use tokio::net::TcpListener;

#[tokio::test]
async fn health_returns_service_status() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, cb_agent_runtime::app())
            .await
            .unwrap();
    });

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let response = client
        .get(format!("http://{address}/health"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "application/json");
    assert_eq!(
        response.text().await.unwrap(),
        format!(
            r#"{{"status":"ok","service":"cb-agent-runtime","version":"{}"}}"#,
            env!("CARGO_PKG_VERSION")
        )
    );
    server.abort();
}
