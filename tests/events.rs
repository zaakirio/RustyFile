mod helpers;

use std::time::Duration;

use futures_util::StreamExt;
use helpers::TestApp;

/// The watcher debounces events (500ms) and platform notification latency
/// varies, so allow plenty of time for the event to arrive.
const EVENT_TIMEOUT: Duration = Duration::from_secs(15);

#[tokio::test]
async fn events_rejects_unauthenticated() {
    let app = TestApp::spawn().await;

    let resp = app
        .client
        .get(app.url("/api/events"))
        .send()
        .await
        .expect("Request failed");

    assert_eq!(resp.status(), 401);
}

#[tokio::test]
async fn events_streams_dir_changed_on_file_creation() {
    let app = TestApp::spawn().await;
    let token = app.create_admin().await;

    let resp = app
        .client
        .get(app.url("/api/events"))
        .header("Cookie", format!("rustyfile_token={token}"))
        .send()
        .await
        .expect("Request failed");

    assert_eq!(resp.status(), 200);
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .expect("Missing Content-Type")
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        content_type.starts_with("text/event-stream"),
        "Unexpected Content-Type: {content_type}"
    );

    let mut stream = resp.bytes_stream();

    // Give the platform watcher a moment to become ready, then trigger a
    // filesystem change inside the watched root.
    tokio::time::sleep(Duration::from_millis(500)).await;
    app.write_file("watched-dir/hello.txt", b"hello live updates");

    // Read SSE frames until the dir_changed event for "watched-dir" shows up
    // (keep-alive comments and other events may arrive first).
    let deadline = tokio::time::Instant::now() + EVENT_TIMEOUT;
    let mut received = String::new();
    let mut found = false;

    while tokio::time::Instant::now() < deadline {
        let remaining = deadline - tokio::time::Instant::now();
        match tokio::time::timeout(remaining, stream.next()).await {
            Ok(Some(Ok(chunk))) => {
                received.push_str(&String::from_utf8_lossy(&chunk));
                if received.contains(r#""type":"dir_changed""#)
                    && received.contains(r#""path":"watched-dir""#)
                {
                    found = true;
                    break;
                }
            }
            Ok(Some(Err(e))) => panic!("SSE stream errored: {e}"),
            Ok(None) => panic!("SSE stream ended unexpectedly. Received so far: {received}"),
            Err(_) => break, // timeout
        }
    }

    assert!(
        found,
        "Did not receive dir_changed event for watched-dir within {EVENT_TIMEOUT:?}. Received: {received}"
    );
}

#[tokio::test]
async fn reading_a_text_file_does_not_trigger_more_index_updates() {
    let app = TestApp::spawn().await;
    let token = app.create_admin().await;
    app.write_file("idle.txt", b"unchanged");
    app.reindex().await;

    // Let the real create event clear the debounce window before subscribing.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let mut stream = app
        .client
        .get(app.url("/api/events"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .bytes_stream();
    let conn = app.db.get().await.unwrap();
    let snapshot = || {
        conn.interact(|conn| {
            conn.query_row(
                "SELECT indexed_at, (SELECT count(*) FROM file_index WHERE path = '')
             FROM file_index WHERE path='idle.txt'",
                [],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .unwrap()
        })
    };
    let before = snapshot().await.unwrap();
    assert_eq!(before.1, 0);
    assert_eq!(
        std::fs::read(app.root_dir.path().join("idle.txt")).unwrap(),
        b"unchanged"
    );
    let activity = tokio::time::timeout(Duration::from_millis(1500), stream.next()).await;
    assert!(
        activity.is_err(),
        "Unexpected event after a read: {activity:?}"
    );
    assert_eq!(snapshot().await.unwrap(), before);

    app.write_file("idle.txt", b"updated");
    let next = tokio::time::timeout(EVENT_TIMEOUT, stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&next).contains("dir_changed"));
    assert_ne!(snapshot().await.unwrap().0, before.0);
}
