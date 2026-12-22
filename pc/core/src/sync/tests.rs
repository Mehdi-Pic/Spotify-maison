use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use serde_json::{json, Value};

use super::fake_phone::FakePhone;
use super::*;
use crate::model::Library;
use crate::playlists::UserPlaylists;
use crate::prefs::Prefs;
use crate::stats::Stats;

fn temp(name: &str) -> crate::storage::TempDir {
    crate::storage::TempDir::new(&format!("sync-{name}"))
}

fn put(root: &Path, rel: &str, len: usize, seed: u8) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, (0..len).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect::<Vec<_>>()).unwrap();
}

/// The PC side: its music folder, data and a recycle bin that keeps what it gets.
struct Pc {
    root: PathBuf,
    work: PathBuf,
    bin: PathBuf,
    prefs: Prefs,
    users: UserPlaylists,
    stats: Stats,
    log: Vec<String>,
}

impl Pc {
    fn new(dir: &Path) -> Pc {
        let root = dir.join("Music");
        std::fs::create_dir_all(&root).unwrap();
        Pc { root, work: dir.join("work"), bin: dir.join("bin"), prefs: Prefs::default(), users: UserPlaylists::in_memory(), stats: Stats::in_memory(), log: vec![] }
    }

    fn export(&self) -> Value {
        crate::backup::export(&self.prefs, &Library::default(), &self.users, &self.stats)
    }

    fn sync(&mut self, phone: &FakePhone) -> (Plan, Report) {
        let client = Client::new(phone.addr, &phone.code);
        client.hello().unwrap();
        let list = parse_files(&client.files().unwrap());
        let p = plan(&local_files(&self.root), &list, &[]);
        let r = run(&client, &self.root.clone(), &self.work.clone(), &p, self, &AtomicBool::new(false));
        (p, r)
    }
}

impl Hooks for Pc {
    fn progress(&mut self, text: &str, _: u64, _: u64) {
        self.log.push(text.to_string());
    }

    fn trash(&mut self, path: &Path) -> Result<(), String> {
        std::fs::create_dir_all(&self.bin).map_err(|e| e.to_string())?;
        std::fs::rename(path, self.bin.join(path.file_name().unwrap())).map_err(|e| e.to_string())
    }

    fn merge_state(&mut self, phone: &Value) -> Result<(Added, Value), String> {
        merge_into(phone, &mut self.prefs, &Library::default(), &mut self.users, &mut self.stats)
    }
}

fn names(root: &Path) -> Vec<String> {
    local_files(root).into_iter().map(|f| format!("{} {}", f.path, f.size)).collect()
}

#[test]
fn the_phone_is_found_by_udp_on_loopback() {
    let dir = temp("discover");
    let phone = FakePhone::start(&dir, "123456", 0).unwrap();
    let found = discover(&[phone.discovery], Duration::from_millis(800));
    assert_eq!(vec![Phone { addr: phone.addr, name: "Fake Phone".into() }], found);
    // Anything else gets no answer.
    assert_eq!(None, parse_reply("HELLO 1 x", phone.addr.ip()));
    assert_eq!(Some(SocketAddr::new("192.168.1.20".parse().unwrap(), PORT)), parse_address(" 192.168.1.20 "));
    assert_eq!(Some("10.0.0.2:5000".parse().unwrap()), parse_address("10.0.0.2:5000"));
    assert_eq!(None, parse_address("phone"));
}

#[test]
fn a_wrong_code_is_refused_with_403() {
    let dir = temp("code");
    let phone = FakePhone::start(&dir, "123456", 0).unwrap();
    put(&phone.root(), "a.mp3", 100, 1);
    let bad = Client::new(phone.addr, "654321");
    assert_eq!(Err(SyncError::WrongCode), bad.hello().map(|_| ()));
    assert_eq!(Err(SyncError::WrongCode), bad.files().map(|_| ()));
    assert!(phone.data.lock().unwrap().log.iter().any(|l| l.contains("wrong code")));
    let good = Client::new(phone.addr, " 123456 ");
    assert_eq!("MediaDrop Music", good.hello().unwrap()["app"]);
    // Nobody listening.
    let gone = Client::new("127.0.0.1:9".parse().unwrap(), "123456");
    assert!(matches!(gone.hello(), Err(SyncError::Unreachable(_))));
}

#[test]
fn files_go_both_ways_and_paths_on_both_sides_are_left_alone() {
    let dir = temp("files");
    let phone = FakePhone::start(&dir.join("phone"), "111111", 0).unwrap();
    let mut pc = Pc::new(&dir.join("pc"));
    put(&pc.root, "Rock/Only PC & Co + 1.mp3", 70_000, 1);
    put(&pc.root, "Both.mp3", 500, 2);
    put(&pc.root, "notes.txt", 10, 0);
    put(&pc.root, ".hidden/skip.mp3", 10, 0);
    put(&phone.root(), "Phone downloads/Été — only phone.m4a", 150_000, 3);
    // Same path (another case), another size: left alone.
    put(&phone.root(), "both.MP3", 400, 4);

    let (p, r) = pc.sync(&phone);
    assert_eq!(vec!["Rock/Only PC & Co + 1.mp3"], p.send.iter().map(|f| f.path.as_str()).collect::<Vec<_>>());
    assert_eq!(vec!["Phone downloads/Été — only phone.m4a"], p.fetch.iter().map(|f| f.path.as_str()).collect::<Vec<_>>());
    assert_eq!(1, p.same);
    assert_eq!(None, r.error);
    assert!(r.failed.is_empty(), "{:?}", r.failed);
    assert_eq!(names(&pc.root), names(&phone.root()).into_iter().map(|n| n.replace("both.MP3 400", "Both.mp3 500")).collect::<Vec<_>>());
    assert_eq!(
        std::fs::read(pc.root.join("Rock/Only PC & Co + 1.mp3")).unwrap(),
        std::fs::read(phone.root().join("Rock/Only PC & Co + 1.mp3")).unwrap()
    );
    assert_eq!(
        std::fs::read(pc.root.join("Phone downloads/Été — only phone.m4a")).unwrap(),
        std::fs::read(phone.root().join("Phone downloads/Été — only phone.m4a")).unwrap()
    );
    assert_eq!(1, phone.data.lock().unwrap().rescans);
    assert!(!pc.work.exists(), "the work folder is removed");

    // Sending again what the phone has at that size: the phone skips it (and keeps one copy).
    let client = Client::new(phone.addr, &phone.code);
    let local = pc.root.join("Rock/Only PC & Co + 1.mp3");
    assert_eq!(Ok(Sent::Skipped), client.send("Rock/Only PC & Co + 1.mp3", &local, &AtomicBool::new(false), &mut |_| {}));
    // Another size at a taken path: saved under a free name, like Downloader.save.
    assert_eq!(Ok(Sent::Saved("both (2).MP3".into())), client.send("both.MP3", &pc.root.join("Both.mp3"), &AtomicBool::new(false), &mut |_| {}));
    // Outside the music folder, or not a song: refused.
    assert!(matches!(client.send("../evil.mp3", &local, &AtomicBool::new(false), &mut |_| {}), Err(SyncError::Refused(400, _))));
    assert!(matches!(client.send("a.exe", &local, &AtomicBool::new(false), &mut |_| {}), Err(SyncError::Refused(400, _))));
    assert!(matches!(client.fetch("nope.mp3", &dir.join("x.part"), &AtomicBool::new(false), &mut |_| {}), Err(SyncError::Refused(404, _))));
    assert!(!dir.join("x.part").exists());
}

#[test]
fn deletions_from_the_phone_go_to_the_recycle_bin_then_are_acknowledged() {
    let dir = temp("deleted");
    let phone = FakePhone::start(&dir.join("phone"), "222222", 0).unwrap();
    let mut pc = Pc::new(&dir.join("pc"));
    put(&pc.root, "Rock/Gone.mp3", 300, 1);
    put(&pc.root, "Rock/Kept.mp3", 300, 2);
    put(&phone.root(), "Rock/Kept.mp3", 300, 2);
    put(&phone.root(), "Back.mp3", 300, 3);
    {
        let d = phone.data.lock().unwrap();
        d.record_deletion("Rock/Gone.mp3");
        d.record_deletion("Rock/Gone.mp3");
        d.record_deletion("Never on PC.mp3");
        // Deleted, then synced back to the phone: no longer a deletion.
        d.record_deletion("Back.mp3");
    }

    let (p, r) = pc.sync(&phone);
    assert_eq!(vec!["Rock/Gone.mp3"], p.trash);
    assert_eq!(vec!["Never on PC.mp3", "Back.mp3"], p.ack_only);
    assert!(p.send.is_empty(), "a song deleted on the phone is not sent back: {:?}", p.send);
    assert_eq!(vec!["Rock/Gone.mp3"], r.trashed);
    assert!(!pc.root.join("Rock/Gone.mp3").exists());
    assert!(pc.bin.join("Gone.mp3").exists(), "in the recycle bin, not deleted");
    assert!(pc.root.join("Back.mp3").exists(), "fetched");
    let log = std::fs::read_to_string(phone.data.lock().unwrap().deleted_log()).unwrap();
    assert_eq!("", log, "every deletion acknowledged");

    let (p2, _) = pc.sync(&phone);
    assert!(p2.is_empty(), "{p2:?}");
}

#[test]
fn a_deletion_that_cannot_be_applied_is_not_acknowledged() {
    let dir = temp("deleted-fail");
    let phone = FakePhone::start(&dir.join("phone"), "222222", 0).unwrap();
    let mut pc = Pc::new(&dir.join("pc"));
    put(&pc.root, "Locked.mp3", 300, 1);
    phone.data.lock().unwrap().record_deletion("Locked.mp3");
    // The bin is a file: moving into it fails.
    std::fs::write(&pc.bin, b"x").unwrap();
    let (_, r) = pc.sync(&phone);
    assert_eq!(1, r.failed.len());
    assert!(pc.root.join("Locked.mp3").exists());
    assert_eq!("Locked.mp3\n", std::fs::read_to_string(phone.data.lock().unwrap().deleted_log()).unwrap());
}

fn seed_state(prefs: &mut Prefs, users: &mut UserPlaylists, stats: &mut Stats, who: &str, t0: i64) {
    prefs.set_liked(vec![format!("{who} artist|song|200"), "shared|song|180".into()]);
    prefs.set_hidden(vec![format!("{who} hidden|x|100")]);
    users.create(&format!("{who} mix"), &[format!("{who} artist|song|200")]);
    stats.record(&format!("{who} artist|song|200"), 60_000, true, t0, t0 + 60_000);
    stats.close_open();
}

#[test]
fn likes_playlists_and_stats_merge_both_ways_and_a_second_sync_changes_nothing() {
    let dir = temp("state");
    let phone = FakePhone::start(&dir.join("phone"), "333333", 0).unwrap();
    let mut pc = Pc::new(&dir.join("pc"));
    seed_state(&mut pc.prefs, &mut pc.users, &mut pc.stats, "pc", 1_700_000_000_000);
    {
        let mut d = phone.data.lock().unwrap();
        let d = &mut *d;
        seed_state(&mut d.prefs, &mut d.users, &mut d.stats, "phone", 1_700_000_500_000);
    }
    let before_pc = pc.export();

    let (_, r) = pc.sync(&phone);
    assert_eq!(None, r.error);
    assert_eq!(Some(Added { liked: 1, hidden: 1, playlists: 1, listens: 1, ..Default::default() }), r.pc_gained);
    assert_eq!(Some(Added { liked: 1, hidden: 1, playlists: 1, listens: 1, ..Default::default() }), r.phone_gained);
    assert_eq!("1 liked song, 1 hidden song, 1 playlist, 1 listen", r.pc_gained.unwrap().describe());
    let phone_state = phone.data.lock().unwrap().export();
    assert_eq!(digest(&pc.export()), digest(&phone_state), "both sides end with the same");
    assert_eq!(3, pc.prefs.liked.len());
    assert_eq!(2, pc.users.all.len());
    assert_eq!(2, pc.stats.history_lines().len());
    assert_ne!(digest(&before_pc), digest(&pc.export()));

    let (p2, r2) = pc.sync(&phone);
    assert!(p2.is_empty());
    assert_eq!(Some(Added::default()), r2.pc_gained);
    assert_eq!(Some(Added::default()), r2.phone_gained);
    assert_eq!("nothing new", Added::default().describe());
    assert_eq!(digest(&phone_state), digest(&phone.data.lock().unwrap().export()));
    assert_eq!(digest(&phone_state), digest(&pc.export()));
}

#[test]
fn a_playlist_changed_on_both_sides_ends_as_the_last_change() {
    let dir = temp("state-conflict");
    let phone = FakePhone::start(&dir.join("phone"), "333333", 0).unwrap();
    let mut pc = Pc::new(&dir.join("pc"));
    let id = pc.users.create("Road", &["a|a|1".to_string()]);
    {
        let mut d = phone.data.lock().unwrap();
        d.users.set_lists(pc.users.lists());
        d.users.add(&id, &["phone|b|2".to_string()]);
    }
    // Later than the phone's change.
    std::thread::sleep(std::time::Duration::from_millis(5));
    pc.users.add(&id, &["pc|c|3".to_string()]);
    pc.sync(&phone);
    assert_eq!(vec!["a|a|1", "pc|c|3"], pc.users.get(&id).unwrap().keys);
    assert_eq!(digest(&pc.export()), digest(&phone.data.lock().unwrap().export()));

    // Then on the phone: its version wins.
    std::thread::sleep(std::time::Duration::from_millis(5));
    phone.data.lock().unwrap().users.rename(&id, "Trip");
    pc.sync(&phone);
    assert_eq!("Trip", pc.users.get(&id).unwrap().name);
}

#[test]
fn removals_carry_over_both_ways_and_stay_removed() {
    let dir = temp("state-removals");
    let phone = FakePhone::start(&dir.join("phone"), "333333", 0).unwrap();
    let mut pc = Pc::new(&dir.join("pc"));
    // Likes from before the times on both sides.
    pc.prefs.liked = ["a", "b", "c"].map(String::from).to_vec();
    phone.data.lock().unwrap().prefs.liked = ["a", "b", "d"].map(String::from).to_vec();
    pc.prefs.set_hidden(vec!["h".into()]);
    let id = pc.users.create("Road", &["a".to_string()]);
    let (_, r) = pc.sync(&phone);
    assert_eq!(0, r.pc_gained.unwrap().removed() + r.phone_gained.unwrap().removed(), "the first sync removes nothing");
    assert_eq!(4, pc.prefs.liked.len());

    // Removed on the phone: a like and the playlist. Removed on the PC: another like, a hidden song.
    {
        let mut d = phone.data.lock().unwrap();
        let left = d.prefs.liked.iter().filter(|k| *k != "a").cloned().collect();
        d.prefs.set_liked(left);
        d.users.delete(&id);
    }
    let left = pc.prefs.liked.iter().filter(|k| *k != "b").cloned().collect();
    pc.prefs.set_liked(left);
    pc.prefs.set_hidden(vec![]);
    let (_, r) = pc.sync(&phone);
    assert_eq!(Some(Added { unliked: 1, playlists_deleted: 1, ..Default::default() }), r.pc_gained);
    assert_eq!(Some(Added { unliked: 1, unhidden: 1, ..Default::default() }), r.phone_gained);
    assert_eq!("nothing new (removed: 1 like, 1 playlist)", r.pc_gained.unwrap().describe());
    let state = phone.data.lock().unwrap().export();
    assert_eq!(digest(&pc.export()), digest(&state));
    assert_eq!(json!({"liked": ["c", "d"], "hidden": []}), json!({"liked": digest(&state)["liked"], "hidden": state["hidden"]}));
    assert!(pc.users.all.is_empty());

    let (_, r) = pc.sync(&phone);
    assert_eq!((Some(Added::default()), Some(Added::default())), (r.pc_gained, r.phone_gained));
    // Liked again: it comes back on both sides.
    pc.prefs.set_liked(vec!["a".into(), "c".into(), "d".into()]);
    pc.sync(&phone);
    assert!(phone.data.lock().unwrap().prefs.liked.contains(&"a".to_string()));
}

#[test]
fn a_phone_from_before_the_times_keeps_what_the_pc_removed_and_brings_nothing_back() {
    let dir = temp("state-v1");
    let phone = FakePhone::start(&dir.join("phone"), "333333", 0).unwrap();
    phone.data.lock().unwrap().version_1 = true;
    let mut pc = Pc::new(&dir.join("pc"));
    pc.prefs.liked = vec!["a".into(), "b".into()];
    pc.sync(&phone);
    pc.prefs.set_liked(vec!["b".into()]);
    for _ in 0..2 {
        let (_, r) = pc.sync(&phone);
        assert_eq!(vec!["b"], pc.prefs.liked);
        assert_eq!(Some(Added::default()), r.phone_gained);
        assert!(r.state_note.unwrap().contains("update the phone app"));
    }
    assert_eq!(2, phone.data.lock().unwrap().prefs.liked.len());
}

#[test]
fn an_older_phone_app_still_syncs_files() {
    let dir = temp("old-app");
    let phone = FakePhone::start(&dir.join("phone"), "444444", 0).unwrap();
    phone.data.lock().unwrap().old_app = true;
    let mut pc = Pc::new(&dir.join("pc"));
    put(&phone.root(), "a.mp3", 100, 1);
    let (_, r) = pc.sync(&phone);
    assert_eq!(None, r.error);
    assert_eq!(vec!["a.mp3"], r.fetched);
    assert_eq!(None, r.pc_gained);
    assert!(r.state_note.unwrap().contains("too old"));
}

#[test]
fn a_connection_lost_mid_transfer_leaves_no_partial_file() {
    let dir = temp("cut");
    let phone = FakePhone::start(&dir.join("phone"), "555555", 0).unwrap();
    let mut pc = Pc::new(&dir.join("pc"));
    put(&phone.root(), "From phone.mp3", 200_000, 1);
    put(&pc.root, "From pc.mp3", 200_000, 2);
    {
        let mut d = phone.data.lock().unwrap();
        d.cut_download_after = Some(70_000);
        d.cut_upload_after = Some(70_000);
    }
    let (_, r) = pc.sync(&phone);
    assert_eq!(2, r.failed.len(), "{r:?}");
    assert!(r.failed[0].1.contains("Connection lost: stopped after 70000 of 200000 bytes"), "{:?}", r.failed);
    assert!(r.fetched.is_empty() && r.sent.is_empty());
    // Nothing half-written anywhere: not in the PC's music, nor in its work folder, nor on the phone.
    assert_eq!(vec!["From pc.mp3 200000"], names(&pc.root));
    assert!(!pc.work.exists());
    assert_eq!(vec!["From phone.mp3 200000"], names(&phone.root()));
    let cache = phone.data.lock().unwrap().cache_dir.clone();
    assert_eq!(0, std::fs::read_dir(cache).unwrap().count(), "the phone's temporary upload is removed");

    // The Wi-Fi is back: the next sync finishes the job.
    {
        let mut d = phone.data.lock().unwrap();
        d.cut_download_after = None;
        d.cut_upload_after = None;
    }
    let (_, r) = pc.sync(&phone);
    assert!(r.failed.is_empty());
    assert_eq!(names(&pc.root), names(&phone.root()));
}

#[test]
fn cancelling_stops_and_leaves_no_partial_file() {
    let dir = temp("cancel");
    let phone = FakePhone::start(&dir.join("phone"), "666666", 0).unwrap();
    let pc = Pc::new(&dir.join("pc"));
    put(&phone.root(), "Big.mp3", 3_000_000, 1);
    let client = Client::new(phone.addr, &phone.code);
    let cancel = AtomicBool::new(false);
    let tmp = dir.join("big.part");
    let r = client.fetch("Big.mp3", &tmp, &cancel, &mut |_| cancel.store(true, std::sync::atomic::Ordering::Relaxed));
    assert_eq!(Err(SyncError::Cancelled), r);
    assert!(!tmp.exists());
    assert!(names(&pc.root).is_empty());
}

#[test]
fn the_plan_matches_paths_without_case_and_keeps_pc_deletions_off() {
    let f = |p: &str| FileEntry { path: p.into(), size: 1 };
    let phone = PhoneList { files: vec![f("Rock/A.mp3"), f("Rock/Deleted here.mp3"), f("New.mp3")], deleted: vec![] };
    let p = plan(&[f("rock/a.mp3"), f("Only here.mp3")], &phone, &["rock/deleted HERE.mp3".into()]);
    assert_eq!(1, p.same);
    assert_eq!(vec![f("Only here.mp3")], p.send);
    assert_eq!(vec![f("New.mp3")], p.fetch);
    assert_eq!(vec!["Rock/Deleted here.mp3"], p.kept_off);
    assert_eq!(2, p.bytes());
}

#[test]
fn phone_paths_are_checked_before_use() {
    let root = Path::new("C:/M");
    assert_eq!(Ok(Path::new("C:/M").join("Rock").join("a.mp3")), local_path(root, "Rock/a.mp3"));
    for bad in ["../x.mp3", "/x.mp3", "a//b.mp3", "Rock/../../x.mp3", "C:/x.mp3", "a?.mp3", "dot./x.mp3", ""] {
        assert!(local_path(root, bad).is_err(), "{bad}");
    }
}

#[test]
fn the_pc_deletion_log_is_kept_until_the_phone_catches_up() {
    let dir = temp("pc-log");
    let root = dir.join("Music");
    record_pc_deletion(&dir, &root, &root.join("Rock").join("a.mp3"));
    record_pc_deletion(&dir, &root, &root.join("b.mp3"));
    record_pc_deletion(&dir, &root, Path::new("D:/elsewhere/c.mp3"));
    assert_eq!(vec!["Rock/a.mp3", "b.mp3"], read_pc_deleted(&dir));
    prune_pc_deleted(&dir, &PhoneList { files: vec![FileEntry { path: "rock/A.mp3".into(), size: 1 }], deleted: vec![] });
    assert_eq!(vec!["Rock/a.mp3"], read_pc_deleted(&dir));
}

#[test]
fn free_paths_never_overwrite() {
    let dir = temp("free");
    std::fs::write(dir.join("a.mp3"), b"1").unwrap();
    std::fs::write(dir.join("a (2).mp3"), b"1").unwrap();
    assert_eq!(dir.join("a (3).mp3"), free_path(&dir, "a.mp3"));
    assert_eq!(dir.join("b.mp3"), free_path(&dir, "b.mp3"));
}

#[test]
fn the_code_finds_the_phone_among_several() {
    let dir = temp("sync-find");
    let a = FakePhone::start(&dir.join("a"), "111111", 0).unwrap();
    let b = FakePhone::start(&dir.join("b"), "222222", 0).unwrap();
    let both = [a.addr, b.addr];
    let (client, name) = find_by_code(&both, "222222").unwrap();
    assert_eq!((b.addr, "Fake Phone"), (client.addr, name.as_str()));
    assert_eq!(a.addr, find_by_code(&both, "111111").unwrap().0.addr);
    // Every phone refused it: the code is wrong.
    assert_eq!(Some(SyncError::WrongCode), find_by_code(&both, "333333").err());
    // Nothing to try, or nothing answering.
    assert!(matches!(find_by_code(&[], "111111"), Err(SyncError::Unreachable(_))));
    a.stop();
    b.stop();
    assert!(matches!(find_by_code(&both, "111111"), Err(SyncError::Unreachable(_) | SyncError::Broken(_))));
}

#[test]
fn discovery_on_the_home_network_reaches_a_given_address() {
    let dir = temp("sync-discover-lan");
    let phone = FakePhone::start(&dir, "123456", 0).unwrap();
    // The fake phone answers on 127.0.0.1: given as the address used last time.
    let found = discover_lan(&[phone.discovery], Duration::from_millis(800));
    assert!(found.iter().any(|p| p.addr == phone.addr), "{found:?}");
    phone.stop();
}

#[test]
fn pairing_then_a_sync_asked_for_by_the_phone() {
    use super::pair;
    let dir = temp("sync-pair");
    let phone = FakePhone::start(&dir, "123456", 0).unwrap();
    let by_code = Client::new(phone.addr, "123456");
    // Not paired: the button does nothing.
    assert!(!phone.request_sync());
    // Pairing needs the code.
    let (token, pc_id) = pair::new_secrets(None);
    assert_eq!(Err(SyncError::WrongCode), Client::new(phone.addr, "000000").pair(&token, &pc_id, "MY-PC").map(|_| ()));
    let answer = by_code.pair(&token, &pc_id, "MY-PC").unwrap().unwrap();
    assert_eq!("fakephone-1", answer["phone_id"]);
    let pairing = pair::Pairing { token: token.clone(), pc_id: pc_id.clone(), pc_name: "MY-PC".into(), phone_id: "fakephone-1".into(), phone_name: "Fake Phone".into(), phone_addr: phone.addr.to_string() };

    // The PC's poll gets no answer until the button is pressed, and none for another PC id.
    let poll = |id: &str| ask_lan(&format!("{} {id}", pair::POLL), &[phone.discovery], Duration::from_millis(400));
    assert!(poll(&pc_id).iter().all(|(t, _)| !t.starts_with(pair::REQUEST)));
    assert!(phone.request_sync());
    assert!(poll("another-pc").iter().all(|(t, _)| !t.starts_with(pair::REQUEST)));
    let answers = poll(&pc_id);
    let (line, from) = answers.iter().find(|(t, _)| t.starts_with(pair::REQUEST)).unwrap().clone();
    let req = pair::parse_request(&line).unwrap();
    let mut seen = pair::Replays::default();
    assert_eq!(Ok(()), pair::verify(&req, &pairing, pair::now_ms(), &mut seen));
    // The same answer again starts nothing.
    assert_eq!(Err(pair::Refused::Replayed), pair::verify(&req, &pairing, pair::now_ms(), &mut seen));

    // The PC syncs without the code, proving the pairing for that request.
    let addr = SocketAddr::new(from.ip(), req.port);
    assert_eq!(phone.addr, addr);
    let paired = Client::paired(addr, pair::auth_value(&token, &req.nonce).unwrap());
    assert_eq!("Fake Phone", paired.hello().unwrap()["device"]);
    assert!(phone.data.lock().unwrap().request.is_none(), "answered: no more answers to polls");
    // Another nonce, or another token, is refused.
    assert_eq!(Err(SyncError::WrongCode), Client::paired(addr, pair::auth_value(&token, &pair::random_hex(16)).unwrap()).hello().map(|_| ()));
    assert_eq!(Err(SyncError::WrongCode), Client::paired(addr, pair::auth_value(&pair::random_hex(32), &req.nonce).unwrap()).hello().map(|_| ()));
    // Pairing again needs the code: the token alone cannot change it.
    assert_eq!(Err(SyncError::WrongCode), paired.pair(&pair::random_hex(32), "x", "y").map(|_| ()));
    // The summary reaches the phone's log.
    paired.done("Sync done: test.").unwrap();
    assert!(phone.data.lock().unwrap().log.iter().any(|l| l == "Sync done: test."));
    phone.stop();
}

#[test]
fn a_sync_from_the_phone_leaves_many_deletions_for_the_pc() {
    let dir = temp("unattended-trash");
    let phone = FakePhone::start(&dir.join("phone"), "123456", 0).unwrap();
    let mut pc = Pc::new(&dir.join("pc"));
    let n = pair::MAX_UNATTENDED_TRASH + 1;
    for i in 0..n {
        put(&pc.root, &format!("Rock/{i}.mp3"), 100, i as u8);
        phone.data.lock().unwrap().record_deletion(&format!("Rock/{i}.mp3"));
    }
    put(&phone.root(), "New/from phone.mp3", 300, 7);
    let client = Client::new(phone.addr, "123456");
    let list = parse_files(&client.files().unwrap());
    let p = pair::unattended(plan(&local_files(&pc.root), &list, &[]));
    assert!(p.trash.is_empty() && p.held_back.len() == n);
    let r = run(&client, &pc.root.clone(), &pc.work.clone(), &p, &mut pc, &AtomicBool::new(false));
    assert!(r.error.is_none() && r.trashed.is_empty() && r.fetched == vec!["New/from phone.mp3".to_string()], "{r:?}");
    // Nothing went to the recycle bin; the phone still lists the deletions for a sync from the PC.
    assert_eq!(n, local_files(&pc.root).iter().filter(|f| f.path.starts_with("Rock/")).count());
    assert_eq!(n, parse_files(&client.files().unwrap()).deleted.len());
    // Both sides say so.
    assert_eq!(n, r.held_back.len());
    assert!(r.summary().contains(&format!("{n} songs deleted on the phone not moved to the recycle bin")), "{}", r.summary());
    assert!(phone.data.lock().unwrap().log.iter().any(|l| l.contains("not moved to the recycle bin")));
    phone.stop();
}

// ---- Albums and covers fixed on the PC ---------------------------------------------------------

fn mp3(seed: u8) -> Vec<u8> {
    let mut v = Vec::new();
    for i in 0..190 {
        let mut frame = vec![seed.wrapping_add(i as u8); 417];
        frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
        v.extend(frame);
    }
    v
}

fn picture(shade: u8) -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(8, 8, image::Rgb([shade, 0, 0])))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg)
        .unwrap();
    out
}

fn add_song(root: &Path, rel: &str, title: &str, seed: u8) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, crate::download::id3::retag(&mp3(seed), title, "The Police", "", Some(&picture(10)))).unwrap();
    let old = std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    std::fs::File::options().write(true).open(&p).unwrap().set_modified(old).unwrap();
}

/// The bytes after the ID3v2 tag.
fn sound(p: &Path) -> Vec<u8> {
    let b = std::fs::read(p).unwrap();
    let n = if b.starts_with(b"ID3") { 10 + b[6..10].iter().fold(0usize, |n, x| n << 7 | *x as usize) } else { 0 };
    b[n..].to_vec()
}

struct Tags {
    pc: Pc,
    phone: FakePhone,
    data: PathBuf,
}

impl Tags {
    fn new(dir: &Path) -> Tags {
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        Tags { pc: Pc::new(&dir.join("pc")), phone: FakePhone::start(&dir.join("phone"), "777777", 0).unwrap(), data }
    }

    fn fix(&self, rel: &str, album: &str) {
        let mut b = crate::fixmeta::Batch::start(&self.data).unwrap();
        b.apply(&self.pc.root.join(rel), &crate::fixmeta::Edit::from_found(Some(album), Some(1978), Some(7), Some(&picture(200)))).unwrap();
        assert_eq!(1, b.finish());
        std::thread::sleep(Duration::from_millis(5)); // each fix has its own millisecond
    }

    fn sync(&mut self) -> (Plan, Report) {
        let client = Client::new(self.phone.addr, &self.phone.code);
        let list = parse_files(&client.files().unwrap());
        let local = local_files(&self.pc.root);
        let mut p = plan(&local, &list, &[]);
        p.tags = tags::plan_tags(tags::revisions(&self.data, &self.pc.root), &self.pc.root, &local, &list, client.get_tags().unwrap().as_ref());
        let (root, work) = (self.pc.root.clone(), self.pc.work.clone());
        let r = run(&client, &root, &work, &p, &mut self.pc, &AtomicBool::new(false));
        assert_eq!(None, r.error);
        (p, r)
    }

    fn on_phone(&self, rel: &str) -> PathBuf {
        self.phone.root().join(rel)
    }

    fn album(&self, rel: &str) -> String {
        crate::fixmeta::read_info(&self.on_phone(rel)).unwrap().album
    }
}

#[test]
fn a_fix_reaches_the_phone_once_as_tags_only_and_an_undo_puts_the_file_back() {
    let dir = temp("tags");
    let mut t = Tags::new(&dir);
    let rel = "Rock/Roxanne & Co + 1.mp3";
    add_song(&t.pc.root, rel, "Roxanne", 1);
    add_song(&t.phone.root(), rel, "Roxanne", 1);
    let file = t.on_phone(rel);
    let (before, mtime, key) = (std::fs::read(&file).unwrap(), file.metadata().unwrap().modified().unwrap(), crate::scanner::identity(&file));

    let (p, _) = t.sync();
    assert_eq!(tags::TagPlan::default(), p.tags, "nothing fixed, nothing to update");

    t.fix(rel, "Outlandos d'Amour");
    let (p, r) = t.sync();
    assert_eq!(1, p.tags.updates.len());
    assert_eq!("Outlandos d'Amour, 1978", p.tags.updates[0].what);
    assert!(!p.is_empty() && p.send.is_empty() && p.bytes() == 0, "no song is sent");
    assert_eq!(vec![rel], r.tagged);
    assert!(r.summary().contains("album and cover updated on the phone for 1 song"), "{}", r.summary());
    let info = crate::fixmeta::read_info(&file).unwrap();
    assert_eq!(("Outlandos d'Amour", Some(1978), Some(7), Some(picture(200))), (info.album.as_str(), info.year, info.track_no, info.cover));
    assert_eq!(sound(&t.pc.root.join(rel)), sound(&file));
    assert_eq!(mp3(1), sound(&file), "the sound is byte for byte the same");
    assert_eq!((key.clone(), mtime), (crate::scanner::identity(&file), file.metadata().unwrap().modified().unwrap()));

    let (p, r) = t.sync();
    assert!(p.is_empty() && r.tagged.is_empty(), "once is enough: {p:?}");

    // A second fix, then its undo: back to the first one. Then the first is undone.
    t.fix(rel, "Greatest Hits");
    t.sync();
    assert_eq!("Greatest Hits", t.album(rel));
    crate::fixmeta::undo_last(&t.data).unwrap();
    t.sync();
    assert_eq!("Outlandos d'Amour", t.album(rel));
    crate::fixmeta::undo_last(&t.data).unwrap();
    let (p, r) = t.sync();
    assert!(p.tags.updates[0].undo);
    assert_eq!(1, r.tagged.len());
    assert_eq!(before, std::fs::read(&file).unwrap(), "the phone's own old file");
    assert!(t.sync().0.is_empty());
}

#[test]
fn songs_from_either_side_take_part() {
    let dir = temp("tags-both");
    let mut t = Tags::new(&dir);
    // Downloaded on the phone, copied here, fixed here, back on the phone.
    add_song(&t.phone.root(), "Phone downloads/New.mp3", "New", 3);
    t.sync();
    t.fix("Phone downloads/New.mp3", "Zenyatta");
    t.sync();
    assert_eq!("Zenyatta", t.album("Phone downloads/New.mp3"));
    // Fixed before its first trip: sent whole, noted by the phone, undone later.
    add_song(&t.pc.root, "Here.mp3", "Here", 4);
    t.fix("Here.mp3", "Synchronicity");
    let (p, r) = t.sync();
    assert_eq!((1, 0, 1), (p.send.len(), p.tags.updates.len(), p.tags.known.len()));
    assert!(r.tagged.is_empty(), "the song came with its tags");
    assert!(t.sync().0.is_empty());
    crate::fixmeta::undo_last(&t.data).unwrap();
    t.sync();
    let info = crate::fixmeta::read_info(&t.on_phone("Here.mp3")).unwrap();
    assert_eq!(("", None, None), (info.album.as_str(), info.year, info.track_no));
    assert_eq!(Some(picture(10)), info.cover);
}

#[test]
fn songs_that_cannot_change_now_wait_on_the_phone() {
    let dir = temp("tags-wait");
    let mut t = Tags::new(&dir);
    for (i, rel) in ["cable.mp3", "playing.mp3", "free.mp3"].into_iter().enumerate() {
        add_song(&t.pc.root, rel, rel, i as u8);
        add_song(&t.phone.root(), rel, rel, i as u8);
        t.fix(rel, "Regatta");
    }
    {
        let mut d = t.phone.data.lock().unwrap();
        d.not_ours = vec!["cable.mp3".into()];
        d.playing = Some("playing.mp3".into());
    }
    let (_, r) = t.sync();
    assert_eq!((vec!["free.mp3".to_string()], 2), (r.tagged.clone(), r.tags_waiting));
    assert!(r.failed.is_empty() && r.tags_failed.is_empty());
    assert!(r.summary().contains("2 songs waiting on the phone"), "{}", r.summary());
    assert_eq!("", t.album("cable.mp3"));
    // Not sent again while they wait.
    let (p, r) = t.sync();
    assert_eq!((0, 2), (p.tags.updates.len(), r.tags_waiting));
    // Undone here before the phone could: it just drops it.
    crate::fixmeta::undo_last(&t.data).unwrap(); // free.mp3
    crate::fixmeta::undo_last(&t.data).unwrap(); // playing.mp3
    t.sync();
    assert_eq!(1, t.phone.data.lock().unwrap().apply_waiting());
    assert_eq!(("Regatta", "", ""), (t.album("cable.mp3").as_str(), t.album("playing.mp3").as_str(), t.album("free.mp3").as_str()));
    assert!(t.sync().0.is_empty());
}

#[test]
fn another_song_or_an_old_phone_app_is_left_alone() {
    let dir = temp("tags-old");
    let mut t = Tags::new(&dir);
    add_song(&t.pc.root, "a.mp3", "Roxanne", 1);
    add_song(&t.phone.root(), "a.mp3", "Another song", 2);
    let before = std::fs::read(t.on_phone("a.mp3")).unwrap();
    t.fix("a.mp3", "Outlandos d'Amour");
    t.phone.data.lock().unwrap().no_tags = true;
    let (p, r) = t.sync();
    assert_eq!((0, 1), (p.tags.updates.len(), r.tags_old_app));
    assert!(r.summary().contains("update the phone app"), "{}", r.summary());
    assert!(r.pc_gained.is_some(), "the rest of the sync is done");
    t.phone.data.lock().unwrap().no_tags = false;
    let (_, r) = t.sync();
    assert_eq!("the phone has another song under this name", r.tags_failed[0].1);
    assert_eq!(before, std::fs::read(t.on_phone("a.mp3")).unwrap());
}
