//! Frames that a CPU gave up while others may still have them mapped.
use super::frames;

pub(crate) fn release_raw(i: u32) {
    // Not even the count may go down before the unmaps are done: an owner that sees itself alone writes in place, and
    // the CPUs that still map the frame would read that.
    let kept = LIMBO.try_with(|l| l.borrow_mut().as_mut().map(|v| v.push(i)).is_some()).unwrap_or(false);
    if !kept && frames().decref(i) {
        super::free(i);
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Rest {
    /// Nobody has said anything, so there is no copy: a thread that somebody has started by himself is no way around the rule.
    Unsaid,
    /// No guest of the machine in question runs, nor can one begin before this is over.
    Still,
    /// This thread works for a machine whose guests may run.
    Busy,
}
thread_local! {
    static REST: std::cell::Cell<Rest> = const { std::cell::Cell::new(Rest::Unsaid) };
}
/// What was said before holds again when this is dropped, also by a panic.
pub struct Said(Rest, std::marker::PhantomData<*const ()>);
impl Drop for Said {
    fn drop(&mut self) {
        REST.set(self.0);
    }
}
fn say(r: Rest) -> Said {
    Said(REST.replace(r), std::marker::PhantomData)
}
/// Copy a machine, or its files, that no CPU has.
///
/// # Safety
/// No guest of the machine may run or begin while `f` runs. In what `Smp::with` calls it is no way around the rule: there the engine knows better.
pub unsafe fn at_rest<R>(f: impl FnOnce() -> R) -> R {
    let _said = say(if REST.get() == Rest::Busy { Rest::Busy } else { Rest::Still });
    f()
}
/// For the engine: from here on this thread works for a machine, and nobody of it runs (`still`), or somebody may.
///
/// # Safety
/// If `still` is true, no guest of the machine may run or begin until the returned `Said` is dropped. The caller holds the engine lock that keeps that true.
pub unsafe fn working(still: bool) -> Said {
    say(if still { Rest::Still } else { Rest::Busy })
}
/// For the engine: the late half of a copy that was made at rest, or one of which it tells everybody who may write.
///
/// # Safety
/// The caller has made the copy at rest, or has told every guest that may write the shared pages before they run again.
pub unsafe fn seen_to<R>(f: impl FnOnce() -> R) -> R {
    let _said = say(Rest::Still);
    f()
}
/// For the control PK_COPYRUN only: while it is set, this thread says, as a thread of the server does before it copies, that the machine
/// rests, whether it does or not. Only builds for tests have it.
#[cfg(feature = "hostile")]
pub fn said_at_rest<R>(f: impl FnOnce() -> R) -> R {
    let _said = crate::switch("PK_COPYRUN").is_ok().then(|| say(Rest::Still));
    f()
}
/// To be asked by whatever shares pages by copying: a guest that runs has the right to write to pages that are its own alone at this
/// moment, so a copy made now would go on changing with the original.
#[inline]
pub fn may_copy() {
    // The plants of PK_OLDFILE, which keeps a copy of the files made in a turn, and PK_TORN, which copies without stopping the machine.
    let planted = || crate::switch("PK_OLDFILE").is_ok() || crate::switch("PK_TORN").is_ok();
    assert!(REST.get() == Rest::Still || planted(), "a copy of a machine that may be running");
}
thread_local! {
    static LIMBO: std::cell::RefCell<Option<Vec<u32>>> = const { std::cell::RefCell::new(None) };
    /// Whole page maps, by root: node and level.
    static MAPS: std::cell::RefCell<Vec<(u32, u32)>> = const { std::cell::RefCell::new(Vec::new()) };
}
/// The same for a whole page map. Its nodes may be shared: without them another map would seem to be alone with its frames,
/// while threads of the process that ended may still run on other CPUs for a moment. False: nothing waits now.
pub(crate) fn keep_map(root: u32, level: u32) -> bool {
    let on = LIMBO.try_with(|l| l.borrow().is_some()).unwrap_or(false);
    on && MAPS.try_with(|m| m.borrow_mut().push((root, level))).is_ok()
}
/// From now on references to frames that this thread gives up still count before `leave_limbo`: some CPU may still have
/// them mapped.
pub fn limbo() {
    LIMBO.with_borrow_mut(|l| _ = l.get_or_insert_default());
}
/// Did this thread give up frames that are still kept?
pub fn in_limbo() -> bool {
    LIMBO.with_borrow(|l| l.as_ref().is_some_and(|v| !v.is_empty())) || MAPS.with_borrow(|m| !m.is_empty())
}
/// Every CPU has carried out the unmaps issued so far.
pub fn leave_limbo() {
    let maps = MAPS.with_borrow_mut(std::mem::take);
    if !maps.is_empty() {
        // Their frames need not wait again.
        let kept = LIMBO.with_borrow_mut(Option::take);
        maps.into_iter().for_each(|(root, level)| crate::map::release(root, level));
        LIMBO.with_borrow_mut(|l| *l = kept);
    }
    LIMBO.with_borrow_mut(|l| {
        for i in l.iter_mut().flat_map(|v| v.drain(..)) {
            if frames().decref(i) {
                super::free(i);
            }
        }
    });
}
/// What a thread that crashed had given up. Free when this is dropped: not before the guests that may still map it are gone.
#[derive(Default)]
pub struct Kept(Vec<u32>, Vec<(u32, u32)>);
/// Take over what this thread still keeps, if it can't be sure that every CPU has carried out the unmaps.
/// It gives up nothing for later any more.
pub fn abandon() -> Kept {
    Kept(LIMBO.with_borrow_mut(Option::take).unwrap_or_default(), MAPS.with_borrow_mut(std::mem::take))
}
impl Drop for Kept {
    fn drop(&mut self) {
        self.1.drain(..).for_each(|(root, level)| crate::map::release(root, level));
        for i in self.0.drain(..) {
            if frames().decref(i) {
                super::free(i);
            }
        }
    }
}
/// This thread runs no guest any more; what it gives up from now on is free at once.
pub fn end_limbo() {
    leave_limbo();
    LIMBO.with_borrow_mut(|l| *l = None);
}
