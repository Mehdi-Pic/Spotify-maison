//! Checks a real phone's sync server from the PC, with the app's own client and planning code.
//! Read-only unless the command says otherwise; nothing here runs a sync.
//!
//! cargo run --manifest-path pc/Cargo.toml -p mediadrop-core --example phone_probe -- <command> …
//!   backup    <addr> <code> <folder>        GET /state, saved as a dated backup file
//!   discover                                UDP discovery, as the Sync page does it
//!   check     <addr> <code>                 wrong code, /hello, /files, /state (counts only)
//!   roundtrip <addr> <code> <mp3> <folder>  PUT to _synctest/ (only that folder), GET back, same-size skip
//!   state-noop <addr> <code>                POST the phone's own state back, compare before / after
//!   tags      <addr> <code> list | done | put <mp3> <name> | fix|undo <mp3> <name> <revision>
//!             albums and covers (`/tags`), in _synctest/ only: the tags of <mp3> for that song
//!   tagpc     <temp folder> fix <album> <cover.jpg> | undo | sync <addr> <code> | pair <addr> <code> | wait
//!             the PC side of the same, with the app's own fix, undo and sync, on the songs in
//!             <temp folder>/music/_synctest only: no other song, like or playlist is read or sent.
//!             `wait` answers the phone's “Sync with PC now” (after `pair`, which replaces its pairing)
//!   fake      <temp folder>                 a stand-in phone for 40 s (code 482913), to rehearse
//!   lww       <addr> <code> <temp data folder> pull|add|remove <song key>
//!             "the newest change wins", with one test like and one test playlist from a temporary
//!             PC profile that starts as the phone's own state; stops if anything else would change
//!   preview   <addr> <code> <data copy> <music root>  what a sync would do (data copy: never the real one)

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use mediadrop_core::sync::{self, http::Client, http::Sent, http::SyncError};
use serde_json::Value;

fn client(addr: &str, code: &str) -> Client {
    let addr = sync::parse_address(addr).unwrap_or_else(|| panic!("bad address {addr}"));
    Client::new(addr, code)
}

fn counts(state: &Value) -> String {
    let n = |k: &str| state[k].as_array().map_or(0, Vec::len);
    let hist = state["history"].as_array().map(Vec::len).or_else(|| state["history"].as_str().map(|s| s.lines().count())).unwrap_or(0);
    format!("format {}, liked {}, hidden {}, playlists {}, history {} lines", state["format"], n("liked"), n("hidden"), n("playlists"), hist)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| a.get(i).map(String::as_str).unwrap_or_else(|| panic!("missing argument {i}"));
    match arg(0) {
        "backup" => {
            let c = client(arg(1), arg(2));
            let state = c.get_state().expect("GET /state").expect("the phone has no /state");
            let dir = PathBuf::from(arg(3));
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join(format!("phone-state-{}.json", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S")));
            std::fs::write(&file, serde_json::to_string_pretty(&state).unwrap()).unwrap();
            println!("saved {} ({} bytes): {}", file.display(), std::fs::metadata(&file).unwrap().len(), counts(&state));
        }
        "discover" => {
            let targets = sync::broadcast_targets();
            println!("broadcast to: {targets:?}");
            let found = sync::discover(&targets, Duration::from_secs(3));
            println!("phones found: {found:?}");
        }
        "check" => {
            let c = client(arg(1), arg(2));
            let wrong = client(arg(1), "000000");
            match wrong.hello() {
                Err(SyncError::WrongCode) => println!("wrong code: refused (403) as expected"),
                other => println!("wrong code: UNEXPECTED {other:?}"),
            }
            println!("hello: {}", c.hello().expect("hello"));
            let files = sync::parse_files(&c.files().expect("files"));
            let mut exts = std::collections::BTreeMap::new();
            for f in &files.files {
                *exts.entry(f.path.rsplit('.').next().unwrap_or("").to_lowercase()).or_insert(0) += 1;
            }
            let bytes: u64 = files.files.iter().map(|f| f.size).sum();
            println!("files: {} ({:.1} MB) by extension {exts:?}; deletion log: {} entries", files.files.len(), bytes as f64 / 1e6, files.deleted.len());
            let state = c.get_state().expect("state").expect("no /state");
            println!("state: {}", counts(&state));
        }
        "roundtrip" => {
            let c = client(arg(1), arg(2));
            let mp3 = PathBuf::from(arg(3));
            let name = mp3.file_name().unwrap().to_string_lossy().into_owned();
            let rel = format!("_synctest/{name}");
            let cancel = AtomicBool::new(false);
            let sent = c.send(&rel, &mp3, &cancel, &mut |_| {}).expect("PUT");
            println!("PUT {rel}: {sent:?}");
            let back = Path::new(arg(4)).join("roundtrip.mp3");
            let n = c.fetch(&rel, &back, &cancel, &mut |_| {}).expect("GET");
            let same = std::fs::read(&mp3).unwrap() == std::fs::read(&back).unwrap();
            println!("GET {rel}: {n} bytes, identical to the original: {same}");
            let again = c.send(&rel, &mp3, &cancel, &mut |_| {}).expect("PUT again");
            println!("PUT again: {again:?} (expected Skipped)");
            assert!(same && again == Sent::Skipped);
            let files = sync::parse_files(&c.files().unwrap());
            println!("listed by /files: {}", files.files.iter().any(|f| f.path == rel));
            let _ = std::fs::remove_file(back);
        }
        "state-noop" => {
            let c = client(arg(1), arg(2));
            let before = c.get_state().unwrap().unwrap();
            let r = c.post_state(&before).expect("POST /state");
            let after = c.get_state().unwrap().unwrap();
            // "created" is the export time: it changes with every GET.
            let strip = |v: &Value| {
                let mut v = v.clone();
                v.as_object_mut().map(|o| o.remove("created"));
                v
            };
            let (before, after) = (strip(&before), strip(&after));
            println!("POST own state: {r}; state identical after (export time aside): {}", before == after);
            if before != after {
                println!("before: {}\nafter:  {}", counts(&before), counts(&after));
            }
        }
        "fake" => {
            let phone = sync::fake_phone::FakePhone::start(Path::new(arg(1)), "482913", 0).unwrap();
            {
                let mut d = phone.data.lock().unwrap();
                d.prefs.liked = vec!["real|one|100".into(), "real|two|200".into()];
                d.users.create("Real list", &["real|one|100".to_string()]);
            }
            println!("{}", phone.addr);
            std::thread::sleep(Duration::from_secs(40));
        }
        "tags" => tags(&client(arg(1), arg(2)), arg(3), &a[4..]),
        "tagpc" => tagpc(&a[1..]),
        "lww" => lww(&client(arg(1), arg(2)), Path::new(arg(3)), arg(4), arg(5)),
        "preview" => preview(&client(arg(1), arg(2)), Path::new(arg(3)), Path::new(arg(4))),
        other => panic!("unknown command {other}"),
    }
}

/// The Sync page's preview: the plan, and what merging the states would add on each side. Works
/// on a copy of the PC's data folder (merging changes it in memory; nothing is posted).
fn preview(c: &Client, data: &Path, root: &Path) {
    use mediadrop_core::{playlists::UserPlaylists, prefs::Prefs, scanner, stats::Stats};
    assert!(!data.starts_with(std::env::var("APPDATA").unwrap()), "use a copy of the data folder");
    let phone = sync::parse_files(&c.files().expect("files"));
    let local = sync::local_files(root);
    let plan = sync::plan(&local, &phone, &sync::read_pc_deleted(data));
    let show = |title: &str, list: Vec<&str>| {
        println!("{title}: {}", list.len());
        for p in list.iter().take(8) {
            println!("    {p}");
        }
    };
    println!("PC files {}, phone files {}, same on both sides {}", local.len(), phone.files.len(), plan.same);
    show("to the phone", plan.send.iter().map(|f| f.path.as_str()).collect());
    show("to the PC", plan.fetch.iter().map(|f| f.path.as_str()).collect());
    show("to the PC's recycle bin (deleted in the phone app)", plan.trash.iter().map(String::as_str).collect());
    show("deletions already gone from the PC (acknowledged only)", plan.ack_only.iter().map(String::as_str).collect());
    show("deleted on the PC, not copied back", plan.kept_off.iter().map(String::as_str).collect());
    println!("bytes to move: {:.1} MB", plan.bytes() as f64 / 1e6);

    // Same file in both lists under names that differ only slightly: a matching bug.
    let norm = |p: &str| p.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let fetch: std::collections::HashMap<String, &str> = plan.fetch.iter().map(|f| (norm(&f.path), f.path.as_str())).collect();
    let near: Vec<String> = plan.send.iter().filter_map(|f| fetch.get(&norm(&f.path)).map(|p| format!("{}  <->  {p}", f.path))).collect();
    println!("near-identical names on both lists: {}", near.len());
    for n in near.iter().take(10) {
        println!("    {n}");
    }
    let by_name = |l: &[sync::FileEntry]| -> std::collections::HashMap<String, String> {
        l.iter().map(|f| (f.path.rsplit('/').next().unwrap().to_lowercase(), f.path.clone())).collect()
    };
    let (pn, fn_) = (by_name(&plan.send), by_name(&plan.fetch));
    let moved: Vec<String> = pn.iter().filter_map(|(n, p)| fn_.get(n).map(|q| format!("{p}  <->  {q}"))).collect();
    println!("same file name in another folder on both lists: {}", moved.len());
    for m in moved.iter().take(10) {
        println!("    {m}");
    }

    let state = c.get_state().expect("state").expect("no /state");
    let mut prefs = Prefs::load(data);
    let lib = scanner::load_cache(&data.join("library.json")).expect("library.json in the data copy");
    let mut users = UserPlaylists::load(data);
    let mut stats = Stats::load(data);
    let (pc_gains, merged) = sync::merge_into(&state, &mut prefs, &lib, &mut users, &mut stats).expect("merge");
    let phone_gains = sync::added(&state, &merged);
    println!("state merge: the PC would gain {} ; the phone would gain {}", pc_gains.describe(), phone_gains.describe());
    println!("phone state: {}", counts(&state));
    println!("merged state: {}", counts(&merged));
}

/// The app's sync, for the test songs' albums and covers alone.
fn tag_sync(c: &Client, root: &Path, data: &Path) {
    struct Quiet;
    impl sync::Hooks for Quiet {
        fn progress(&mut self, text: &str, _: u64, _: u64) {
            println!("  {text}");
        }
        fn trash(&mut self, _: &Path) -> Result<(), String> {
            Err("never here".into())
        }
        fn merge_state(&mut self, _: &Value) -> Result<(sync::Added, Value), String> {
            Err("never here".into())
        }
    }
    let phone = sync::parse_files(&c.files().unwrap());
    let revs = sync::tags::revisions(data, root);
    let tags = sync::tags::plan_tags(revs, root, &sync::local_files(root), &phone, c.get_tags().unwrap().as_ref());
    let ours = |p: &str| p.starts_with("_synctest/");
    assert!(tags.updates.iter().all(|u| ours(&u.path)) && tags.known.is_empty(), "only test songs");
    println!("to update: {}, already waiting there: {}", tags.updates.len(), tags.waiting);
    let plan = sync::Plan { tags, ..Default::default() };
    let r = sync::run_files_only(c, root, &data.join("work"), &plan, &mut Quiet, &AtomicBool::new(false));
    println!("updated {:?}\nwaiting {}, failed {:?}, error {:?}\n{}", r.tagged, r.tags_waiting, r.tags_failed, r.error, r.summary());
}

fn tagpc(a: &[String]) {
    use mediadrop_core::{fixmeta, sync::pair};
    let (root, data) = (Path::new(&a[0]).join("music"), Path::new(&a[0]).join("data"));
    let songs = sync::local_files(&root);
    assert!(songs.iter().all(|f| f.path.starts_with("_synctest/")), "a temporary folder with test songs only");
    let secret = data.join("pairing.json");
    match a[1].as_str() {
        "fix" => {
            let cover = std::fs::read(&a[3]).unwrap();
            let mut b = fixmeta::Batch::start(&data).unwrap();
            for (i, f) in songs.iter().enumerate() {
                b.apply(&root.join(&f.path), &fixmeta::Edit::from_found(Some(&a[2]), Some(1999), Some(i as u32 + 1), Some(&cover))).unwrap();
            }
            println!("fixed here: {}", b.finish());
        }
        "undo" => println!("undone here: {:?}", fixmeta::undo_last(&data).unwrap()),
        "sync" => tag_sync(&client(&a[2], &a[3]), &root, &data),
        "pair" => {
            let (token, id) = pair::new_secrets(None);
            let v = client(&a[2], &a[3]).pair(&token, &id, &pair::pc_name()).unwrap().unwrap();
            let p = serde_json::json!({ "token": token, "pc_id": id, "phone_id": v["phone_id"] });
            std::fs::write(&secret, p.to_string()).unwrap();
            println!("paired");
        }
        "wait" => {
            let v: Value = serde_json::from_slice(&std::fs::read(&secret).unwrap()).unwrap();
            let text = |k: &str| v[k].as_str().unwrap().to_string();
            let p = pair::Pairing { token: text("token"), pc_id: text("pc_id"), phone_id: text("phone_id"), ..Default::default() };
            let mut seen = pair::Replays::default();
            for _ in 0..30 {
                for (line, from) in sync::ask_lan(&format!("{} {}", pair::POLL, p.pc_id), &[], Duration::from_millis(1200)) {
                    let Some(req) = pair::parse_request(&line) else { continue };
                    if let Err(e) = pair::verify(&req, &p, pair::now_ms(), &mut seen) {
                        println!("refused: {e:?}");
                        continue;
                    }
                    println!("the phone asked for a sync");
                    let c = Client::paired(std::net::SocketAddr::new(from.ip(), req.port), pair::auth_value(&p.token, &req.nonce).unwrap());
                    c.hello().unwrap();
                    return tag_sync(&c, &root, &data);
                }
            }
            println!("no request");
        }
        other => panic!("unknown step {other}"),
    }
}

fn tags(c: &Client, step: &str, a: &[String]) {
    // Only names, never a path out of the test folder.
    let rel = || {
        assert!(!a[1].contains(['/', '\\']), "a file name");
        format!("_synctest/{}", a[1])
    };
    match step {
        "list" => println!("{:?}", c.get_tags().unwrap()),
        "done" => c.done("Test of albums and covers").unwrap(),
        "put" => println!("{:?}", c.send(&rel(), Path::new(&a[0]), &AtomicBool::new(false), &mut |_| {})),
        "fix" | "undo" => {
            let body = sync::tags::body(Path::new(&a[0]), &a[2], step == "undo").unwrap();
            println!("{step} {}: {:?}", rel(), c.post_tags(&rel(), &body));
        }
        other => panic!("unknown step {other}"),
    }
}

const TEST_LIST: &str = "Synctest F5";

fn lww(c: &Client, data: &Path, step: &str, song: &str) {
    use mediadrop_core::{backup, model::Library, playlists::UserPlaylists, prefs::Prefs, stats::Stats};
    assert!(!data.starts_with(std::env::var("APPDATA").unwrap()), "use a temporary folder");
    std::fs::create_dir_all(data).unwrap();
    let (mut prefs, mut users, mut stats, lib) = (Prefs::load(data), UserPlaylists::load(data), Stats::load(data), Library::default());
    let phone = c.get_state().expect("state").expect("no /state");
    assert_eq!(2, phone["version"], "the phone app is too old");
    let (gained, _) = sync::merge_into(&phone, &mut prefs, &lib, &mut users, &mut stats).expect("merge");
    println!("phone: {}; the temporary PC gained {}", counts(&phone), gained.describe());
    match step {
        "pull" => {}
        "add" => {
            let mut liked = vec![song.to_string()];
            liked.extend(prefs.liked.iter().cloned());
            prefs.set_liked(liked);
            users.create(TEST_LIST, &[song.to_string()]);
        }
        "remove" => {
            prefs.set_liked(prefs.liked.iter().filter(|k| *k != song).cloned().collect());
            let ids: Vec<String> = users.all.iter().filter(|p| p.name == TEST_LIST).map(|p| p.id.clone()).collect();
            ids.iter().for_each(|id| users.delete(id));
        }
        other => panic!("unknown step {other}"),
    }
    let mine = backup::export(&prefs, &lib, &users, &stats);
    let change = sync::added(&phone, &mine);
    println!("the phone would gain {}", change.describe());
    let rest = |v: &Value| {
        let mut d = sync::digest(v);
        d["liked"].as_array_mut().unwrap().retain(|k| k != song);
        d["playlists"].as_array_mut().unwrap().retain(|p| p["name"] != TEST_LIST);
        d
    };
    assert_eq!(rest(&phone), rest(&mine), "STOP: something else than the test data would change");
    if step != "pull" {
        c.post_state(&mine).expect("POST /state");
        let after = c.get_state().unwrap().unwrap();
        assert_eq!(sync::digest(&mine), sync::digest(&after), "both sides end with the same");
        println!("posted; both sides the same: {}", counts(&after));
    }
    let has = |v: &Value| (v["liked"].as_array().unwrap().iter().any(|k| k == song), v["playlists"].as_array().unwrap().iter().any(|p| p["name"] == TEST_LIST));
    println!("(test like, test playlist) on the temporary PC: {:?}", has(&mine));
    prefs.save(data).unwrap();
}
