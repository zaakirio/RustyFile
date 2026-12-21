mod helpers;

use helpers::TestApp;
use serde_json::{json, Value};
use std::fs;

#[cfg(unix)]
#[tokio::test]
async fn mutations_operate_on_the_named_link() {
    use std::os::unix::fs::symlink;
    let app = TestApp::spawn().await;
    let token = app.create_admin().await;
    let root = app.root_dir.path();
    app.write_file("folder/file.txt", b"do not touch");

    for target in ["folder", "folder/file.txt", "missing"] {
        symlink(target, root.join("Shortcut")).unwrap();
        let rename = app
            .client
            .patch(app.url("/api/fs/Shortcut"))
            .bearer_auth(&token)
            .json(&json!({"destination":"Renamed"}))
            .send()
            .await
            .unwrap();
        assert_eq!(rename.status(), 200);
        assert_eq!(
            fs::read_link(root.join("Renamed")).unwrap(),
            std::path::Path::new(target)
        );
        let delete = app
            .client
            .delete(app.url("/api/fs/Renamed"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(delete.status(), 200);
        assert!(fs::symlink_metadata(root.join("Renamed")).is_err());
        assert_eq!(
            fs::read(root.join("folder/file.txt")).unwrap(),
            b"do not touch"
        );
    }

    symlink("folder/file.txt", root.join("Shortcut")).unwrap();
    app.write_file("src", b"replacement");
    let rename = app
        .client
        .patch(app.url("/api/fs/src"))
        .bearer_auth(&token)
        .json(&json!({"destination":"Shortcut","overwrite":true}))
        .send()
        .await
        .unwrap();
    assert_eq!(rename.status(), 200);
    assert!(!root.join("Shortcut").is_symlink());
    assert_eq!(fs::read(root.join("Shortcut")).unwrap(), b"replacement");
    assert_eq!(
        fs::read(root.join("folder/file.txt")).unwrap(),
        b"do not touch"
    );
}

#[tokio::test]
async fn text_reads_distinguish_empty_source_from_unreadable_data() {
    let app = TestApp::spawn().await;
    let token = app.create_admin().await;
    let read = |name: &str| {
        app.client
            .get(app.url(&format!("/api/fs/{name}?content=true")))
            .bearer_auth(&token)
    };
    for (name, body) in [("empty.txt", ""), ("script.ts", "const value: number = 1")] {
        app.write_file(name, body.as_bytes());
        let res = read(name).send().await.unwrap();
        assert_eq!(res.status(), 200);
        let doc = res.json::<Value>().await.unwrap();
        assert_eq!(doc["content"], body);
        assert!(doc["revision"].is_string());
    }
    app.write_file("big.txt", &vec![b'a'; 5 * 1024 * 1024 + 1]);
    app.write_file("nul.txt", b"not\0text");
    app.write_file("bad.txt", &[0xff]);
    for name in ["big.txt", "nul.txt", "bad.txt"] {
        assert_eq!(read(name).send().await.unwrap().status(), 400);
    }
}

#[tokio::test]
async fn conditional_writes_preserve_permissions_and_reject_racing_edits() {
    let app = TestApp::spawn().await;
    let token = app.create_admin().await;
    let path = app.root_dir.path().join("edit.txt");
    app.write_file("edit.txt", b"red");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o754)).unwrap();
    }
    let doc: Value = app
        .client
        .get(app.url("/api/fs/edit.txt?content=true"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let original = doc["revision"].as_str().unwrap();
    let save = |tag: &str, body: &'static str| {
        app.client
            .put(app.url("/api/fs/edit.txt"))
            .bearer_auth(&token)
            .header("If-Match", tag)
            .body(body)
            .send()
    };
    let (a, b) = tokio::join!(save(original, "tan"), save(original, "ink"));
    let (a, b) = (a.unwrap(), b.unwrap());
    let (winner, loser, expected) = if a.status() == 200 {
        (a, b, "tan")
    } else {
        (b, a, "ink")
    };
    assert_eq!(winner.status(), 200);
    assert_eq!(loser.status(), 412);
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o754
        );
    }
    let saved: Value = winner.json().await.unwrap();
    let next = saved["revision"].as_str().unwrap();
    assert_ne!(original, next);
    assert_eq!(save(next, "").await.unwrap().status(), 200);
    assert!(fs::read(&path).unwrap().is_empty());
    fs::remove_file(&path).unwrap();
    assert_eq!(save(next, "restore").await.unwrap().status(), 412);
    assert!(!path.exists());
}

#[tokio::test]
async fn equal_size_replacement_invalidates_download_even_with_identical_mtime() {
    let app = TestApp::spawn().await;
    let token = app.create_admin().await;
    let path = app.root_dir.path().join("version.txt");
    let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let stamp_file = || {
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(stamp)
            .unwrap()
    };
    app.write_file("version.txt", b"red");
    stamp_file();
    let download = || {
        app.client
            .get(app.url("/api/fs/download/version.txt"))
            .bearer_auth(&token)
    };
    let first = download().send().await.unwrap();
    let etag = &first.headers()["etag"];
    assert_eq!(
        download()
            .header("If-None-Match", etag)
            .send()
            .await
            .unwrap()
            .status(),
        304
    );
    let save = app
        .client
        .put(app.url("/api/fs/version.txt"))
        .bearer_auth(&token)
        .body("tan")
        .send()
        .await
        .unwrap();
    assert_eq!(save.status(), 200);
    stamp_file();
    let second = download()
        .header("If-None-Match", etag)
        .header("If-Modified-Since", &first.headers()["last-modified"])
        .send()
        .await
        .unwrap();
    assert_eq!(second.status(), 200);
    assert_ne!(second.headers()["etag"], *etag);
    assert_eq!(second.text().await.unwrap(), "tan");
}

#[tokio::test]
async fn sort_before_paging_and_count_the_whole_directory() {
    let app = TestApp::spawn().await;
    let token = app.create_admin().await;
    for name in ["z", "c", "a", "m"] {
        app.write_file(name, b"same");
    }
    fs::create_dir(app.root_dir.path().join("zz-folder")).unwrap();
    for sort in ["name", "size", "type"] {
        let mut names = Vec::new();
        for offset in [0, 2, 4] {
            let page: Value = app
                .client
                .get(app.url(&format!("/api/fs?sort={sort}&offset={offset}&limit=2")))
                .bearer_auth(&token)
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(page["total"], 5);
            assert_eq!(page["truncated"], offset < 4);
            for item in page["items"].as_array().unwrap() {
                names.push(item["name"].as_str().unwrap().to_owned());
            }
        }
        assert_eq!(names, ["zz-folder", "a", "c", "m", "z"]);
    }
}
