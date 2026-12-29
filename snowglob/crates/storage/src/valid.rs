//! Which of the two logs counts at a start, and whether it is as long as it was. No input or output here: `tree.rs` reads, this decides.
//!
//! What is on the disk about it, and in which order it gets there:
//! * Each log begins with its number, its generation. It is written whole, by two batches, before SUPER names it, and only when that is
//!   durable anything else follows. So a third batch proves that it was named. It is written at once, for the other log is written over only
//!   when it is there: until then the older place in SUPER may be all there is.
//! * SUPER has two places, written in turn, each with a higher `seq`. A place names a log and says up to which byte that log was durable
//!   when the place was written. It is written again soon after each commit, so it can lag behind the log, but never be ahead of it.
//!
//! Therefore a log that ends before the byte that SUPER says has lost something, and so has one that is older than SUPER says. A SUPER that
//! is itself older than the logs says too little, never something false.
//!
//! **What no start can see:** a whole directory as it was earlier; and a log that lacks only what came after the last note.

/// What a place in SUPER says.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Note {
    pub seq: u64,
    pub gen: u64,
    pub nonce: u64,
    /// The log was durable up to this byte.
    pub at: u64,
    /// Contents of states below this number were durable.
    pub mark: u64,
}
/// What a log says of itself with its first batches.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Head {
    pub gen: u64,
    pub nonce: u64,
    /// There is a third batch.
    pub third: bool,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Choice {
    pub gen: u64,
    pub nonce: u64,
    /// The log must reach this byte.
    pub at: u64,
    /// SUPER doesn't name it, but should.
    pub unnamed: bool,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// No place in SUPER can be read.
    NoNote,
    /// The log that SUPER names isn't there, and none that came after it.
    NoLog,
}

/// The one that was written last.
pub fn newest(notes: [Option<Note>; 2]) -> Option<Note> {
    match notes {
        [Some(a), Some(b)] => Some(if a.seq > b.seq { a } else { b }),
        [a, b] => a.or(b),
    }
}
/// `logs[i]` is what stands in `log-i`, if its beginning can be read. A log of generation `g` stands in `log-(g % 2)`.
pub fn choose(notes: [Option<Note>; 2], logs: [Option<Head>; 2]) -> Result<Choice, Why> {
    let n = newest(notes).ok_or(Why::NoNote)?;
    let of = |i: usize| logs[i].filter(|l| l.gen % 2 == i as u64);
    // One that SUPER doesn't name yet has nothing that the other lacks.
    let later = |l: &Head| l.gen > n.gen && l.third;
    let l = match (of(0).filter(later), of(1).filter(later)) {
        (Some(a), Some(b)) => Some(if a.gen > b.gen { a } else { b }),
        (a, b) => a.or(b),
    };
    if let Some(l) = l {
        return Ok(Choice { gen: l.gen, nonce: l.nonce, at: 0, unnamed: true });
    }
    let l = of((n.gen % 2) as usize).filter(|l| l.gen == n.gen && l.nonce == n.nonce).ok_or(Why::NoLog)?;
    Ok(Choice { gen: l.gen, nonce: l.nonce, at: n.at, unnamed: false })
}

/// How far the chosen log must reach, and below which number the contents of states were there: what SUPER says, or more, if `END` speaks of
/// this log. That file is written after each commit without a flush, so it may be old, but never ahead.
pub fn reached(c: &Choice, end: Option<Note>, mark: u64) -> (u64, u64) {
    match end.filter(|e| (e.gen, e.nonce) == (c.gen, c.nonce)) {
        Some(e) => (c.at.max(e.at), mark.max(e.mark)),
        None => (c.at, mark),
    }
}

/// The number of the next state after a start. `sure`: contents of states below were there, as the notes say. `free`: above all in the log, which
/// may have lost its last record, or was written anew without states that nobody has any more. A note stays on the disk until a later one
/// arrives, and `END` isn't flushed: one from before this start must not vouch for a state that is made after it.
pub fn next_state(sure: u64, free: u64) -> u64 {
    free.max(sure).max(1)
}

/// Holds for any answer of `choose`, whatever it was given: what it names stands in the file of that log, and is the one that SUPER means or one
/// that came after it.
#[cfg(any(test, kani))]
fn stands_there(notes: [Option<Note>; 2], logs: [Option<Head>; 2]) -> bool {
    let (Ok(c), Some(n)) = (choose(notes, logs), newest(notes)) else { return true };
    let there = logs[(c.gen % 2) as usize].is_some_and(|l| (l.gen, l.nonce) == (c.gen, c.nonce));
    there && if c.unnamed { c.gen > n.gen } else { (c.gen, c.nonce, c.at) == (n.gen, n.nonce, n.at) }
}

/// A disk as the store leaves it at any moment, and one thing on it that is as it was earlier, or can't be read. `pick(n)` gives a number below
/// `n`; the test goes through all of them, the proof takes any numbers at all.
#[cfg(any(test, kani))]
mod model {
    use super::*;

    pub struct Disk {
        pub notes: [Option<Note>; 2],
        /// What `END` says: anything up to all, of this log or an earlier one.
        pub end: Option<Note>,
        pub logs: [Option<Head>; 2],
        /// How long each log is.
        pub ends: [u64; 2],
        /// The log that has all that was acknowledged, and up to where that goes.
        pub gen: u64,
        pub told: u64,
        /// The log before has all of it as well: nothing was acknowledged since the switch.
        pub both: bool,
        /// Contents of states below this number are there, and nobody may say more.
        pub whole: u64,
    }
    fn nonce(gen: u64) -> u64 {
        gen ^ 0x5555
    }
    fn head(gen: u64, third: bool) -> Option<Head> {
        Some(Head { gen, nonce: nonce(gen), third })
    }
    /// What happened so far: `gen` is the last log that was named, `told` what it had durable, of which the last note says `noted`.
    pub fn disk(gen: u64, seq: u64, told: u64, noted: u64, whole: u64, mut pick: impl FnMut(u64) -> u64) -> Disk {
        let (here, other) = ((gen % 2) as usize, ((gen + 1) % 2) as usize);
        let third = pick(2) == 1;
        let place = (seq % 2) as usize;
        let mut d = Disk { notes: [None; 2], end: None, logs: [None; 2], ends: [0; 2], gen, told, both: false, whole };
        // Written later or earlier, they say all of it or less.
        let marks = [whole / 2, whole];
        let (first, second, last) = (marks[pick(2) as usize], marks[pick(2) as usize], marks[pick(2) as usize]);
        let note = |seq, gen, at, mark| Some(Note { seq, gen, nonce: nonce(gen), at, mark });
        d.notes[place] = note(seq, gen, noted, first);
        // The place before: of the same log or of the one before, or somebody is writing the next note into it, which may be torn or there.
        d.notes[1 - place] = match pick(4) {
            0 if seq > 0 => note(seq - 1, gen, noted / 2, second.min(first)),
            1 if seq > 0 && gen > 0 => note(seq - 1, gen - 1, 7, second.min(first)),
            2 => note(seq + 1, gen, told, second.max(first)),
            _ => None,
        };
        d.end = match pick(4) {
            0 => note(0, gen, told, last),
            1 => note(0, gen, noted / 2, last),
            // The log before was longer.
            2 if gen > 0 => note(0, gen - 1, told + 7, last),
            _ => None,
        };
        d.logs[here] = head(gen, third);
        d.ends[here] = told + pick(2);
        // The other file: the log before, whole; or the next one is written over it, and nobody named it.
        (d.logs[other], d.ends[other]) = match pick(5) {
            0 if gen > 0 => {
                d.both = !third;
                (head(gen - 1, true), 9)
            }
            // Or the next one is written over it, and has not got to its beginning yet.
            3 if gen > 0 && third => (head(gen - 1, pick(2) == 1), pick(10)),
            1 => (head(gen + 1, false), 5),
            2 => (head(gen + 1, false), told + 5),
            _ => (None, 0),
        };
        // SUPER names the next one in this moment: it has all of this one.
        if pick(2) == 1 && d.logs[other] == head(gen + 1, false) && d.ends[other] == told + 5 {
            d.notes[1 - place] = note(seq + 1, gen + 1, 5, whole);
        }
        d
    }
    /// What a start believes about contents without looking at them is true.
    pub fn believed(d: &Disk, c: &Choice) -> bool {
        newest(d.notes).is_some_and(|n| reached(c, d.end, n.mark).1 <= d.whole)
    }
    /// The right log, as long as it must be.
    pub fn right(d: &Disk, c: Choice) -> bool {
        let i = (c.gen % 2) as usize;
        let same = c.nonce == nonce(c.gen) && d.logs[i].is_some_and(|l| (l.gen, l.nonce) == (c.gen, c.nonce)) && d.ends[i] >= c.at;
        let all = c.gen == d.gen && d.ends[i] >= d.told || c.gen == d.gen + 1 && d.ends[i] == d.told + 5 || d.both && c.gen + 1 == d.gen;
        same && all
    }
    /// One thing is as it was earlier, or is nothing at all. `None`: that is no damage. `Some(false)`: a log that lacks only what came
    /// after the last note, which nobody can see.
    pub fn damage(d: &mut Disk, noted: u64, mut pick: impl FnMut(u64) -> u64) -> Option<bool> {
        let (g, here) = (d.gen, (d.gen % 2) as usize);
        let mut visible = true;
        match pick(8) {
            // All of SUPER from earlier: another log, or this one with less.
            0 => {
                let old = pick(g + 1);
                let n = Note { seq: pick(3), gen: old, nonce: nonce(old), at: pick(noted + 1), mark: pick(d.whole + 1) };
                (d.notes[0], d.notes[1]) = (Some(n), None);
            }
            1 => d.notes = [None; 2],
            // The log is an older one that stood in the same file.
            2 if g >= 2 => (d.logs[here], d.ends[here]) = (head(g - 2, pick(2) == 1), 9),
            3 => (d.logs[here], d.ends[here]) = (None, 0),
            // Or itself, shorter.
            4 => {
                d.ends[here] = pick(d.told);
                visible = d.ends[here] < noted.max(d.end.filter(|e| e.gen == g).map_or(0, |e| e.at));
            }
            // The other file has anything from before.
            5 if g >= 1 => d.logs[1 - here] = if pick(2) == 1 { None } else { head(g - 1, pick(2) == 1) },
            // A log of the same number, but not this one: a crash tore its beginning, so the number was given again.
            6 => (d.logs[here], d.ends[here]) = (Some(Head { gen: g, nonce: !nonce(g), third: pick(2) == 1 }), d.told + pick(2)),
            // The place that was written last can't be read.
            7 => {
                let i = (d.notes[1].map(|n| n.seq) > d.notes[0].map(|n| n.seq)) as usize;
                d.notes[i] = None;
            }
            _ => return None,
        }
        Some(visible)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::*;

    /// All sequences of answers to `pick`, one after the other.
    fn all(mut f: impl FnMut(&mut dyn FnMut(u64) -> u64)) -> u64 {
        let (mut path, mut n) = (Vec::<(u64, u64)>::new(), 0);
        loop {
            let mut at = 0;
            f(&mut |most| {
                if at == path.len() {
                    path.push((0, most));
                }
                at += 1;
                path[at - 1].0
            });
            n += 1;
            while path.last().is_some_and(|p| p.0 + 1 >= p.1) {
                path.pop();
            }
            let Some(p) = path.last_mut() else { return n };
            p.0 += 1;
        }
    }
    fn begin(pick: &mut dyn FnMut(u64) -> u64) -> (Disk, u64) {
        let (gen, seq, told) = (pick(5), pick(4), 1 + pick(4));
        let noted = pick(told + 1);
        (disk(gen, seq, told, noted, 2, &mut *pick), noted)
    }
    /// What `tree.rs` does with it: the log must reach the byte.
    fn starts(d: &Disk, choose: impl Fn([Option<Note>; 2], [Option<Head>; 2]) -> Result<Choice, Why>) -> Option<Choice> {
        choose(d.notes, d.logs).ok().filter(|c| d.ends[(c.gen % 2) as usize] >= reached(c, d.end, 0).0)
    }

    #[test]
    fn a_crash_at_any_moment_loses_nothing_and_is_never_refused() {
        let n = all(|pick| {
            let (d, _) = begin(pick);
            let c = starts(&d, choose).expect("refused after an honest crash");
            assert!(right(&d, c) && believed(&d, &c), "{c:?}: {:?} {:?} {:?}", d.notes, d.logs, d.ends);
        });
        assert!(n > 1000, "{n}");
    }
    fn wrong(choose: impl Fn([Option<Note>; 2], [Option<Head>; 2]) -> Result<Choice, Why>) -> (u64, u64, u64) {
        let (mut bad, mut unseen, mut refused) = (0, 0, 0);
        all(|pick| {
            let (mut d, noted) = begin(pick);
            let Some(visible) = damage(&mut d, noted, &mut *pick) else { return };
            match starts(&d, &choose) {
                None => refused += 1,
                Some(c) if right(&d, c) && believed(&d, &c) => {}
                Some(_) if !visible => unseen += 1,
                Some(_) => bad += 1,
            }
        });
        (bad, unseen, refused)
    }
    #[test]
    fn one_thing_from_earlier_is_refused_or_does_no_harm() {
        let (bad, unseen, refused) = wrong(choose);
        assert_eq!(bad, 0);
        assert!(refused > 1000 && unseen > 0, "nothing was tried: {refused} refused, {unseen} that nobody can see");
    }
    #[test]
    fn numbers_go_on_above_every_note() {
        assert_eq!([next_state(0, 1), next_state(0, 0), next_state(7, 3), next_state(3, 7)], [1, 1, 7, 7]);
    }
    #[test]
    fn what_is_chosen_stands_there() {
        let mut chosen = 0;
        all(|pick| {
            let mut note = |seq| (pick(3) > 0).then(|| Note { seq, gen: pick(3), nonce: pick(2), at: 7, mark: 0 });
            let notes = [note(1), note(2)];
            let mut head = || (pick(3) > 0).then(|| Head { gen: pick(4), nonce: pick(2), third: pick(2) == 1 });
            let logs = [head(), head()];
            chosen += choose(notes, logs).is_ok() as u64;
            assert!(stands_there(notes, logs), "{notes:?} {logs:?}");
        });
        assert!(chosen > 1000, "{chosen}");
    }
    /// The controls: each part of the rule is needed.
    #[test]
    fn control_without_a_part_of_the_rule_something_is_lost_without_a_word() {
        let length = |n, l| choose(n, l).map(|c| Choice { at: 0, ..c });
        assert!(wrong(length).0 > 0, "how long the log was");
        let third = |n, l: [Option<Head>; 2]| choose(n, l.map(|h| h.map(|h| Head { third: false, ..h })));
        assert!(wrong(third).0 > 0, "that a third batch proves that a log was named");
        // Those before this rule took a log for what SUPER names by its place alone, and began with nothing if it couldn't be read.
        let trusting = |n: [Option<Note>; 2], l| {
            choose(n, l).or_else(|_| newest(n).map(|n| Choice { gen: n.gen, nonce: n.nonce, at: 0, unnamed: false }).ok_or(Why::NoNote))
        };
        assert!(wrong(trusting).0 > 0, "that the log is there");
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;
    use model::*;

    fn below(n: u64) -> u64 {
        let v = kani::any();
        kani::assume(v < n);
        v
    }
    fn begin() -> (Disk, u64) {
        let (gen, seq, told, noted, whole) = (kani::any(), kani::any(), kani::any(), kani::any(), kani::any());
        kani::assume(whole < u64::MAX);
        kani::assume(gen < u64::MAX - 2 && seq < u64::MAX - 2 && told < u64::MAX - 8 && noted <= told && told > 0);
        (disk(gen, seq, told, noted, whole, below), noted)
    }
    fn starts(d: &Disk) -> Option<Choice> {
        choose(d.notes, d.logs).ok().filter(|c| d.ends[(c.gen % 2) as usize] >= reached(c, d.end, 0).0)
    }
    /// Two starts and any loss of power. A state that is made in the first life has its record in the log, but not its contents: whatever notes
    /// are there at the second start, that one looks at them.
    #[kani::proof]
    fn no_old_note_speaks_for_a_later_state() {
        let note = |gen, nonce| Note { seq: 0, gen, nonce, at: kani::any(), mark: kani::any() };
        let first = Choice { gen: kani::any(), nonce: kani::any(), at: 0, unnamed: kani::any() };
        let (sup, end) = (note(first.gen, first.nonce), kani::any::<bool>().then(|| note(kani::any(), kani::any())));
        // SUPER names a log before END speaks of it.
        kani::assume(end.is_none_or(|e| e.gen <= first.gen));
        let free: u64 = kani::any();
        let next = next_state(reached(&first, end, sup.mark).1, free);
        assert!(next >= free && next > 0);
        let made: u64 = kani::any();
        kani::assume(made >= next);
        // The log was written anew meanwhile, or not.
        let second = if kani::any() { first } else { Choice { gen: kani::any(), nonce: kani::any(), ..first } };
        kani::assume(second == first || second.gen > first.gen);
        // No note written in that life says more than that this one may lack contents.
        let new = |old: Option<Note>| {
            let n = note(second.gen, second.nonce);
            kani::assume(n.mark <= made);
            if kani::any() {
                Some(n)
            } else {
                old
            }
        };
        let (sup2, end2) = (new(Some(sup)).unwrap(), new(end));
        assert!(reached(&second, end2, sup2.mark).1 <= made);
        kani::cover!(
            end2 == end && end.is_some_and(|e| e.mark > free && second == first),
            "END from before the first start says more than the log"
        );
        kani::cover!(second != first);
    }
    #[kani::proof]
    fn what_is_chosen_stands_there() {
        let mut note =
            || kani::any::<bool>().then(|| Note { seq: kani::any(), gen: kani::any(), nonce: kani::any(), at: kani::any(), mark: 0 });
        let notes = [note(), note()];
        let mut head = || kani::any::<bool>().then(|| Head { gen: kani::any(), nonce: kani::any(), third: kani::any() });
        let logs = [head(), head()];
        assert!(stands_there(notes, logs));
        kani::cover!(choose(notes, logs).is_ok_and(|c| c.unnamed), "one that came after");
        kani::cover!(choose(notes, logs).is_ok_and(|c| !c.unnamed), "the one that SUPER names");
    }
    #[kani::proof]
    fn an_honest_crash_is_right() {
        let (d, _) = begin();
        let c = starts(&d);
        assert!(c.is_some_and(|c| right(&d, c) && believed(&d, &c)));
        kani::cover!(c.is_some_and(|c| c.gen == d.gen + 1), "the switch had arrived");
        kani::cover!(d.gen > 1 << 40);
    }
    #[kani::proof]
    fn one_older_thing_is_never_silent() {
        let (mut d, noted) = begin();
        let Some(visible) = damage(&mut d, noted, below) else { return };
        let c = starts(&d);
        let (refused, right) = (c.is_none(), c.is_some_and(|c| right(&d, c) && believed(&d, &c)));
        assert!(!visible | refused | right);
        kani::cover!(visible & refused, "refused");
        kani::cover!(right & c.is_some_and(|c| c.unnamed), "named again");
        kani::cover!(!visible & !refused & !right, "what nobody can see");
    }
}

/// The second look, by somebody else: nothing here is a chosen number, and logs may be further apart than one.
#[cfg(kani)]
mod second {
    use super::*;

    struct Disk {
        notes: [Option<Note>; 2],
        end: Option<Note>,
        logs: [Option<Head>; 2],
        ends: [u64; 2],
    }
    /// Which logs hold everything acknowledged, and how long each must be.
    struct Truth {
        gen: u64,
        told: u64,
        next: Option<(u64, u64)>,
        before: Option<u64>,
        /// The log before this one and how far it went.
        last: (Option<u64>, u64),
    }
    fn upto(n: u64) -> u64 {
        let v = kani::any();
        kani::assume(v <= n);
        v
    }
    fn nonce(g: u64) -> u64 {
        g ^ 0x5555
    }
    fn n(seq: u64, gen: u64, at: u64) -> Option<Note> {
        Some(Note { seq, gen, nonce: nonce(gen), at, mark: kani::any() })
    }
    fn h(gen: u64, third: bool) -> Option<Head> {
        Some(Head { gen, nonce: nonce(gen), third })
    }
    /// A generation before `g` or after it that stands in the other file.
    fn older(g: u64) -> Option<u64> {
        let d = upto(g) | 1;
        (d <= g).then(|| g - d)
    }
    /// Numbers up to `most`.
    fn honest(most: u64) -> (Disk, Truth) {
        let (gen, seq, told) = (upto(most), upto(most), upto(most));
        let noted = upto(told);
        let (here, place) = ((gen % 2) as usize, (seq % 2) as usize);
        let third: bool = kani::any();
        let mut d = Disk { notes: [None; 2], end: None, logs: [None; 2], ends: [kani::any(), kani::any()] };
        let mut t = Truth { gen, told, next: None, before: None, last: (older(gen), upto(most)) };
        d.notes[place] = n(seq, gen, noted);
        d.logs[here] = h(gen, third);
        kani::assume(d.ends[here] >= told);
        if seq > 0 && kani::any() {
            d.notes[1 - place] =
                if kani::any() { n(seq - 1, gen, upto(noted)) } else { t.last.0.and_then(|g| n(seq - 1, g, upto(t.last.1))) };
        }
        if kani::any() {
            let at = upto(told);
            kani::assume(at >= noted);
            d.notes[1 - place] = n(seq + 1, gen, at);
        }
        if kani::any() {
            d.end = if kani::any() { n(0, gen, upto(told)) } else { t.last.0.and_then(|g| n(0, g, upto(t.last.1))) };
        }
        match upto(2) {
            0 => {
                if let Some(g) = t.last.0 {
                    // Not whole: a rewrite has begun over it, and its beginning stands there still. Not before this log has its third batch.
                    let whole = !third || kani::any();
                    kani::assume(!whole || d.ends[1 - here] >= t.last.1);
                    d.logs[1 - here] = h(g, kani::any());
                    // What it has is still all, if nothing was acknowledged in the new one.
                    t.before = (!third && whole).then_some(g);
                }
            }
            1 => {
                let g = gen + (upto(1 << 20) | 1);
                d.logs[1 - here] = h(g, false);
                if kani::any() {
                    let at = d.ends[1 - here];
                    t.next = Some((g, at));
                    if kani::any() {
                        d.notes[1 - place] = n(seq + 1, g, at);
                    }
                }
            }
            _ => {}
        }
        (d, t)
    }
    fn start(d: &Disk) -> Option<Choice> {
        choose(d.notes, d.logs).ok().filter(|c| d.ends[(c.gen % 2) as usize] >= reached(c, d.end, 0).0)
    }
    fn right(d: &Disk, t: &Truth, c: &Choice) -> bool {
        let i = (c.gen % 2) as usize;
        d.logs[i].is_some_and(|l| (l.gen, l.nonce) == (c.gen, c.nonce))
            && (c.gen == t.gen && d.ends[i] >= t.told
                || t.next.is_some_and(|x| x.0 == c.gen && d.ends[i] >= x.1)
                || t.before == Some(c.gen))
    }
    #[kani::proof]
    fn second_an_honest_crash_is_right() {
        let (d, t) = honest(1 << 62);
        let c = start(&d);
        assert!(c.is_some_and(|c| right(&d, &t, &c)));
        kani::cover!(c.is_some_and(|c| c.gen > t.gen + 2));
    }
    /// Only comparisons decide here, so numbers up to 255 have to do; with all of them this takes too long.
    fn older_thing(which: u64) {
        let (mut d, t) = honest(255);
        let here = (t.gen % 2) as usize;
        let mut visible = true;
        match which {
            // One place, or all of SUPER, from earlier or unreadable.
            i @ (0 | 1) => d.notes[i as usize] = None,
            i @ (2 | 3) => {
                let i = (i - 2) as usize;
                let Some(old) = d.notes[i] else { return };
                let g = upto(old.gen);
                // The same log said less then; an earlier one may have been longer.
                let at = if g == t.gen {
                    upto(old.at)
                } else if Some(g) == t.last.0 {
                    upto(t.last.1)
                } else {
                    kani::any()
                };
                d.notes[i] = n(upto(old.seq), g, at);
                kani::assume(d.notes[i].unwrap().seq % 2 == i as u64);
                if kani::any() {
                    d.notes[1 - i] = None;
                }
            }
            // A log: gone, an older one, itself as it was (fewer batches, shorter).
            4 | 7 | 8 => {
                let l = d.logs[here].unwrap();
                match which {
                    4 => d.logs[here] = None,
                    7 => {
                        let g = upto(l.gen);
                        kani::assume(g < l.gen && g % 2 == l.gen % 2);
                        d.logs[here] = h(g, kani::any());
                    }
                    _ => {
                        d.logs[here] = h(l.gen, l.third && kani::any());
                        d.ends[here] = upto(d.ends[here]);
                        visible = d.ends[here] < {
                            let at = |n: Option<Note>| n.filter(|n| n.gen == t.gen).map_or(0, |n| n.at);
                            at(d.notes[0]).max(at(d.notes[1])).max(at(d.end))
                        };
                    }
                }
            }
            5 => {
                let i = 1 - here;
                let Some(l) = d.logs[i] else { return };
                d.logs[i] = if kani::any() { None } else { h(l.gen, l.third && kani::any()) };
            }
            _ => d.end = None,
        }
        let c = start(&d);
        assert!(!visible || c.is_none_or(|c| right(&d, &t, &c)));
        kani::cover!(c.is_some());
    }
    #[kani::proof]
    fn second_older_0() {
        older_thing(0);
    }
    #[kani::proof]
    fn second_older_1() {
        older_thing(1);
    }
    #[kani::proof]
    fn second_older_2() {
        older_thing(2);
    }
    #[kani::proof]
    fn second_older_3() {
        older_thing(3);
    }
    #[kani::proof]
    fn second_older_4() {
        older_thing(4);
    }
    #[kani::proof]
    fn second_older_5() {
        older_thing(5);
    }
    #[kani::proof]
    fn second_older_6() {
        older_thing(6);
    }
    #[kani::proof]
    fn second_older_7() {
        older_thing(7);
    }
    #[kani::proof]
    fn second_older_8() {
        older_thing(8);
    }
}
