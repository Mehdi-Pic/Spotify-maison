//! The service-side queue edits of `QueueEditTest.kt`, on the queue model.
use super::*;
use crate::rng::Rng;
use crate::shuffle;

fn tracks(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("C:\\m\\{i}.mp3")).collect()
}

fn order_from(n: usize, start: usize, seed: u64) -> Vec<usize> {
    shuffle::plain(n, Some(start), &mut Rng::new(seed))
}

/// Paths in play order, starting with the current item.
fn play_order(q: &Queue) -> Vec<String> {
    let mut out = vec![q.current_path().unwrap().to_string()];
    out.extend(q.up_next(1000).into_iter().map(|(_, p)| p));
    out
}

fn start(t: &[String], shuffle: bool, start: usize) -> Queue {
    let mut q = Queue::new();
    q.shuffle = shuffle;
    q.set(t, start, "test", shuffle.then(|| order_from(t.len(), start, 7)), &HashSet::new());
    q
}

#[test]
fn play_next_and_add_to_queue_with_shuffle() {
    let t = tracks(10);
    let mut q = start(&t, true, 3);
    let before = play_order(&q);
    assert_eq!(t[3], before[0]);
    q.enqueue(&t[7], true);
    let after_next = play_order(&q);
    assert_eq!(before[0], after_next[0], "current unchanged");
    assert_eq!(t[7], after_next[1], "plays next");
    assert_eq!(before[1..], after_next[2..], "rest of the shuffle order kept");
    q.enqueue(&t[1], false);
    let after_add = play_order(&q);
    assert_eq!(&t[1], after_add.last().unwrap(), "added last");
    assert_eq!(after_next[..], after_add[..after_add.len() - 1]);
    assert_eq!(12, q.len());
}

#[test]
fn play_next_without_shuffle_and_empty_queue() {
    let t = tracks(10);
    let mut q = Queue::new();
    assert_eq!(Effect::PlayCurrent, q.enqueue(&t[5], true));
    assert_eq!(vec![t[5].clone()], q.paths(), "empty queue: plays it now");
    let mut q = start(&t, false, 2);
    assert_eq!(Effect::None, q.enqueue(&t[8], true));
    assert_eq!(t[8], q.paths()[3]);
    assert_eq!(Some(2), q.current_index());
}

#[test]
fn hiding_removes_from_queue_but_keeps_current_until_it_ends() {
    let t = tracks(10);
    let mut q = start(&t, true, 0);
    let before = play_order(&q);
    let other = before[4].clone();
    let current = before[0].clone();
    let mut hidden = HashSet::new();
    let h1: HashSet<String> = [other.clone()].into();
    q.on_hidden_changed(&hidden, &h1);
    hidden = h1;
    assert!(!q.paths().contains(&other), "hidden song left the queue");
    let expected: Vec<String> = before.iter().filter(|p| **p != other).cloned().collect();
    assert_eq!(expected, play_order(&q), "shuffle order kept");
    let h2: HashSet<String> = [other.clone(), current.clone()].into();
    q.on_hidden_changed(&hidden, &h2);
    assert!(q.paths().contains(&current), "playing song stays");
    assert_eq!(Some(current.as_str()), q.current_path());
    q.skip_next();
    assert!(!q.paths().contains(&current), "removed once skipped");
    assert_eq!(8, q.len());
}

#[test]
fn tapped_hidden_song_leaves_queue_after_it_but_explicit_copy_stays() {
    let t = tracks(10);
    let h = t[0].clone();
    let hidden: HashSet<String> = [h.clone()].into();
    let mut q = Queue::new();
    q.repeat = Repeat::All;
    q.set(&t[..4], 0, "test", None, &hidden);
    // The user explicitly adds the same (hidden) song at the end: that copy must stay.
    q.enqueue(&h, false);
    let mut want: Vec<String> = vec![h.clone()];
    want.extend(t[1..4].iter().cloned());
    want.push(h.clone());
    assert_eq!(want, q.paths());
    q.skip_next();
    let mut want: Vec<String> = t[1..4].to_vec();
    want.push(h.clone());
    assert_eq!(want, q.paths(), "tapped hidden copy gone, explicit copy kept");
}

#[test]
fn play_next_after_finished_shuffled_queue_plays_only_it() {
    let t = tracks(10);
    let mut q = start(&t, true, 0);
    let last = play_order(&q).last().unwrap().clone();
    let idx = q.paths().iter().position(|p| *p == last).unwrap();
    q.jump_to(idx);
    assert_eq!(Effect::Stop, q.on_item_ended());
    assert!(q.ended, "queue finished");
    q.enqueue(&t[5], true);
    assert_eq!(vec![t[5].clone()], play_order(&q), "plays it alone");
}

#[test]
fn remove_deleted_current_skips_to_next() {
    let t = tracks(10);
    let mut q = start(&t, true, 2);
    let order = play_order(&q);
    assert_eq!(Effect::PlayCurrent, q.remove_path(&order[0]));
    assert!(!q.paths().contains(&order[0]));
    assert_eq!(Some(order[1].as_str()), q.current_path(), "moved to the next song");
    assert_eq!(order[1..], play_order(&q)[..]);
}

#[test]
fn repeat_modes_and_previous() {
    let t = tracks(3);
    let mut q = start(&t, false, 2);
    assert_eq!(Effect::Stop, q.on_item_ended());
    let mut q = start(&t, false, 2);
    q.repeat = Repeat::All;
    assert_eq!(Effect::PlayCurrent, q.on_item_ended());
    assert_eq!(Some(0), q.current_index());
    q.repeat = Repeat::One;
    assert_eq!(Effect::Restart, q.on_item_ended());
    assert_eq!(Some(0), q.current_index());
    // Next with "repeat one" goes on to the next item.
    assert_eq!(Effect::PlayCurrent, q.skip_next());
    assert_eq!(Some(1), q.current_index());
    assert_eq!(Effect::Restart, q.skip_previous(10_000));
    assert_eq!(Effect::PlayCurrent, q.skip_previous(1_000));
    assert_eq!(Some(0), q.current_index());
    // First item, repeat one (navigates as off): back to its start.
    assert_eq!(Effect::Restart, q.skip_previous(0));
    q.repeat = Repeat::Off;
    q.jump_to(2);
    assert_eq!(Effect::None, q.skip_next());
}

#[test]
fn edit_upcoming() {
    let t = tracks(6);
    let mut q = start(&t, false, 1);
    assert!(q.move_upcoming(0, 2)); // 2 moves after 4
    assert_eq!(vec![&t[0], &t[1], &t[3], &t[4], &t[2], &t[5]], q.items().iter().map(|i| &i.path).collect::<Vec<_>>());
    assert!(q.remove_upcoming(1)); // removes t[4]
    assert_eq!(vec![t[3].clone(), t[2].clone(), t[5].clone()], q.up_next(10).into_iter().map(|x| x.1).collect::<Vec<_>>());
    q.clear_upcoming();
    assert_eq!(vec![t[0].clone(), t[1].clone()], q.paths());
    assert_eq!(Some(1), q.current_index());

    let mut q = start(&t, true, 0);
    let before = play_order(&q);
    assert!(q.move_upcoming(3, 0));
    let after = play_order(&q);
    assert_eq!(before[4], after[1]);
    assert_eq!(before[0], after[0]);
    assert!(!q.move_upcoming(9, 0));
}

#[test]
fn save_and_restore() {
    let t = tracks(5);
    let mut q = start(&t, true, 3);
    q.repeat = Repeat::All;
    let saved = q.to_json(42_000);
    let mut r = Queue::new();
    let pos = r.restore(&saved, &|_| true, &|p, s| order_from(p.len(), s, 1)).unwrap();
    assert_eq!(42_000, pos);
    assert_eq!(play_order(&q), play_order(&r));
    assert_eq!(Repeat::All, r.repeat);
    assert_eq!("test", r.from);
    // A file gone: fresh order from the current song, position kept.
    let mut r = Queue::new();
    let gone = t[0].clone();
    let pos = r.restore(&saved, &|p| p != gone, &|p, s| order_from(p.len(), s, 1)).unwrap();
    assert_eq!(42_000, pos);
    assert_eq!(4, r.len());
    assert_eq!(Some(t[3].as_str()), r.current_path());
    assert_eq!(r.current_index(), Some(r.shuffle_order()[0]));
    // The current file gone: first item, from the start.
    let mut r = Queue::new();
    let gone = t[3].clone();
    assert_eq!(Some(0), r.restore(&saved, &|p| p != gone, &|p, s| order_from(p.len(), s, 1)));
    assert_eq!(None, Queue::new().restore(&saved, &|_| false, &|p, s| order_from(p.len(), s, 1)));
}
