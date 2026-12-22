//! The play queue, with the semantics of the Android player (ExoPlayer timeline + the queue edits
//! of `playback/PlaybackService.kt`): a list of items (file paths; the same file may be queued
//! twice), the current item, a shuffle order, a repeat mode.

use std::collections::HashSet;

use serde_json::{json, Value};

/// Same numbers as ExoPlayer's REPEAT_MODE_* (saved in `queue.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Off = 0,
    One = 1,
    All = 2,
}

impl Repeat {
    pub fn from_i64(v: i64) -> Repeat {
        match v {
            1 => Repeat::One,
            2 => Repeat::All,
            _ => Repeat::Off,
        }
    }

    /// Off -> All -> One -> Off, like the player bar button.
    pub fn cycle(self) -> Repeat {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueItem {
    /// Identity of this queue entry (two entries of one file differ).
    pub id: u64,
    pub path: String,
}

/// What the player must do after a queue change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Nothing: the current item plays on.
    None,
    /// Load and play the (new) current item from the start.
    PlayCurrent,
    /// Restart the current item from the start.
    Restart,
    /// The queue is over (or empty): stop.
    Stop,
}

#[derive(Debug, Clone, Default)]
pub struct Queue {
    items: Vec<QueueItem>,
    current: usize,
    pub shuffle: bool,
    /// Shuffle order: every item index once.
    order: Vec<usize>,
    pub repeat: Repeat,
    /// Id of the playlist the queue was started from ("" when none).
    pub from: String,
    /// The last item finished with nothing after it (ExoPlayer's STATE_ENDED).
    pub ended: bool,
    /// Hidden songs that are playing: these exact entries leave the queue once they are no
    /// longer the current item.
    remove_after_current: Vec<u64>,
    next_id: u64,
}

impl Queue {
    pub fn new() -> Self {
        Queue::default()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn items(&self) -> &[QueueItem] {
        &self.items
    }

    pub fn paths(&self) -> Vec<String> {
        self.items.iter().map(|i| i.path.clone()).collect()
    }

    pub fn current_index(&self) -> Option<usize> {
        (!self.items.is_empty()).then_some(self.current)
    }

    pub fn current(&self) -> Option<&QueueItem> {
        self.items.get(self.current)
    }

    pub fn current_path(&self) -> Option<&str> {
        self.current().map(|i| i.path.as_str())
    }

    fn item(&mut self, path: &str) -> QueueItem {
        self.next_id += 1;
        QueueItem { id: self.next_id, path: path.to_string() }
    }

    /// Item indices in the order they play (the shuffle order when shuffle is on).
    pub fn play_order(&self) -> Vec<usize> {
        if self.shuffle { self.order.clone() } else { (0..self.items.len()).collect() }
    }

    pub fn shuffle_order(&self) -> &[usize] {
        &self.order
    }

    /// A new queue. `order`, used when shuffle is on, is the shuffle order with `start` first.
    /// `hidden`: a tapped hidden song plays first, once, then leaves the queue.
    pub fn set(&mut self, paths: &[String], start: usize, from: &str, order: Option<Vec<usize>>, hidden: &HashSet<String>) {
        self.items = paths.iter().map(|p| self.item_for(p)).collect();
        self.current = start.min(paths.len().saturating_sub(1));
        self.from = from.to_string();
        self.ended = false;
        self.remove_after_current.clear();
        self.order = match order {
            Some(o) if is_permutation(&o, paths.len()) => o,
            _ => (0..paths.len()).collect(),
        };
        if let Some(cur) = self.items.get(self.current)
            && hidden.contains(&cur.path)
        {
            self.remove_after_current.push(cur.id);
        }
    }

    fn item_for(&mut self, p: &str) -> QueueItem {
        self.item(p)
    }

    /// Shuffle turned on or off. On: `order` is the new shuffle order, current item first.
    pub fn set_shuffle(&mut self, on: bool, order: Option<Vec<usize>>) {
        self.shuffle = on;
        if on && let Some(o) = order.filter(|o| is_permutation(o, self.items.len())) {
            self.order = o;
        }
    }

    /// Replaces the shuffle order (it must hold every index once).
    pub fn set_order(&mut self, order: Vec<usize>) {
        if is_permutation(&order, self.items.len()) {
            self.order = order;
        }
    }

    fn next_in(&self, i: usize, repeat: Repeat) -> Option<usize> {
        let n = self.items.len();
        if n == 0 {
            return None;
        }
        if repeat == Repeat::One {
            return Some(i);
        }
        if self.shuffle {
            let pos = self.order.iter().position(|&x| x == i)?;
            if pos + 1 < n {
                Some(self.order[pos + 1])
            } else if repeat == Repeat::All {
                Some(self.order[0])
            } else {
                None
            }
        } else if i + 1 < n {
            Some(i + 1)
        } else if repeat == Repeat::All {
            Some(0)
        } else {
            None
        }
    }

    fn previous_in(&self, i: usize, repeat: Repeat) -> Option<usize> {
        let n = self.items.len();
        if n == 0 {
            return None;
        }
        if repeat == Repeat::One {
            return Some(i);
        }
        if self.shuffle {
            let pos = self.order.iter().position(|&x| x == i)?;
            if pos > 0 {
                Some(self.order[pos - 1])
            } else if repeat == Repeat::All {
                Some(self.order[n - 1])
            } else {
                None
            }
        } else if i > 0 {
            Some(i - 1)
        } else if repeat == Repeat::All {
            Some(n - 1)
        } else {
            None
        }
    }

    /// Repeat mode for the next/previous buttons: "one" acts as "off" (like ExoPlayer).
    fn nav_repeat(&self) -> Repeat {
        if self.repeat == Repeat::One { Repeat::Off } else { self.repeat }
    }

    /// The item after the current one when it ends by itself (None: the queue ends).
    pub fn auto_next_index(&self) -> Option<usize> {
        self.current_index().and_then(|c| self.next_in(c, self.repeat))
    }

    pub fn has_next(&self) -> bool {
        self.current_index().and_then(|c| self.next_in(c, self.nav_repeat())).is_some()
    }

    pub fn has_previous(&self) -> bool {
        self.current_index().and_then(|c| self.previous_in(c, self.nav_repeat())).is_some()
    }

    fn go_to(&mut self, idx: usize) -> Effect {
        self.current = idx;
        self.ended = false;
        self.drop_finished_hidden();
        Effect::PlayCurrent
    }

    /// The current item ended by itself.
    pub fn on_item_ended(&mut self) -> Effect {
        match self.auto_next_index() {
            Some(i) if Some(i) == self.current_index() && self.repeat == Repeat::One => Effect::Restart,
            Some(i) => self.go_to(i),
            None => {
                self.ended = true;
                Effect::Stop
            }
        }
    }

    /// Next button.
    pub fn skip_next(&mut self) -> Effect {
        match self.current_index().and_then(|c| self.next_in(c, self.nav_repeat())) {
            Some(i) => self.go_to(i),
            None => Effect::None,
        }
    }

    /// Previous button: back to the previous item in the first 3 seconds, else to the start.
    pub fn skip_previous(&mut self, position_ms: i64) -> Effect {
        if self.is_empty() {
            return Effect::None;
        }
        match self.current_index().and_then(|c| self.previous_in(c, self.nav_repeat())) {
            Some(i) if position_ms <= 3_000 => self.go_to(i),
            _ => {
                self.ended = false;
                Effect::Restart
            }
        }
    }

    /// Jumps to the item at `idx`.
    pub fn jump_to(&mut self, idx: usize) -> Effect {
        if idx >= self.items.len() {
            return Effect::None;
        }
        self.go_to(idx)
    }

    /// Upcoming items (index, path) in play order after the current one, repeat ignored.
    pub fn up_next(&self, limit: usize) -> Vec<(usize, String)> {
        let mut out = Vec::new();
        let Some(mut i) = self.current_index() else { return out };
        while let Some(n) = self.next_in(i, Repeat::Off) {
            if out.len() >= limit {
                break;
            }
            out.push((n, self.items[n].path.clone()));
            i = n;
        }
        out
    }

    /// Play next (`next`) or add to queue. With nothing to continue (empty or finished queue)
    /// the song plays now, alone. With shuffle on it is placed right after the current song
    /// (play next) or last (add to queue) in the shuffle order too.
    pub fn enqueue(&mut self, path: &str, next: bool) -> Effect {
        if self.items.is_empty() || self.ended {
            let item = self.item(path);
            self.items = vec![item];
            self.order = vec![0];
            self.current = 0;
            self.from.clear();
            self.ended = false;
            self.remove_after_current.clear();
            return Effect::PlayCurrent;
        }
        let idx = if next { self.current + 1 } else { self.items.len() };
        let item = self.item(path);
        self.items.insert(idx, item);
        if self.current >= idx {
            self.current += 1;
        }
        let mut order: Vec<usize> = self.order.iter().map(|&i| if i >= idx { i + 1 } else { i }).collect();
        if self.shuffle {
            let pos = if next { order.iter().position(|&i| i == self.current).map(|p| p + 1).unwrap_or(0) } else { order.len() };
            order.insert(pos.min(order.len()), idx);
        } else {
            order.push(idx);
        }
        self.order = order;
        Effect::None
    }

    /// Removes the item at `idx`. Returns true when it was the current item.
    fn remove_at(&mut self, idx: usize) -> bool {
        let was_current = idx == self.current;
        let id = self.items[idx].id;
        self.items.remove(idx);
        self.remove_after_current.retain(|x| *x != id);
        self.order = self.order.iter().filter(|&&i| i != idx).map(|&i| if i > idx { i - 1 } else { i }).collect();
        if self.current > idx {
            self.current -= 1;
        }
        if self.current >= self.items.len() {
            self.current = self.items.len().saturating_sub(1);
        }
        was_current
    }

    fn current_pos_in_order(&self) -> Option<(Vec<usize>, usize)> {
        let order = self.play_order();
        let c = order.iter().position(|&i| i == self.current)?;
        Some((order, c))
    }

    /// Moves the song at `from` to `to`; both count from the song after the current one.
    pub fn move_upcoming(&mut self, from: usize, to: usize) -> bool {
        let Some((order, c)) = self.current_pos_in_order() else { return false };
        let a = c + 1 + from;
        let b = c + 1 + to;
        if a >= order.len() || b >= order.len() || a == b {
            return a == b;
        }
        if !self.shuffle {
            // Move the item itself (indices = play positions).
            let item = self.items.remove(a);
            self.items.insert(b, item);
            // Keep the (unused) shuffle order a valid permutation.
            self.order = (0..self.items.len()).collect();
        } else {
            let mut l = order;
            let x = l.remove(a);
            l.insert(b, x);
            self.order = l;
        }
        true
    }

    pub fn remove_upcoming(&mut self, pos: usize) -> bool {
        let Some((order, c)) = self.current_pos_in_order() else { return false };
        let Some(&idx) = order.get(c + 1 + pos) else { return false };
        self.remove_at(idx);
        true
    }

    pub fn clear_upcoming(&mut self) {
        let Some((order, c)) = self.current_pos_in_order() else { return };
        let mut rest: Vec<usize> = order[c + 1..].to_vec();
        rest.sort_unstable_by(|a, b| b.cmp(a));
        for i in rest {
            self.remove_at(i);
        }
    }

    /// A deleted file goes out of the queue now, skipping ahead first when it is playing.
    pub fn remove_path(&mut self, path: &str) -> Effect {
        let ids: Vec<u64> = self.items.iter().filter(|i| i.path == path).map(|i| i.id).collect();
        self.remove_after_current.retain(|x| !ids.contains(x));
        let mut effect = Effect::None;
        if self.current_path() == Some(path) && self.has_next() {
            effect = self.skip_next();
        }
        let mut removed_current = false;
        for i in (0..self.items.len()).rev() {
            if self.items[i].path == path {
                removed_current |= self.remove_at(i);
            }
        }
        if self.items.is_empty() {
            self.ended = false;
            return Effect::Stop;
        }
        if removed_current {
            // Nothing came after it: what is now current waits, stopped.
            return Effect::Stop;
        }
        effect
    }

    /// Newly hidden songs leave the queue; the one playing stays until it ends or is skipped.
    pub fn on_hidden_changed(&mut self, before: &HashSet<String>, hidden: &HashSet<String>) {
        let ids: Vec<u64> = self.items.iter().filter(|i| hidden.contains(&i.path)).map(|i| i.id).collect();
        self.remove_after_current.retain(|x| ids.contains(x));
        let added: HashSet<&String> = hidden.difference(before).collect();
        if added.is_empty() {
            return;
        }
        for i in (0..self.items.len()).rev() {
            if i != self.current && added.contains(&self.items[i].path) {
                self.remove_at(i);
            }
        }
        if let Some(cur) = self.current().cloned()
            && added.contains(&cur.path)
            && !self.remove_after_current.contains(&cur.id)
        {
            self.remove_after_current.push(cur.id);
        }
    }

    fn drop_finished_hidden(&mut self) {
        let cur = self.current().map(|c| c.id);
        let drop: Vec<u64> = self.remove_after_current.iter().copied().filter(|x| Some(*x) != cur).collect();
        if drop.is_empty() {
            return;
        }
        self.remove_after_current.retain(|x| Some(*x) == cur);
        for i in (0..self.items.len()).rev() {
            if i != self.current && drop.contains(&self.items[i].id) {
                self.remove_at(i);
            }
        }
    }

    // ---- Saved queue (`queue.json`, same JSON as Android) -----------------------------------

    pub fn to_json(&self, position_ms: i64) -> Value {
        json!({
            "ids": self.paths(),
            "index": self.current,
            "pos": position_ms.max(0),
            "shuffle": self.shuffle,
            "repeat": self.repeat as i64,
            "order": if self.shuffle { self.order.clone() } else { (0..self.items.len()).collect() },
            "from": format!("mediadrop:from:{}", self.from),
        })
    }

    /// Puts a saved queue back. Files that are gone (`exists` false) are left out; with the
    /// same items as saved, the same shuffle order. Returns the start position (ms), or None.
    pub fn restore(&mut self, v: &Value, exists: &dyn Fn(&str) -> bool, fresh_order: &dyn Fn(&[String], usize) -> Vec<usize>) -> Option<i64> {
        let ids: Vec<String> = v.get("ids")?.as_array()?.iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
        let kept: Vec<usize> = (0..ids.len()).filter(|&i| exists(&ids[i])).collect();
        if kept.is_empty() {
            return None;
        }
        let old_index = v.get("index").and_then(Value::as_i64).unwrap_or(0) as usize;
        let found = kept.iter().position(|&i| i == old_index);
        let index = found.unwrap_or(0);
        let pos = if found.is_some() { v.get("pos").and_then(Value::as_i64).unwrap_or(0) } else { 0 };
        let paths: Vec<String> = kept.iter().map(|&i| ids[i].clone()).collect();
        let from = v.get("from").and_then(Value::as_str).unwrap_or("");
        let from = from.strip_prefix("mediadrop:from:").unwrap_or(from).to_string();
        self.set(&paths, index, &from, None, &HashSet::new());
        self.repeat = Repeat::from_i64(v.get("repeat").and_then(Value::as_i64).unwrap_or(0));
        self.shuffle = v.get("shuffle").and_then(Value::as_bool).unwrap_or(false);
        if self.shuffle {
            let order: Option<Vec<usize>> = v
                .get("order")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_u64().map(|u| u as usize)).collect());
            match order {
                Some(o) if kept.len() == ids.len() && o.len() == ids.len() && is_permutation(&o, ids.len()) => self.order = o,
                _ => self.order = fresh_order(&paths, index),
            }
        }
        Some(pos)
    }
}

fn is_permutation(o: &[usize], n: usize) -> bool {
    if o.len() != n {
        return false;
    }
    let mut seen = vec![false; n];
    for &i in o {
        if i >= n || seen[i] {
            return false;
        }
        seen[i] = true;
    }
    true
}

#[cfg(test)]
mod tests;
