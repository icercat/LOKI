use std::fs;

use image::ImageFormat;
use loki_protocol::ToolOutcome;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

use super::{
    listing::tests::{entry, trace},
    shrink::tests::photo,
    *,
};
use crate::tools::web::READ_WEB_PAGE;

fn open(folder: &Path) -> Pictures {
    build_pictures(&ToolsConfig {
        folders: vec![folder.to_owned()],
        ..ToolsConfig::default()
    })
    .unwrap()
}

async fn look(
    pictures: &Pictures,
    src: &str,
    large: bool,
    steps: &[TraceStep],
) -> Result<Arc<Picture>, PictureError> {
    pictures.get(&pictures.place()?, src, large, steps).await
}

async fn ask(pictures: &Pictures, path: &Path) -> Result<Arc<Picture>, PictureError> {
    look(pictures, &path.display().to_string(), false, &[]).await
}

#[tokio::test]
async fn shows_what_is_in_the_open_folders_and_nothing_else() {
    let folder = tempfile::tempdir().unwrap();
    let inside = folder.path().join("open");
    fs::create_dir_all(inside.join("photo.dir")).unwrap();
    let bytes = photo(2_400, 1_200, ImageFormat::Jpeg);
    fs::write(inside.join("貓 1.jpg"), &bytes).unwrap();
    fs::write(folder.path().join("secret.jpg"), &bytes).unwrap();
    fs::write(inside.join("notes.jpg"), "not a picture").unwrap();
    let pictures = open(&inside);

    let small = ask(&pictures, &inside.join("貓 1.jpg")).await.unwrap();
    assert_eq!((small.width, small.height), (720, 360));
    let src = inside.join("貓 1.jpg").display().to_string();
    let large = look(&pictures, &src, true, &[]).await.unwrap();
    assert_eq!((large.width, large.height), (2_000, 1_000));

    for outside in ["../secret.jpg", "missing.jpg"] {
        let answer = ask(&pictures, &inside.join(outside)).await;
        assert_eq!(answer, Err(PictureError::Unknown), "{outside}");
    }
    for other in ["notes.jpg", "photo.dir"] {
        let answer = ask(&pictures, &inside.join(other)).await;
        assert_eq!(answer, Err(PictureError::NotAPicture), "{other}");
    }
    for src in [
        "",
        "secret.jpg",
        "https://example.com/a.jpg",
        "web:12345678",
    ] {
        let answer = look(&pictures, src, false, &[]).await;
        assert_eq!(answer, Err(PictureError::Unknown), "{src}");
    }
    let closed = build_pictures(&ToolsConfig::default()).unwrap();
    let answer = ask(&closed, &inside.join("貓 1.jpg")).await;
    assert_eq!(answer, Err(PictureError::Unknown));
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_that_leads_outside_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let inside = folder.path().join("open");
    fs::create_dir(&inside).unwrap();
    let secret = folder.path().join("secret.png");
    fs::write(&secret, photo(20, 20, ImageFormat::Png)).unwrap();
    std::os::unix::fs::symlink(&secret, inside.join("link.png")).unwrap();
    let answer = ask(&open(&inside), &inside.join("link.png")).await;
    assert_eq!(answer, Err(PictureError::Unknown));
}

#[tokio::test]
async fn a_kept_picture_is_used_until_the_file_changes() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("a.png");
    fs::write(&file, photo(40, 20, ImageFormat::Png)).unwrap();
    let pictures = open(folder.path());
    let first = ask(&pictures, &file).await.unwrap();
    assert!(Arc::ptr_eq(&first, &ask(&pictures, &file).await.unwrap()));
    fs::write(&file, photo(400, 300, ImageFormat::Png)).unwrap();
    assert_eq!(ask(&pictures, &file).await.unwrap().width, 400);
}

#[tokio::test]
async fn an_address_on_this_network_is_never_asked_for() {
    let server = MockServer::start().await;
    let port = server.address().port();
    let pictures = build_pictures(&ToolsConfig::default()).unwrap();
    for host in ["127.0.0.1", "localhost", "[::1]"] {
        let (id, output) = entry(&format!("http://{host}:{port}/cat.jpg"));
        let steps = trace(READ_WEB_PAGE, ToolOutcome::Done, &output);
        let answer = look(&pictures, &id, false, &steps).await;
        let Err(PictureError::Refused(why)) = answer else {
            panic!("{host}: {answer:?}");
        };
        assert!(!why.contains("cat.jpg"), "{why}");
    }
    assert!(server.received_requests().await.unwrap().is_empty());

    let off = ToolsConfig {
        web: false,
        ..ToolsConfig::default()
    };
    let (id, output) = entry("https://example.com/cat.jpg");
    let steps = trace(READ_WEB_PAGE, ToolOutcome::Done, &output);
    let answer = look(&build_pictures(&off).unwrap(), &id, false, &steps).await;
    assert_eq!(answer, Err(PictureError::Unknown));
}

/// With a client that may reach this computer, which the real one may not.
#[tokio::test]
async fn downloads_only_so_much_and_tells_nobody_where_from() {
    let server = MockServer::start().await;
    let answers = [
        ("/cat", ResponseTemplate::new(200).set_body_bytes(*b"cat")),
        ("/gone", ResponseTemplate::new(404)),
        (
            "/huge",
            ResponseTemplate::new(200).set_body_bytes(vec![0; MAX_WEB_BYTES + 1]),
        ),
    ];
    for (place, answer) in answers {
        Mock::given(path(place))
            .respond_with(answer)
            .mount(&server)
            .await;
    }
    let client = Client::new();
    let get = |place: &str| {
        let address = Url::parse(&server.uri()).unwrap().join(place).unwrap();
        download(&client, address)
    };
    assert_eq!(get("/cat").await.unwrap(), b"cat");
    assert_eq!(get("/huge").await, Err(PictureError::TooBig));
    let gone = get("/gone").await.unwrap_err().to_string();
    assert!(gone.contains("404") && !gone.contains("http://"), "{gone}");
    let requests = server.received_requests().await.unwrap();
    for name in ["referer", "cookie"] {
        assert!(requests.iter().all(|r| !r.headers.contains_key(name)));
    }
}

#[test]
fn only_so_many_can_wait() {
    let pictures = build_pictures(&ToolsConfig::default()).unwrap();
    let mut places: Vec<_> = (0..MAX_WAITING)
        .map(|_| pictures.place().unwrap())
        .collect();
    assert_eq!(pictures.place().err(), Some(PictureError::Busy));
    places.pop();
    assert!(pictures.place().is_ok());
}
