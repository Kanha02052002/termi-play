//! What plays next. Two parts: songs the user added, which play first, and the list they started, which then carries on.
use crate::model::{List, Track};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const UNDO_STEPS: usize = 50;
const HISTORY: usize = 200;
/// Where a list of similar songs says it is from.
pub const SIMILAR: &str = "similar";
/// The same of a list that was made from a description. It takes the place of the list before in one step that can be undone.
pub const DESCRIBED: &str = "described";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub uid: u64,
    pub track: Track,
}

/// The list that is playing, its order (shuffled or not) and the place in that order.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Context {
    pub list: Arc<List>,
    pub order: Arc<Vec<u32>>,
    pub pos: usize,
}

#[derive(Clone, Debug)]
pub struct Played {
    pub track: Track,
    context: Option<(Arc<List>, u32)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    Song,
    List,
}

/// How a picked song changes the queue, once it really starts.
#[derive(Clone, Debug)]
enum How {
    Added(u64),
    Context(u32),
    Forward,
    Back,
    List(Arc<List>, u32),
    Single,
}

/// A song chosen to play. The queue does not move until `commit`, so a song that fails to start changes nothing.
#[derive(Clone, Debug)]
pub struct Pick {
    pub track: Track,
    how: How,
}

impl Pick {
    /// The list that was chosen with this song.
    pub fn list(&self) -> Option<&Arc<List>> {
        if let How::List(l, _) = &self.how { Some(l) } else { None }
    }

    /// The added song this is.
    pub fn uid(&self) -> Option<u64> {
        if let How::Added(u) = self.how { Some(u) } else { None }
    }
}

#[derive(Clone)]
struct Before {
    uid: u64,
    added: Vec<Entry>,
    context: Option<Context>,
    history: Vec<Played>,
    forward: Vec<Played>,
    now: Option<Played>,
}

enum Undo {
    Add(u64),
    /// Songs that were added together.
    Many(Vec<u64>),
    Remove(usize, Entry),
    Clear(Vec<Entry>),
    Jump(Box<Before>),
}

/// What an undo did. `Replay` means this song should play again.
#[derive(Debug, PartialEq)]
pub enum Undone {
    Nothing,
    Done(String),
    Replay(Track),
}

#[derive(Default)]
pub struct Queue {
    pub added: Vec<Entry>,
    pub context: Option<Context>,
    pub now: Option<Played>,
    pub shuffle: bool,
    pub repeat: Repeat,
    history: Vec<Played>,
    forward: Vec<Played>,
    /// Each step with its number.
    undo: Vec<(u64, Undo)>,
    steps: u64,
    uid: u64,
    seed: u64,
}

impl Queue {
    pub fn new(seed: u64) -> Queue {
        Queue { seed: seed | 1, ..Queue::default() }
    }

    pub fn playing(&self) -> Option<&Track> {
        self.now.as_ref().map(|p| &p.track)
    }

    /// The playing list starts again after its last song. Similar songs don't: more of them follow.
    pub fn loops(&self) -> bool {
        self.repeat == Repeat::List && self.context.as_ref().is_some_and(|c| c.list.from != SIMILAR)
    }

    /// Songs left behind by going back, soonest first.
    pub fn returning(&self) -> impl Iterator<Item = &Track> {
        self.forward.iter().rev().map(|p| &p.track)
    }

    /// The rest of the playing list: (place in the list, song).
    pub fn upcoming(&self) -> impl Iterator<Item = (u32, &Track)> {
        self.context.iter().flat_map(|c| c.order.iter().skip(c.pos + 1).map(|&i| (i, &c.list.tracks[i as usize])))
    }

    // ---- choosing ----

    pub fn pick_in_list(&self, list: &Arc<List>, index: usize) -> Option<Pick> {
        Some(Pick { track: list.tracks.get(index)?.clone(), how: How::List(list.clone(), index as u32) })
    }

    /// Playing this takes the place of a whole list, and undo brings that back.
    pub fn replaces(&self, p: &Pick) -> bool {
        matches!(&p.how, How::List(l, _) if l.from == DESCRIBED && !self.context.as_ref().is_some_and(|c| Arc::ptr_eq(&c.list, l))) && self.now.is_some()
    }

    pub fn pick_single(&self, track: &Track) -> Pick {
        Pick { track: track.clone(), how: How::Single }
    }

    pub fn pick_added(&self, uid: u64) -> Option<Pick> {
        self.added.iter().find(|e| e.uid == uid).map(|e| Pick { track: e.track.clone(), how: How::Added(uid) })
    }

    pub fn pick_upcoming(&self, index: u32) -> Option<Pick> {
        let c = self.context.as_ref()?;
        Some(Pick { track: c.list.tracks.get(index as usize)?.clone(), how: How::Context(index) })
    }

    /// The one rule for what plays next. The screen's "Next" line and the player both use it.
    pub fn next(&self, failed: &dyn Fn(&Track) -> bool) -> Option<Pick> {
        if let Some(p) = self.forward.last().filter(|p| !failed(&p.track)) {
            return Some(Pick { track: p.track.clone(), how: How::Forward });
        }
        if let Some(e) = self.added.iter().find(|e| !failed(&e.track)) {
            return Some(Pick { track: e.track.clone(), how: How::Added(e.uid) });
        }
        if let Some((i, t)) = self.upcoming().find(|(_, t)| !failed(t)) {
            return Some(Pick { track: t.clone(), how: How::Context(i) });
        }
        let c = self.context.as_ref().filter(|_| self.loops())?;
        c.order.iter().map(|&i| (i, &c.list.tracks[i as usize])).find(|(_, t)| !failed(t)).map(|(i, t)| Pick { track: t.clone(), how: How::Context(i) })
    }

    pub fn back(&self) -> Option<Pick> {
        self.history.last().map(|p| Pick { track: p.track.clone(), how: How::Back })
    }

    /// The first song of the last list, to start it again when everything has played.
    pub fn restart(&self) -> Option<Pick> {
        self.pick_upcoming(*self.context.as_ref()?.order.first()?)
    }

    // ---- moving ----

    /// The picked song has started. Returns how many songs of the list were skipped.
    pub fn commit(&mut self, pick: Pick) -> usize {
        let before = Before { uid: self.uid, added: self.added.clone(), context: self.context.clone(), history: self.history.clone(), forward: self.forward.clone(), now: self.now.clone() };
        let (mut skipped, replaces) = (0, self.replaces(&pick));
        let left = self.now.take();
        match pick.how {
            How::Back => {
                let Some(p) = self.history.pop() else {
                    self.now = left;
                    return 0;
                };
                self.place(&p);
                // Going back by one in the same list needs no reminder: next returns there anyway.
                let follows = left.as_ref().is_some_and(|l| {
                    self.forward.is_empty() && self.added.is_empty() && l.context.is_some() && self.upcoming().next().is_some_and(|(i, _)| l.context.as_ref().is_some_and(|(_, j)| i == *j))
                });
                if let Some(l) = left.filter(|_| !follows) {
                    self.forward.push(l);
                }
                self.now = Some(p);
                return 0;
            }
            How::Forward => {
                if let Some(p) = self.forward.pop() {
                    self.place(&p);
                    self.now = Some(p);
                }
            }
            How::Added(uid) => {
                self.forward.clear();
                self.added.retain(|e| e.uid != uid);
                self.now = Some(Played { track: pick.track, context: self.here() });
            }
            How::Single => {
                self.forward.clear();
                self.now = Some(Played { track: pick.track, context: self.here() });
            }
            How::List(list, i) => {
                self.forward.clear();
                let order = Arc::new((0..list.tracks.len() as u32).collect());
                self.context = Some(Context { list, order, pos: i as usize });
                if self.shuffle {
                    self.mix();
                }
                self.now = Some(Played { track: pick.track, context: self.here() });
                if replaces {
                    self.remember(Undo::Jump(Box::new(before)));
                }
            }
            How::Context(i) => {
                self.forward.clear();
                if let Some(c) = &mut self.context {
                    let to = c.order.iter().position(|&x| x == i).unwrap_or(c.pos);
                    skipped = to.saturating_sub(c.pos + 1);
                    c.pos = to;
                }
                self.now = Some(Played { track: pick.track, context: self.here() });
                if skipped > 0 {
                    self.remember(Undo::Jump(Box::new(before)));
                }
            }
        }
        if let Some(l) = left {
            self.history.push(l);
            if self.history.len() > HISTORY {
                self.history.remove(0);
            }
        }
        skipped
    }

    fn here(&self) -> Option<(Arc<List>, u32)> {
        self.context.as_ref().and_then(|c| Some((c.list.clone(), *c.order.get(c.pos)?)))
    }

    /// Put the list back to where a played song was.
    fn place(&mut self, p: &Played) {
        let Some((list, i)) = &p.context else { return };
        match &mut self.context {
            Some(c) if Arc::ptr_eq(&c.list, list) => c.pos = c.order.iter().position(|x| x == i).unwrap_or(c.pos),
            _ => {
                self.context = Some(Context { list: list.clone(), order: Arc::new((0..list.tracks.len() as u32).collect()), pos: *i as usize });
                if self.shuffle {
                    self.mix();
                }
            }
        }
    }

    // ---- editing ----

    pub fn add(&mut self, track: &Track, first: bool) -> u64 {
        self.uid += 1;
        let e = Entry { uid: self.uid, track: track.clone() };
        if first { self.added.insert(0, e) } else { self.added.push(e) }
        self.remember(Undo::Add(self.uid));
        self.uid
    }

    /// A song that the user didn't add here: undo leaves it alone and keeps its steps for what the user did.
    pub fn put(&mut self, track: &Track, first: bool) -> u64 {
        self.uid += 1;
        let e = Entry { uid: self.uid, track: track.clone() };
        if first { self.added.insert(0, e) } else { self.added.push(e) }
        self.uid
    }

    /// There is nothing to undo any more.
    pub fn forget_past(&mut self) {
        self.undo.clear();
    }

    /// Add these songs at the end, as one step.
    pub fn add_all(&mut self, tracks: &[Track]) {
        let from = self.uid + 1;
        self.added.extend(tracks.iter().zip(from..).map(|(t, uid)| Entry { uid, track: t.clone() }));
        self.uid += tracks.len() as u64;
        self.remember(Undo::Many((from..=self.uid).collect()));
    }

    pub fn remove(&mut self, uid: u64) -> Option<Track> {
        let at = self.added.iter().position(|e| e.uid == uid)?;
        let e = self.added.remove(at);
        let t = e.track.clone();
        self.remember(Undo::Remove(at, e));
        Some(t)
    }

    /// Move an added song up or down by one place.
    pub fn swap(&mut self, uid: u64, by: isize) -> bool {
        let Some(at) = self.added.iter().position(|e| e.uid == uid) else { return false };
        let Some(to) = at.checked_add_signed(by).filter(|&t| t < self.added.len()) else { return false };
        self.added.swap(at, to);
        true
    }

    /// Add a song before the added song at `at`, or at the end.
    pub fn add_at(&mut self, track: &Track, at: usize) -> u64 {
        let uid = self.add(track, false);
        self.move_to(uid, at);
        uid
    }

    /// Put an added song before the one that is at `at` now. False when that changes nothing.
    pub fn move_to(&mut self, uid: u64, at: usize) -> bool {
        let Some(i) = self.added.iter().position(|e| e.uid == uid) else { return false };
        let to = if at > i { at - 1 } else { at }.min(self.added.len() - 1);
        if to == i {
            return false;
        }
        let e = self.added.remove(i);
        self.added.insert(to, e);
        true
    }

    /// Go on with these songs after the one that is playing. Nothing that was still to come is lost: there was nothing.
    pub fn go_on(&mut self, name: &str, more: Vec<Track>) {
        let Some(now) = self.now.as_mut() else { return };
        let mut tracks = vec![now.track.clone()];
        tracks.extend(more);
        let order = Arc::new((0..tracks.len() as u32).collect());
        let list = Arc::new(List { from: SIMILAR.into(), name: name.into(), tracks });
        now.context = Some((list.clone(), 0));
        self.context = Some(Context { list, order, pos: 0 });
    }

    pub fn clear(&mut self) -> usize {
        let was = std::mem::take(&mut self.added);
        let n = was.len();
        if n > 0 {
            self.remember(Undo::Clear(was));
        }
        n
    }

    /// The same for a song that is about to start: it starts alone.
    pub fn forget_pick(&self, pick: &mut Pick, from: &str) {
        // Going back or forward names no song, only the last one there, and that may be another one now.
        let gone = match &pick.how {
            How::List(l, _) => l.from == from,
            How::Back => self.history.last().is_none_or(|p| p.track != pick.track),
            How::Forward => self.forward.last().is_none_or(|p| p.track != pick.track),
            _ => false,
        };
        if gone {
            pick.how = How::Single;
        }
    }

    /// Let go of every list from there. The playing song and those added one by one stay.
    pub fn forget(&mut self, from: &str) {
        let of = |p: &Played| p.context.as_ref().is_some_and(|c| c.0.from == from);
        if let Some(p) = self.now.as_mut().filter(|p| of(p)) {
            p.context = None;
        }
        self.context.take_if(|c| c.list.from == from);
        self.history.retain(|p| !of(p));
        self.forward.retain(|p| !of(p));
        self.undo.retain(|u| !matches!(&u.1, Undo::Jump(b) if b.context.as_ref().is_some_and(|c| c.list.from == from) || b.now.iter().chain(&b.history).chain(&b.forward).any(of)));
    }

    pub fn restore(&mut self, added: Vec<Entry>, context: Option<Context>, now: Option<Track>) {
        // A number that was used before would make an old step of undo take out the wrong song.
        self.uid = added.iter().map(|e| e.uid).max().unwrap_or(0).max(self.uid);
        self.added = added;
        self.context = context.filter(|c| c.pos < c.order.len() && c.order.iter().all(|&i| (i as usize) < c.list.tracks.len()));
        self.now = now.map(|track| Played { track, context: self.here() });
    }

    fn remember(&mut self, u: Undo) {
        self.steps += 1;
        self.undo.push((self.steps, u));
        if self.undo.len() > UNDO_STEPS {
            self.undo.remove(0);
        }
    }

    /// The number of the newest step.
    pub fn step(&self) -> u64 {
        self.steps
    }

    /// Only the newest steps are kept.
    pub fn can_undo(&self, step: u64) -> bool {
        self.undo.iter().any(|u| u.0 == step)
    }

    /// Each list that is kept here, once.
    pub fn lists(&self) -> Vec<&Arc<List>> {
        let mut all: Vec<&Arc<List>> = Vec::new();
        for l in self.context.iter().map(|c| &c.list).chain(self.now.iter().chain(&self.forward).chain(&self.history).filter_map(|p| Some(&p.context.as_ref()?.0))) {
            if !all.iter().any(|a| Arc::ptr_eq(a, l)) {
                all.push(l);
            }
        }
        all
    }

    pub fn undo(&mut self) -> Undone {
        // Nothing older is undone in its place without a word.
        let gone = |what: &str| Undone::Done(format!("{what} in the queue any more. Press u again for the step before."));
        match self.undo.pop().map(|u| u.1) {
            None => Undone::Nothing,
            Some(Undo::Add(uid)) => match self.added.iter().position(|e| e.uid == uid) {
                Some(i) => Undone::Done(format!("Took {} out of the queue.", self.added.remove(i).track.title)),
                // It has played since.
                None => gone("That song isn't"),
            },
            Some(Undo::Many(uids)) => {
                let was = self.added.len();
                self.added.retain(|e| uids.binary_search(&e.uid).is_err());
                match was - self.added.len() {
                    0 => gone("Those songs aren't"),
                    n => Undone::Done(format!("Took {n} song{} out of the queue.", if n == 1 { "" } else { "s" })),
                }
            }
            Some(Undo::Remove(at, e)) => {
                let m = format!("Put back {}.", e.track.title);
                self.added.insert(at.min(self.added.len()), e);
                Undone::Done(m)
            }
            Some(Undo::Clear(mut was)) => {
                let m = format!("Put back {} song{}.", was.len(), if was.len() == 1 { "" } else { "s" });
                was.append(&mut self.added);
                self.added = was;
                Undone::Done(m)
            }
            Some(Undo::Jump(b)) => {
                let mut b = *b;
                // What others put in since then stays.
                b.added.extend(self.added.iter().filter(|e| e.uid > b.uid).cloned());
                (self.added, self.context, self.history, self.forward, self.now) = (b.added, b.context, b.history, b.forward, b.now);
                self.playing().cloned().map_or(Undone::Nothing, Undone::Replay)
            }
        }
    }

    // ---- shuffle and repeat ----

    fn random(&mut self, n: usize) -> usize {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed % n as u64) as usize
    }

    /// The playing song first, then the others in a new order.
    fn mix(&mut self) {
        let Some(mut c) = self.context.take() else { return };
        let order = Arc::make_mut(&mut c.order);
        if c.pos < order.len() {
            order.swap(0, c.pos);
        }
        c.pos = 0;
        for i in (2..order.len()).rev() {
            let j = 1 + self.random(i);
            order.swap(i, j);
        }
        self.context = Some(c);
    }

    pub fn toggle_shuffle(&mut self) -> bool {
        self.shuffle = !self.shuffle;
        if self.shuffle {
            self.mix();
        } else if let Some(c) = &mut self.context {
            c.pos = c.order.get(c.pos).map_or(0, |&i| i as usize);
            c.order = Arc::new((0..c.list.tracks.len() as u32).collect());
        }
        self.shuffle
    }

    pub fn cycle_repeat(&mut self) -> Repeat {
        self.repeat = match self.repeat {
            Repeat::Off => Repeat::Song,
            Repeat::Song => Repeat::List,
            Repeat::List => Repeat::Off,
        };
        self.repeat
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Service;

    fn t(id: &str) -> Track {
        Track { service: Service::YouTube, id: id.into(), title: id.into(), artist: "x".into(), secs: 100, cover: None }
    }
    fn list(n: usize) -> Arc<List> {
        Arc::new(List { from: String::new(), name: "L".into(), tracks: (0..n).map(|i| t(&format!("s{i}"))).collect() })
    }
    fn go(q: &mut Queue) -> Option<String> {
        let p = q.next(&|_| false)?;
        q.commit(p);
        Some(q.playing()?.id.to_string())
    }
    fn back(q: &mut Queue) -> String {
        let p = q.back().unwrap();
        q.commit(p);
        q.playing().unwrap().id.to_string()
    }
    fn started(n: usize, at: usize) -> Queue {
        let mut q = Queue::new(7);
        let p = q.pick_in_list(&list(n), at).unwrap();
        q.commit(p);
        q
    }
    fn ids(q: &Queue) -> Vec<String> {
        q.added.iter().map(|e| e.track.id.to_string()).collect()
    }

    #[test]
    fn a_described_list_comes_and_goes_in_one_step() {
        let mut q = started(5, 2);
        q.add(&t("mine"), false);
        let new = Arc::new(List { from: DESCRIBED.into(), name: "calm".into(), tracks: vec![t("x"), t("y"), t("z")] });
        // Added together, gone together, also when one was played since.
        q.add_all(&new.tracks);
        assert_eq!(ids(&q), ["mine", "x", "y", "z"]);
        assert_eq!(q.undo(), Undone::Done("Took 3 songs out of the queue.".into()));
        assert_eq!(ids(&q), ["mine"]);
        q.add_all(&new.tracks[..1]);
        q.add_all(&[]);
        // Nothing is left of that step, and the one before isn't undone without a word.
        assert!(matches!(q.undo(), Undone::Done(m) if m.contains("in the queue any more")));
        assert_eq!(ids(&q), ["mine", "x"]);
        q.undo();
        assert_eq!(ids(&q), ["mine"]);
        // Played instead of the list before: undo brings that back.
        let p = q.pick_in_list(&new, 0).unwrap();
        assert!(q.replaces(&p));
        q.commit(p);
        let p = q.pick_in_list(&new, 1).unwrap();
        assert!(!q.replaces(&p), "it is this list already");
        q.commit(p);
        assert_eq!(q.playing().unwrap().id.as_ref(), "y");
        assert_eq!(q.undo(), Undone::Replay(t("s2")));
        assert_eq!((ids(&q), go(&mut q), go(&mut q)), (vec!["mine".to_string()], Some("mine".into()), Some("s3".into())));
        let empty = Queue::new(7);
        let p = empty.pick_in_list(&new, 0).unwrap();
        assert!(!empty.replaces(&p));
    }

    #[test]
    fn an_old_step_never_takes_out_a_newer_song() {
        let mut q = started(5, 2);
        q.add_all(&[t("x"), t("y")]);
        // Both are gone, and the queue is set up anew with the song that plays, as after a room.
        q.added.clear();
        q.restore(Vec::new(), None, Some(t("r")));
        q.put(&t("mine"), true);
        q.undo();
        assert_eq!(ids(&q), ["mine"]);
    }

    #[test]
    fn songs_are_put_where_they_are_dropped() {
        let mut q = Queue::new(1);
        let u: Vec<u64> = ["a", "b", "c"].iter().map(|i| q.add(&t(i), false)).collect();
        let now = |q: &Queue| q.added.iter().map(|e| e.track.id.to_string()).collect::<String>();
        assert!(q.move_to(u[0], 2) && now(&q) == "bac");
        assert!(q.move_to(u[2], 0) && now(&q) == "cba");
        assert!(q.move_to(u[2], 99) && now(&q) == "bac");
        assert!(!q.move_to(u[2], 3) && !q.move_to(u[2], 2) && !q.move_to(77, 0));
        q.add_at(&t("d"), 1);
        assert_eq!(now(&q), "bdac");
        q.undo();
        assert_eq!(now(&q), "bac");
    }

    #[test]
    fn similar_songs_follow_the_last_one() {
        let mut q = started(2, 1);
        assert!(q.next(&|_| false).is_none());
        q.go_on("Similar songs", vec![t("x"), t("y")]);
        assert_eq!(go(&mut q).as_deref(), Some("x"));
        assert_eq!(go(&mut q).as_deref(), Some("y"));
        assert_eq!(go(&mut q), None);
    }

    #[test]
    fn added_songs_play_before_the_list() {
        let mut q = started(5, 1);
        q.add(&t("a"), false);
        q.add(&t("b"), false);
        q.add(&t("c"), true);
        let order: Vec<_> = (0..5).map(|_| go(&mut q).unwrap()).collect();
        assert_eq!(order, ["c", "a", "b", "s2", "s3"]);
    }

    #[test]
    fn next_returns_to_the_song_left_by_going_back() {
        let mut q = started(5, 0);
        q.add(&t("a"), false);
        assert_eq!(go(&mut q).unwrap(), "a");
        assert_eq!(back(&mut q), "s0");
        assert_eq!(q.returning().count(), 1);
        assert_eq!(go(&mut q).unwrap(), "a");
        assert_eq!(go(&mut q).unwrap(), "s1");
        assert_eq!(back(&mut q), "a");
        assert_eq!(back(&mut q), "s0");
        assert_eq!(go(&mut q).unwrap(), "a");
        assert_eq!(go(&mut q).unwrap(), "s1");
    }

    #[test]
    fn going_back_within_a_list_adds_nothing() {
        let mut q = started(5, 0);
        go(&mut q);
        assert_eq!(back(&mut q), "s0");
        assert_eq!(q.returning().count(), 0);
        assert!(q.added.is_empty());
        assert_eq!(go(&mut q).unwrap(), "s1");
    }

    #[test]
    fn going_back_across_lists_restores_the_first_list() {
        let mut q = started(5, 2);
        let other = Arc::new(List { from: String::new(), name: "M".into(), tracks: vec![t("m0"), t("m1")] });
        let p = q.pick_in_list(&other, 0).unwrap();
        q.commit(p);
        assert_eq!(back(&mut q), "s2");
        assert_eq!(q.context.as_ref().unwrap().list.name, "L");
        assert_eq!(go(&mut q).unwrap(), "m0");
        assert_eq!(go(&mut q).unwrap(), "m1");
    }

    #[test]
    fn a_jump_counts_what_it_skips_and_can_be_undone() {
        let mut q = started(9, 0);
        q.add(&t("a"), false);
        let p = q.pick_upcoming(6).unwrap();
        assert_eq!(q.commit(p), 5);
        assert_eq!(ids(&q), ["a"]);
        assert_eq!(q.undo(), Undone::Replay(t("s0")));
        assert_eq!(q.context.as_ref().unwrap().pos, 0);
        assert!(q.back().is_none());
    }

    #[test]
    fn undo_reverses_steps_in_order() {
        let mut q = started(5, 0);
        q.add(&t("a"), false);
        q.add(&t("b"), false);
        let uid = q.added[0].uid;
        q.remove(uid);
        q.clear();
        assert!(q.added.is_empty());
        q.undo();
        assert_eq!(ids(&q), ["b"]);
        q.undo();
        assert_eq!(ids(&q), ["a", "b"]);
        q.undo();
        assert_eq!(ids(&q), ["a"]);
        q.undo();
        assert!(q.added.is_empty());
        assert_eq!(q.undo(), Undone::Nothing);
    }

    #[test]
    fn shuffle_keeps_the_song_and_plays_every_other_once() {
        let mut q = started(40, 10);
        q.add(&t("a"), false);
        q.add(&t("b"), false);
        assert!(q.toggle_shuffle());
        assert_eq!(ids(&q), ["a", "b"]);
        let mut seen: Vec<_> = (0..41).map(|_| go(&mut q).unwrap()).collect();
        assert!(go(&mut q).is_none());
        assert_eq!(seen[..2], ["a", "b"]);
        let list_part = seen.split_off(2);
        assert_ne!(list_part[0..5], ["s11", "s12", "s13", "s14", "s15"]);
        let mut sorted = list_part.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), 39);
        assert!(!list_part.contains(&"s10".to_string()));
    }

    #[test]
    fn shuffle_off_continues_from_the_playing_song() {
        let mut q = started(20, 3);
        q.toggle_shuffle();
        let now: usize = go(&mut q).unwrap()[1..].parse().unwrap();
        q.toggle_shuffle();
        if now + 1 < 20 {
            assert_eq!(go(&mut q).unwrap(), format!("s{}", now + 1));
        }
    }

    #[test]
    fn repeat_list_wraps_and_failed_songs_are_passed_over() {
        let mut q = started(3, 2);
        assert!(q.next(&|_| false).is_none());
        q.repeat = Repeat::List;
        assert_eq!(q.next(&|_| false).unwrap().track.id.as_ref(), "s0");
        assert_eq!(q.next(&|t| t.id.as_ref() == "s0").unwrap().track.id.as_ref(), "s1");
        assert!(q.next(&|_| true).is_none());
    }

    #[test]
    fn nothing_moves_until_commit() {
        let mut q = started(3, 0);
        q.add(&t("a"), false);
        let _ = q.next(&|_| false);
        assert_eq!(q.playing().unwrap().id.as_ref(), "s0");
        assert_eq!(ids(&q), ["a"]);
    }

    #[test]
    fn a_damaged_session_is_ignored() {
        let mut q = Queue::new(1);
        q.restore(vec![], Some(Context { list: list(2), order: Arc::new(vec![0, 9]), pos: 0 }), None);
        assert!(q.context.is_none());
    }
}
