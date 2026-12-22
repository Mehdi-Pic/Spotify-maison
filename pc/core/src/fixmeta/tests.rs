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

fn pick(title: &str, artist: &str, duration_ms: i64, answer: &Value) -> Option<Found> {
    choose(&song(title, artist, duration_ms), answer, &Value::Null)
}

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
    let f = pick("Roxanne (Official Video)", "The Police", 192_400, &answer).unwrap();
    assert_eq!(("Outlandos d'Amour", Some(1978), Some(7), "orig"), (f.album.as_str(), f.year, f.track_no, f.release.as_str()));
}

#[test]
fn a_doubtful_match_gives_nothing() {
    let answer = |title: &str, artist: &str, len: i64| json!({"recordings": [rec(title, artist, len, json!([rel("a", "Album", "2000", "Album", &[], "1")]))]});
    // Right song.
    assert!(pick("Halo", "Beyoncé", 261_000, &answer("Halo", "Beyonce", 261_500)).is_some());
    // Featured artists in the file are fine; the first one must be credited.
    assert!(pick("Photo ID", "Remi Wolf, Dominic Fike", 200_000, &answer("Photo ID", "Remi Wolf", 200_000)).is_some());
    // Too long a gap, another title, another artist.
    assert!(pick("Halo", "Beyoncé", 261_000, &answer("Halo", "Beyoncé", 266_000)).is_none());
    assert!(pick("Halo", "Beyoncé", 261_000, &answer("Halo Remix", "Beyoncé", 261_000)).is_none());
    assert!(pick("Halo", "Beyoncé", 261_000, &answer("Halo", "Haloo", 261_000)).is_none());
    // No length known, or only a compilation.
    assert!(pick("Halo", "Beyoncé", 261_000, &json!({"recordings": [{"title": "Halo", "artist-credit": [{"name": "Beyoncé"}], "releases": [rel("a", "A", "2008", "Album", &[], "1")]}]})).is_none());
    assert!(pick("Halo", "Beyoncé", 261_000, &json!({"recordings": [rec("Halo", "Beyoncé", 261_000, json!([rel("c", "Hits", "2010", "Album", &["Compilation"], "1")]))]})).is_none());
    assert!(pick("Halo", "Beyoncé", 261_000, &json!({})).is_none());
    // A leading "The", or a comma in the name.
    assert!(pick("Pump It", "Black Eyed Peas", 213_000, &answer("Pump It", "The Black Eyed Peas", 213_000)).is_some());
    assert!(pick("See You Again", "Tyler, The Creator, Kali Uchis", 180_000, &answer("See You Again", "Tyler, the Creator", 180_000)).is_some());
    assert!(pick("See You Again", "Tyler, The Creator", 180_000, &answer("See You Again", "Tyler Joe", 180_000)).is_none());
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
    let f = lookup_many(&[song("Roxanne", "The Police", 192_000)], &|| false, &|n| println!("refused {n}")).unwrap().remove(0).expect("found");
    println!("{f:?}");
    assert_eq!(("Outlandos d'Amour", Some(1978)), (f.album.as_str(), f.year));
    let c = cover(&f).expect("a cover");
    println!("cover: {} bytes", c.len());
    assert!(image::load_from_memory(&c).is_ok());
}

fn song(title: &str, artist: &str, duration_ms: i64) -> Song {
    Song { title: title.into(), artist: artist.into(), duration_ms }
}

#[test]
fn the_question_holds_the_title_the_first_artist_and_the_length() {
    assert_eq!(
        Some("(recording:\"Roxanne\" AND artist:\"The Police\" AND dur:[189000 TO 195000])".to_string()),
        clause(&song("Roxanne (Official Video)", "The Police, Sting", 192_000))
    );
    assert!(clause(&song("Can't Stop (Radio Edit)", "Red Hot Chili Peppers", 269_000)).unwrap().contains("\"Can't Stop\""));
    assert_eq!(None, clause(&song("Roxanne", "Unknown artist", 192_000)));
}

#[test]
fn an_lp_side_takes_its_number_from_the_next_release() {
    let answer = json!({"recordings": [rec("Roxanne", "The Police", 192_000, json!([
        rel("lp", "Outlandos d'Amour", "1978", "Album", &[], "A3"),
        rel("cd", "Outlandos d'Amour", "1984", "Album", &[], "3"),
    ]))]});
    let f = pick("Roxanne", "The Police", 192_000, &answer).unwrap();
    assert_eq!(("lp", Some(1978), Some(3)), (f.release.as_str(), f.year, f.track_no));
    // Numbered by side on the first one: its place on the whole disc.
    let mut answer = json!({"recordings": [rec("Enjoy the Silence", "Depeche Mode", 255_000, json!([
        rel("lp", "Violator", "1990-03-19", "Album", &[], "1"),
        rel("cd", "Violator", "1990-03-20", "Album", &[], "6"),
        rel("cd2", "Violator", "2006", "Album", &[], "6"),
    ]))]});
    answer["recordings"][0]["releases"][0]["media"][0]["track-offset"] = json!(5);
    assert_eq!(Some(6), pick("Enjoy the Silence", "Depeche Mode", 255_000, &answer).unwrap().track_no);
}

#[test]
fn someone_elses_record_only_when_the_song_came_out_on_it() {
    let on = |first: &str, credit: &str| {
        let mut r = rel("ost", "Deadpool", "2016-04-15", "Album", &["Soundtrack"], "23");
        r["artist-credit"] = json!([{"name": credit}]);
        let mut rec = rec("Careless Whisper", "George Michael", 300_000, json!([r]));
        rec["first-release-date"] = json!(first);
        pick("Careless Whisper", "George Michael", 300_000, &json!({"recordings": [rec]}))
    };
    // The artist's own album first, even out later.
    let mut game = rel("game", "Need for Speed", "2011-11-15", "Album", &[], "1");
    game["artist-credit"] = json!([{"name": "Various Artists"}]);
    let mut r = rec("Lonely Boy", "The Black Keys", 195_000, json!([game, rel("own", "El Camino", "2011-12-06", "Album", &[], "1")]));
    r["first-release-date"] = json!("2011-10-26");
    assert_eq!("El Camino", pick("Lonely Boy", "The Black Keys", 195_000, &json!({"recordings": [r]})).unwrap().album);
    assert!(on("1984-07-24", "Junkie XL").is_none());
    assert!(on("2016-04-15", "Junkie XL").is_some());
    assert!(on("1984-07-24", "George Michael").is_some());
}

#[test]
fn another_version_of_the_song_is_not_a_match() {
    let answer = |rec_title: &str, album: &str| json!({"recordings": [rec(rec_title, "Dr. Dre", 162_000, json!([rel("a", album, "1999", "Album", &[], "11")]))]});
    assert!(pick("The Next Episode", "Dr. Dre", 162_000, &answer("The Next Episode", "2001")).is_some());
    assert!(pick("The Next Episode", "Dr. Dre", 162_000, &answer("The Next Episode", "2001 Instrumental")).is_none());
    assert!(pick("The Next Episode", "Dr. Dre", 162_000, &answer("The Next Episode (instrumental)", "2001")).is_none());
    assert!(pick("The Next Episode (Instrumental)", "Dr. Dre", 162_000, &answer("The Next Episode (instrumental)", "2001")).is_some());
}

#[test]
fn several_albums_a_shared_record_or_a_late_one_are_doubtful() {
    let doubt = |first: &str, releases: Value| {
        let mut r = rec("Halo", "Beyoncé", 261_000, releases);
        r["first-release-date"] = json!(first);
        pick("Halo", "Beyoncé", 261_000, &json!({"recordings": [r]})).unwrap().doubt
    };
    let a = || rel("a", "One", "2008-01-05", "Album", &[], "1");
    let other = |title: &str| rel("b", title, "2008-06-01", "Album", &[], "2");
    assert_eq!(None, doubt("2008", json!([a()])));
    assert_eq!(None, doubt("2008", json!([a(), other("One (Deluxe)")])));
    assert_eq!(Some("also on “Two” the same year".to_string()), doubt("2008", json!([a(), other("Two")])));
    assert_eq!(None, doubt("2007", json!([a()])));
    assert_eq!(Some("the song first came out in 2001".to_string()), doubt("2001", json!([a()])));
    let mut split = a();
    split["artist-credit"] = json!([{"name": "Beyoncé"}, {"name": "Someone"}]);
    assert_eq!(Some("a record by Beyoncé, Someone".to_string()), doubt("2008", json!([split])));
}

/// `cases.json`: MusicBrainz's real answers for songs that once got a wrong record (shortened),
/// then one made-up answer per rule. The Android tests run the same file (`AlbumMatchTest.kt`),
/// so the two apps cannot drift apart.
fn cases() -> Vec<(Song, Value, Value, Value)> {
    let cases: Vec<Value> = serde_json::from_str(include_str!("cases.json")).unwrap();
    cases
        .into_iter()
        .map(|c| {
            let s = song(c["title"].as_str().unwrap(), c["artist"].as_str().unwrap(), c["duration_ms"].as_i64().unwrap());
            // The search by length, then every edition of what it found.
            let mut near = c.clone();
            near["recordings"].as_array_mut().unwrap().retain(|r| r["length"].as_i64().is_some_and(|l| (l - s.duration_ms).abs() <= MAX_LENGTH_GAP_MS));
            let details = if c["alone"] == true { Value::Null } else { c.clone() };
            (s, near, details, c["want"].clone())
        })
        .collect()
}

#[test]
fn the_shared_cases() {
    let all = cases();
    for (s, near, details, want) in &all {
        let got = choose(s, near, details);
        let Some(album) = want["album"].as_str() else {
            assert!(got.is_none(), "{}: {got:?}", s.title);
            continue;
        };
        let f = got.unwrap_or_else(|| panic!("{} by {}: nothing", s.title, s.artist));
        let is = json!({"album": want["album"], "year": f.year, "track": f.track_no, "doubt": f.doubt});
        assert!(f.album.contains(album) && is == *want, "{}: {f:?}, wanted {want}", s.title);
    }
    assert!(all.len() > 35);
}

#[test]
fn a_length_announced_a_little_wrong_gives_the_same_record() {
    let never = || true; // Asking again would give an error.
    for (s, near, details, _) in cases() {
        for off in [-2_000, -700, 1_500] {
            let announced = Song { duration_ms: s.duration_ms + off, ..s.clone() };
            let a = Asked { more: detail_clause(&s, &near), answer: near.clone(), details: details.clone(), song: announced };
            assert_eq!(Ok(choose(&s, &near, &details)), settle(a, &s, &never), "{}", s.title);
        }
    }
    let (s, near, details, _) = cases().remove(0);
    let far = Asked { more: None, answer: near, details, song: Song { duration_ms: s.duration_ms + 2_001, ..s.clone() } };
    assert!(settle(far, &s, &never).is_err(), "too far off: MusicBrainz is asked again");
}

#[test]
fn a_correction_after_a_download_is_known_to_the_sync_but_not_undone_with_the_last_fix() {
    let dir = TempDir::new("fixmeta-auto");
    let data = dir.join("data");
    let files = library(&dir);
    let mut b = Batch::start(&data).unwrap();
    b.apply(&files[0], &Edit::from_found(Some("X"), None, None, None)).unwrap();
    b.finish();
    let mut b = Batch::start_auto(&data).unwrap();
    b.apply(&files[1], &Edit::from_found(Some("Y"), None, None, None)).unwrap();
    b.finish();
    assert_eq!(2, history(&data).len());
    assert_eq!(1, undo_last(&data).unwrap().0);
    assert_eq!(("", "Y"), (read_info(&files[0]).unwrap().album.as_str(), read_info(&files[1]).unwrap().album.as_str()));
    assert!(undo_last(&data).is_err());
}

/// Opt-in, READ-ONLY: what "Fix metadata" would propose for the library cached in the folder
/// MEDIADROP_FIX_DATA (a copy of the app's data). Writes the table to MEDIADROP_FIX_OUT, no file
/// of the library and no cover is touched. MusicBrainz's answers are kept in its "answers" folder:
/// a second run asks nothing again.
#[test]
#[ignore]
fn live_fixmeta_library_dry_run() {
    let data = PathBuf::from(std::env::var("MEDIADROP_FIX_DATA").unwrap());
    let lib = crate::scanner::load_cache(&data.join("library.json")).unwrap();
    let kept = data.join("answers");
    std::fs::create_dir_all(&kept).unwrap();
    *CACHE.lock().unwrap() = Some(kept);
    let mut tracks: Vec<_> = lib.tracks.values().collect();
    tracks.sort_by(|a, b| a.path.cmp(&b.path));
    let mut out = String::new();
    let refused = std::cell::Cell::new(0);
    for part in tracks.chunks(BATCH) {
        let songs: Vec<Song> = part.iter().map(|t| song(&t.title, &t.artist, t.duration_ms)).collect();
        let found = lookup_many(&songs, &|| false, &|n| refused.set(refused.get() + u32::from(n > 0)));
        for (i, t) in part.iter().enumerate() {
            let f = match &found {
                Ok(f) => f[i].as_ref().map_or("-".to_string(), |f| format!("{}\t{}\t{}\t{}", f.album, f.year.unwrap_or(0), f.track_no.unwrap_or(0), f.doubt.as_deref().unwrap_or("sure"))),
                Err(e) => format!("ERROR {e}"),
            };
            out += &format!("{}\t{}\t{}\t[{}]\t{f}\n", t.artist, t.title, t.duration_ms / 1000, t.album);
        }
        std::fs::write(std::env::var("MEDIADROP_FIX_OUT").unwrap(), &out).unwrap();
    }
    println!("{} songs, {} refusals", tracks.len(), refused.get());
}
