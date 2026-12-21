//! "The newest change wins" (last writer wins), for likes, hidden songs and playlists: what makes
//! an un-like or a deleted playlist carry over in a sync. Port of the phone's
//! `sync/StateMerge.kt`; both pass the cases of `lww_vectors.txt`.
//!
//! Every like and every playlist keeps the time it last changed, and every removal is remembered
//! with its time. Time 0 means "not known" (saved by an app from before the times): older than
//! anything, but never removed unless the other side really holds a removal.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

use crate::playlists::UserPlaylist;

/// Key or playlist id -> milliseconds.
pub type Times = BTreeMap<String, i64>;

/// Liked (or hidden) songs, most recent first, with when; and the ones removed, with when.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Marks {
    pub on: Vec<(String, i64)>,
    pub off: Times,
}

/// The app's playlists (each with its `modified` time) and the deleted ones.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lists {
    pub on: Vec<UserPlaylist>,
    pub off: Times,
}

fn merge_off(a: &Times, b: &Times) -> Times {
    let mut off = a.clone();
    for (k, t) in b {
        let e = off.entry(k.clone()).or_insert(*t);
        *e = (*e).max(*t);
    }
    off
}

/// A change made at `now` to something last changed at `last`: always after it, even when the
/// clock was set back.
fn after(now: i64, last: Option<i64>) -> i64 {
    last.map_or(now, |t| now.max(t + 1))
}

/// Both sides' marks together (a sync).
pub fn merge_marks(here: &Marks, there: &Marks) -> Marks {
    let mut on: Vec<(String, i64)> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for (k, t) in here.on.iter().chain(&there.on) {
        match at.get(k.as_str()) {
            Some(&i) => on[i].1 = on[i].1.max(*t),
            None => {
                at.insert(k, on.len());
                on.push((k.clone(), *t));
            }
        }
    }
    let mut off = merge_off(&here.off, &there.off);
    on.retain(|(k, t)| off.get(k).is_none_or(|o| t >= o));
    for (k, _) in &on {
        off.remove(k);
    }
    on.sort_by_key(|(_, t)| Reverse(*t));
    Marks { on, off }
}

/// The user's edit: `list` is what the marks are now. Dates what was added and removed.
pub fn change_marks(old: &Marks, list: &[String], now: i64) -> Marks {
    let had: HashMap<&str, i64> = old.on.iter().map(|(k, t)| (k.as_str(), *t)).collect();
    let mut off = old.off.clone();
    let mut on: Vec<(String, i64)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for k in list {
        if !seen.insert(k.as_str()) {
            continue;
        }
        let gone = off.remove(k);
        on.push((k.clone(), had.get(k.as_str()).copied().unwrap_or_else(|| after(now, gone))));
    }
    for (k, t) in &old.on {
        if !seen.contains(k.as_str()) {
            off.insert(k.clone(), after(now, Some(*t)));
        }
    }
    Marks { on, off }
}

/// A backup file restored by the user: only adds. What was removed here comes back as a new
/// change, so the next sync does not remove it again.
pub fn restore_marks(here: &Marks, file: &Marks, now: i64) -> Marks {
    let mut m = here.clone();
    for (k, t) in &file.on {
        if m.on.iter().any(|(h, _)| h == k) {
            continue;
        }
        let gone = m.off.remove(k);
        m.on.push((k.clone(), if gone.is_some() { after(now, gone) } else { *t }));
    }
    m
}

/// Both sides' playlists together (a sync): of each one, the version changed last, whole.
pub fn merge_lists(here: &Lists, there: &Lists) -> Lists {
    let mut on = here.on.clone();
    for q in &there.on {
        match on.iter_mut().find(|p| p.id == q.id) {
            Some(p) if q.modified >= p.modified => *p = q.clone(),
            Some(_) => {}
            None => on.push(q.clone()),
        }
    }
    let mut off = merge_off(&here.off, &there.off);
    on.retain(|p| off.get(&p.id).is_none_or(|o| p.modified >= *o));
    for p in &on {
        off.remove(&p.id);
    }
    Lists { on, off }
}

/// The user's edit: `list` is what the playlists are now. Dates the changed and the deleted ones.
pub fn change_lists(old: &Lists, list: Vec<UserPlaylist>, now: i64) -> Lists {
    let mut off = old.off.clone();
    let mut on = list;
    for p in &mut on {
        let gone = off.remove(&p.id);
        let was = old.on.iter().find(|o| o.id == p.id);
        p.modified = match was {
            Some(o) if o.name == p.name && o.keys == p.keys => o.modified,
            _ => after(now, was.map(|o| o.modified).or(gone)),
        };
    }
    for o in &old.on {
        if !on.iter().any(|p| p.id == o.id) {
            off.insert(o.id.clone(), after(now, Some(o.modified)));
        }
    }
    Lists { on, off }
}

/// A backup file restored by the user: its playlists come back as they are in it, the others stay.
pub fn restore_lists(here: &Lists, file: &Lists, now: i64) -> Lists {
    let mut l = here.clone();
    for q in &file.on {
        match l.on.iter_mut().find(|p| p.id == q.id) {
            Some(p) if p.name == q.name && p.keys == q.keys => {}
            Some(p) => *p = UserPlaylist { modified: after(now, Some(p.modified)), ..q.clone() },
            None => {
                let gone = l.off.remove(&q.id);
                let modified = if gone.is_some() { after(now, gone) } else { q.modified };
                l.on.push(UserPlaylist { modified, ..q.clone() });
            }
        }
    }
    l
}

fn moved(t: i64, by: i64) -> i64 {
    if t > 0 { (t + by).max(1) } else { t }
}

/// The other device's times brought to this device's clock.
pub fn shift_marks(m: &Marks, by: i64) -> Marks {
    Marks { on: m.on.iter().map(|(k, t)| (k.clone(), moved(*t, by))).collect(), off: shift_times(&m.off, by) }
}

pub fn shift_lists(l: &Lists, by: i64) -> Lists {
    Lists { on: l.on.iter().map(|p| UserPlaylist { modified: moved(p.modified, by), ..p.clone() }).collect(), off: shift_times(&l.off, by) }
}

fn shift_times(t: &Times, by: i64) -> Times {
    t.iter().map(|(k, t)| (k.clone(), moved(*t, by))).collect()
}

/// How far to move the times of a state exported at `created` (the other device's clock) and
/// received at `now`: 0 while the clocks agree within a minute.
pub fn clock_shift(created: i64, now: i64) -> i64 {
    if created > 0 && (now - created).abs() > 60_000 { now - created } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(s: &str, sep: char) -> Vec<(String, i64)> {
        s.split_whitespace().map(|w| w.split_once(sep).unwrap()).map(|(k, t)| (k.to_string(), t.parse().unwrap())).collect()
    }

    fn marks(s: &str) -> Marks {
        let (on, off) = s.split_once('|').unwrap_or((s, ""));
        Marks { on: times(on, '='), off: times(off, '=').into_iter().collect() }
    }

    fn lists(s: &str) -> Lists {
        let (on, off) = s.split_once('|').unwrap_or((s, ""));
        let one = |w: &str| {
            let f: Vec<&str> = w.split([':', '@']).collect();
            UserPlaylist { id: f[0].into(), modified: f[1].parse().unwrap(), name: f[2].into(), keys: f[3].split(',').filter(|k| !k.is_empty()).map(str::to_string).collect(), created: 0 }
        };
        Lists { on: on.split_whitespace().map(one).collect(), off: times(off, '@').into_iter().collect() }
    }

    #[test]
    fn shared_cases() {
        let mut n = 0;
        for block in include_str!("lww_vectors.txt").replace('\r', "").split("\ncase: ").skip(1) {
            let name = block.lines().next().unwrap();
            let field = |f: &str| block.lines().find_map(|l| l.strip_prefix(f)).unwrap_or("").trim().to_string();
            let (kind, op, now) = (field("kind:"), field("op:"), field("now:").parse::<i64>().unwrap_or(0));
            let (here, there, want) = (field("here:"), field("there:"), field("want:"));
            if kind == "marks" {
                let (h, t) = (marks(&here), marks(&there));
                let got = match op.as_str() {
                    "merge" => merge_marks(&h, &t),
                    "change" => change_marks(&h, &t.on.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(), now),
                    "restore" => restore_marks(&h, &t, now),
                    "shift" => shift_marks(&h, now),
                    _ => panic!("{name}: op {op}"),
                };
                assert_eq!(marks(&want), got, "{name}");
                if op == "merge" {
                    assert_eq!(got, merge_marks(&got, &t), "{name}: merging again changes nothing");
                    assert_eq!(got.off, merge_marks(&t, &got).off, "{name}: the other side ends the same");
                }
            } else {
                let (h, t) = (lists(&here), lists(&there));
                let got = match op.as_str() {
                    "merge" => merge_lists(&h, &t),
                    "change" => change_lists(&h, t.on, now),
                    "restore" => restore_lists(&h, &t, now),
                    _ => panic!("{name}: op {op}"),
                };
                assert_eq!(lists(&want), got, "{name}");
            }
            n += 1;
        }
        assert_eq!(21, n);
    }

    #[test]
    fn clocks_that_differ_are_brought_together() {
        assert_eq!(0, clock_shift(1_000_000, 1_030_000));
        assert_eq!(0, clock_shift(0, 5_000_000), "no export time");
        assert_eq!(-3_600_000, clock_shift(10_000_000, 6_400_000));
    }
}
