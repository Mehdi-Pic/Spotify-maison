use super::*;
use crate::storage::TempDir;
use serde_json::json;

/// About 5 s of silent MPEG-1 layer III (128 kb/s, 44.1 kHz).
fn silence() -> Vec<u8> {
    let mut v = Vec::new();
    for _ in 0..190 {
        let mut frame = vec![0u8; 417];
        frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
        v.extend(frame);
    }
    v
}

fn jpeg(shade: u8) -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(16, 9, image::Rgb([shade, 0, 0])))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg)
        .unwrap();
    out
}

/// An ID3v1 tag (title and artist only) at the end of the file.
fn id3v1(title: &str, artist: &str) -> Vec<u8> {
    let mut t = b"TAG".to_vec();
    for (s, n) in [(title, 30), (artist, 30), ("", 30), ("", 4), ("", 30)] {
        let mut f = s.as_bytes().to_vec();
        f.resize(n, 0);
        t.extend(f);
    }
    t.push(255);
    t
}

/// The three kinds of files of the library: tagged by the app's downloader (a video thumbnail
/// as cover), untagged ("Artist - Title.mp3"), and an ID3v1 tag only.
fn library(dir: &Path) -> Vec<PathBuf> {
    let tagged = dir.join("Roxanne (Official Video).mp3");
    std::fs::write(&tagged, crate::download::id3::retag(&silence(), "Roxanne (Official Video)", "The Police", "", Some(&jpeg(10)))).unwrap();
    let bare = dir.join("Dominic Fike - 3 Nights.mp3");
    std::fs::write(&bare, silence()).unwrap();
    let v1 = dir.join("old.mp3");
    let mut b = silence();
    b.extend(id3v1("Halo", "Beyonce"));
    std::fs::write(&v1, b).unwrap();
    // Old dates, as files downloaded long ago.
    for (i, p) in [&tagged, &bare, &v1].iter().enumerate() {
        let t = std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_000 + i as u64 * 1000);
        std::fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
    }
    vec![tagged, bare, v1]
}

fn title_artist_tags(p: &Path) -> (Option<String>, Option<String>) {
    let f = lofty::read_from_path(p).unwrap();
    let t = f.primary_tag().or_else(|| f.first_tag());
    (t.and_then(|t| t.title().map(|s| s.to_string())), t.and_then(|t| t.artist().map(|s| s.to_string())))
}

#[test]
fn a_fix_changes_album_year_track_and_cover_never_the_song() {
    let dir = TempDir::new("fixmeta");
    let cover = jpeg(200);
    for p in library(&dir) {
        let key = crate::scanner::identity(&p).unwrap();
        let names = title_artist_tags(&p);
        let mtime = std::fs::metadata(&p).unwrap().modified().unwrap();
        write(&p, &Edit::from_found(Some("Outlandos d'Amour"), Some(1978), Some(7), Some(&cover))).unwrap();
        assert_eq!(key, crate::scanner::identity(&p).unwrap(), "same key for {}", p.display());
        assert_eq!(names, title_artist_tags(&p), "title and artist tags as they were");
        assert_eq!(mtime, std::fs::metadata(&p).unwrap().modified().unwrap(), "date added kept");
        let info = read_info(&p).unwrap();
        assert_eq!(("Outlandos d'Amour", Some(1978), Some(7)), (info.album.as_str(), info.year, info.track_no));
        assert_eq!(Some(&cover), info.cover.as_ref());
    }
    // No leftover copy, no renamed file.
    let mut names: Vec<String> = std::fs::read_dir(&*dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(vec!["Dominic Fike - 3 Nights.mp3", "Roxanne (Official Video).mp3", "old.mp3"], names);
}

#[test]
fn the_scanner_sees_the_same_song_in_the_same_place_after_a_fix() {
    let dir = TempDir::new("fixmeta-scan");
    let files = library(&dir);
    let covers = crate::covers::CoverStore::new(dir.join("covers-cache"));
    let scan = |covers: &crate::covers::CoverStore| crate::scanner::scan(&dir.to_string_lossy(), &Default::default(), covers, &|_, _| {}).library;
    let before = scan(&covers);
    for p in &files {
        write(p, &Edit::from_found(Some("An album"), Some(2001), Some(1), Some(&jpeg(90)))).unwrap();
    }
    let after = scan(&covers);
    let view = |l: &crate::model::Library| {
        let mut v: Vec<(String, String, String, i64)> = l.tracks.values().map(|t| (t.path.clone(), t.key.clone(), t.title.clone(), t.modified)).collect();
        v.sort();
        (v, l.playlists.iter().map(|p| p.track_paths.clone()).collect::<Vec<_>>())
    };
    assert_eq!(view(&before), view(&after), "keys, titles, dates and order unchanged");
    assert!(after.tracks.values().all(|t| t.album == "An album"));
}

#[test]
fn undo_puts_back_the_old_tags_and_cover() {
    let dir = TempDir::new("fixmeta-undo");
    let data = dir.join("data");
    let files = library(&dir);
    let before: Vec<Info> = files.iter().map(|p| read_info(p).unwrap()).collect();
    let keys: Vec<String> = files.iter().map(|p| crate::scanner::identity(p).unwrap()).collect();
    assert_eq!(0, last_fix_size(&data));
    let mut batch = Batch::start(&data).unwrap();
    for p in &files {
        batch.apply(p, &Edit::from_found(Some("X"), Some(1999), Some(3), Some(&jpeg(150)))).unwrap();
    }
    assert_eq!(3, batch.finish());
    assert_eq!(3, last_fix_size(&data));
    assert_eq!(Some(jpeg(10)), before[0].cover, "the thumbnail was there");
    let (done, errors) = undo_last(&data).unwrap();
    assert_eq!((3, Vec::<String>::new()), (done, errors));
    for (i, p) in files.iter().enumerate() {
        assert_eq!(before[i], read_info(p).unwrap(), "{}", p.display());
        assert_eq!(keys[i], crate::scanner::identity(p).unwrap());
    }
    assert_eq!(0, last_fix_size(&data), "nothing left to undo");
    assert!(undo_last(&data).is_err());
}

#[test]
fn a_failed_write_leaves_the_file_and_no_undo_entry() {
    let dir = TempDir::new("fixmeta-fail");
    let data = dir.join("data");
    let p = dir.join("not audio.mp3");
    std::fs::write(&p, b"hello").unwrap();
    let mut batch = Batch::start(&data).unwrap();
    assert!(batch.apply(&p, &Edit::from_found(Some("X"), None, None, None)).is_err());
    assert_eq!(0, batch.finish());
    assert_eq!(b"hello".to_vec(), std::fs::read(&p).unwrap());
    assert_eq!(0, last_fix_size(&data));
    assert_eq!(1, std::fs::read_dir(&*dir).unwrap().count() - usize::from(data.exists()), "no temp copy left");
}

// ---- Matching ----

fn rec(title: &str, artist: &str, length: i64, releases: Value) -> Value {
    json!({"title": title, "length": length, "artist-credit": [{"name": artist, "joinphrase": ""}], "releases": releases})
}

fn rel(id: &str, title: &str, date: &str, primary: &str, secondary: &[&str], track: &str) -> Value {
    json!({"id": id, "title": title, "date": date, "status": "Official",
        "release-group": {"id": format!("g-{title}"), "primary-type": primary, "secondary-types": secondary},
        "media": [{"track": [{"number": track}]}]})
}

#[test]
fn the_original_album_wins_over_compilations_and_singles() {
    let answer = json!({"recordings": [
        rec("Roxanne", "The Police", 191_000, json!([
            rel("comp", "Every Breath You Take: The Singles", "1986", "Album", &["Compilation"], "2"),
            rel("single", "Roxanne", "1978-04-07", "Single", &[], "1"),
            rel("reissue", "Outlandos d'Amour", "2003-03-11", "Album", &[], "7"),
            rel("orig", "Outlandos d'Amour", "1978-11-02", "Album", &[], "7"),
            rel("live", "Live!", "1995", "Album", &["Live"], "3"),
        ])),
    ]});
    let f = choose("Roxanne (Official Video)", "The Police", 192_400, &answer).unwrap();
    assert_eq!(("Outlandos d'Amour", Some(1978), Some(7), "orig"), (f.album.as_str(), f.year, f.track_no, f.release.as_str()));
}

#[test]
fn a_doubtful_match_gives_nothing() {
    let answer = |title: &str, artist: &str, len: i64| json!({"recordings": [rec(title, artist, len, json!([rel("a", "Album", "2000", "Album", &[], "1")]))]});
    // Right song.
    assert!(choose("Halo", "Beyoncé", 261_000, &answer("Halo", "Beyonce", 261_500)).is_some());
    // Featured artists in the file are fine; the first one must be credited.
    assert!(choose("Photo ID", "Remi Wolf, Dominic Fike", 200_000, &answer("Photo ID", "Remi Wolf", 200_000)).is_some());
    // Too long a gap, another title, another artist.
    assert!(choose("Halo", "Beyoncé", 261_000, &answer("Halo", "Beyoncé", 266_000)).is_none());
    assert!(choose("Halo", "Beyoncé", 261_000, &answer("Halo Remix", "Beyoncé", 261_000)).is_none());
    assert!(choose("Halo", "Beyoncé", 261_000, &answer("Halo", "Haloo", 261_000)).is_none());
    // No length known, or only a compilation.
    assert!(choose("Halo", "Beyoncé", 261_000, &json!({"recordings": [{"title": "Halo", "artist-credit": [{"name": "Beyoncé"}], "releases": [rel("a", "A", "2008", "Album", &[], "1")]}]})).is_none());
    assert!(choose("Halo", "Beyoncé", 261_000, &json!({"recordings": [rec("Halo", "Beyoncé", 261_000, json!([rel("c", "Hits", "2010", "Album", &["Compilation"], "1")]))]})).is_none());
    assert!(choose("Halo", "Beyoncé", 261_000, &json!({})).is_none());
}

#[test]
fn musicbrainz_gets_at_most_one_request_a_second() {
    let start = Instant::now();
    wait_turn();
    wait_turn();
    wait_turn();
    assert!(start.elapsed() >= MB_GAP * 2, "{:?}", start.elapsed());
    assert!(!USER_AGENT.contains('@') && USER_AGENT.starts_with("MediaDropMusic/") && USER_AGENT.contains("( https://"));
}

/// Opt-in, against the real services (one MusicBrainz request, one cover):
/// `cargo test -p mediadrop-core -- --ignored live_fixmeta --nocapture`.
#[test]
#[ignore]
fn live_fixmeta_finds_a_known_album() {
    let f = lookup("Roxanne", "The Police", 192_000).unwrap().expect("found");
    println!("{f:?}");
    assert_eq!(("Outlandos d'Amour", Some(1978)), (f.album.as_str(), f.year));
    let c = cover(&f).expect("a cover");
    println!("cover: {} bytes", c.len());
    assert!(image::load_from_memory(&c).is_ok());
}

/// Opt-in: saves MusicBrainz's raw answer for one song to the file in MEDIADROP_MB_DUMP.
#[test]
#[ignore]
fn live_fixmeta_dump() {
    let query = format!("recording:{} AND artist:{}", quoted("roxanne"), quoted("The Police"));
    let url = format!("{}/ws/2/recording/?fmt=json&limit=25&query={}", mb_base(), crate::net::enc(&query));
    wait_turn();
    let (status, body) = crate::net::get(&url, &[("User-Agent", USER_AGENT), ("Accept", "application/json")]).unwrap();
    println!("status {status}");
    std::fs::write(std::env::var("MEDIADROP_MB_DUMP").unwrap(), body).unwrap();
}
