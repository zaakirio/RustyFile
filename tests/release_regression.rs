mod helpers;
use helpers::TestApp;
use reqwest::header::{ACCEPT_ENCODING, CONTENT_ENCODING, LOCATION};

#[tokio::test]
async fn browser_zip_finishes_without_http_recompression() {
    let app = TestApp::spawn().await;
    let token = app.create_admin().await;
    app.write_file("folder/a.txt", b"important");
    for encoding in ["gzip, deflate, br", "gzip", "identity"] {
        let response = app
            .client
            .get(app.url("/api/archive/download?path=folder"))
            .bearer_auth(&token)
            .header(ACCEPT_ENCODING, encoding)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert!(response.headers().get(CONTENT_ENCODING).is_none());
        let bytes = response.bytes().await.unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(
            std::io::read_to_string(archive.by_name("folder/a.txt").unwrap()).unwrap(),
            "important"
        );
    }
}
#[tokio::test]
async fn empty_upload_is_published_on_creation() {
    let app = TestApp::spawn().await;
    let token = app.create_admin().await;
    let r = app
        .client
        .post(app.url("/api/tus"))
        .bearer_auth(&token)
        .header("upload-length", "0")
        .header("upload-metadata", "filename ZW1wdHkudHh0")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 201);
    assert_eq!(
        std::fs::read(app.root_dir.path().join("empty.txt")).unwrap(),
        b""
    );
}
#[tokio::test]
async fn failed_publication_keeps_last_offset_and_existing_bytes() {
    let app = TestApp::spawn().await;
    let token = app.create_admin().await;
    app.write_file("note.txt", b"old");
    let r = app
        .client
        .post(app.url("/api/tus"))
        .bearer_auth(&token)
        .header("upload-length", "4")
        .header("upload-metadata", "filename bm90ZS50eHQ=")
        .send()
        .await
        .unwrap();
    let path = app.url(r.headers()[LOCATION].to_str().unwrap());
    let append = |offset, body: &'static str| {
        app.client
            .patch(&path)
            .bearer_auth(&token)
            .header("content-type", "application/offset+octet-stream")
            .header("upload-offset", offset)
            .body(body)
            .send()
    };
    assert_eq!(append(0, "ab").await.unwrap().status(), 204);
    assert_eq!(append(2, "cd").await.unwrap().status(), 409);
    let note = app.root_dir.path().join("note.txt");
    assert_eq!(std::fs::read(&note).unwrap(), b"old");
    assert_eq!(
        app.client
            .head(&path)
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .headers()["upload-offset"],
        "2"
    );
    std::fs::remove_file(&note).unwrap();
    assert_eq!(append(2, "cd").await.unwrap().status(), 204);
    assert_eq!(std::fs::read(note).unwrap(), b"abcd");
}
#[tokio::test]
async fn rapid_refresh_always_returns_a_fresh_session() {
    let app = TestApp::spawn().await;
    let mut token = app.create_admin().await;
    for _ in 0..3 {
        let r = app
            .client
            .post(app.url("/api/auth/refresh"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let fresh = r
            .cookies()
            .find(|c| c.name() == "rustyfile_token")
            .unwrap()
            .value()
            .to_owned();
        assert_ne!(fresh, token);
        token = fresh;
    }
}
#[tokio::test]
async fn reload_file_routes() {
    let app = TestApp::spawn().await;
    for path in [
        "/edit/sample.txt",
        "/preview/image.png",
        "/play/video.mp4",
        "/browse/v1.2",
    ] {
        assert_eq!(
            app.client.get(app.url(path)).send().await.unwrap().status(),
            200
        );
    }
}

#[tokio::test]
async fn same_second_replacements_refresh_segments_and_thumbnails() {
    use rustyfile::services::{transcoder::HlsTranscoder, VideoTranscoder};
    use std::time::{Duration, UNIX_EPOCH};

    let app = TestApp::spawn().await;
    let token = app.create_admin().await;
    let root = app.root_dir.path();
    let source = root.join("image.png");
    let worker = HlsTranscoder::new(root.join("segments"), 1, 5);
    let mut keys = Vec::new();
    let mut images = Vec::new();
    for (millis, color) in [(100, [255u8, 0, 0]), (700, [0, 0, 255])] {
        image::RgbImage::from_pixel(32, 32, image::Rgb(color))
            .save(&source)
            .unwrap();
        std::fs::File::open(&source)
            .unwrap()
            .set_modified(
                UNIX_EPOCH + Duration::from_secs(1700000000) + Duration::from_millis(millis),
            )
            .unwrap();
        keys.push(worker.source_key(&source).unwrap());
        let response = app
            .client
            .get(app.url("/api/thumbs/image.png"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let policy = response.headers()["cache-control"].clone();
        images.push((response.bytes().await.unwrap(), policy));
    }
    assert_ne!(keys[0], keys[1]);
    assert!(images[0].0 != images[1].0);
    assert_eq!(images[0].1, "private, no-cache");
}
