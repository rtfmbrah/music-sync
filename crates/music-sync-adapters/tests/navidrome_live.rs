use std::{env, path::PathBuf, process::Command};

use music_sync_adapters::navidrome::{Credentials, Navidrome, read_credential};
use music_sync_app::ports::{Error, PlaylistTarget};

#[test]
#[ignore = "requires an isolated local Navidrome 0.65 container with Jellyfin enabled"]
fn uploads_playlist_cover_only_when_the_server_has_a_placeholder() {
    let url = env::var("MUSIC_SYNC_TEST_NAVIDROME_URL").unwrap();
    assert!(url.starts_with("http://127.0.0.1:"));
    let secret = |var| read_credential(&PathBuf::from(env::var_os(var).unwrap())).unwrap();
    let target = Navidrome::new(
        &url,
        "/music".into(),
        Credentials::Password {
            user: env::var("MUSIC_SYNC_TEST_NAVIDROME_USER").unwrap(),
            password: secret("MUSIC_SYNC_TEST_NAVIDROME_PASSWORD_FILE"),
        },
        Some(secret("MUSIC_SYNC_TEST_JELLYFIN_TOKEN_FILE")),
    )
    .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let cover = temp.path().join("cover.png");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=red:s=64x64",
                "-frames:v",
                "1",
                "-threads",
                "1"
            ])
            .arg(&cover)
            .status()
            .unwrap()
            .success()
    );
    let marker = format!("fixture-cover-{}", uuid::Uuid::new_v4());
    let id = target.create("Disposable Cover Fixture", &marker).unwrap();
    assert_eq!(target.get(&id).unwrap().has_custom_cover, Some(false));
    let image = std::fs::read(cover).unwrap();
    target.upload_cover(&id, image.clone()).unwrap();
    assert_eq!(target.get(&id).unwrap().has_custom_cover, Some(true));
    assert_eq!(
        target.upload_cover(&id, image),
        Err(Error::NavidromeConflict)
    );
}
