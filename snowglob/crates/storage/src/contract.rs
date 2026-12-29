//! What every engine of storage promises, in the shape of Rust. The rules (A1 and so on) are in docs/lab/storage-contract.md, and they
//! count; this file only gives them their shape. Both engines have it: the log of `--store files` (`wal::Wal`) and the writing threads of
//! `--store tree` (`staged::Staged`).
//!
//! Until 27 December 2026 this file held a whole trait that no engine had: one call `take` that returned the new states at once, before
//! they were written. `tree` can't do that without waiting (A4). That shape is in the history, at arch/storage/src/contract.rs (e0b2c5b).
//! What stands here is what both engines do: `Order` (A3) and `Place` (A4). A head (proposed) follows when it is approved.

/// The order of changes (A3). A change gets its place, a position, when it is handed over; that never waits for the disk. Positions grow,
/// and one is durable when `durable` has reached it.
///
/// **Whoever tells anybody outside of the process of a change has called `commit` for its position and seen `true`.** A kill before that
/// may keep the change or not; a kill after it keeps it (tests/staged.rs). A loss of power after it keeps it too (A1): a kill doesn't
/// test that, as the page cache keeps what was written; the server's search does (crates/base-server/tests/disk/search.rs), and it finds a
/// flush left out of the log, which tests/staged.rs doesn't (a review, P3).
pub trait Order: Send + Sync {
    /// Begin to make everything up to `at` durable. Never waits.
    fn request(&self, at: u64);
    /// Wait until `at` is durable. False: not now (the disk fails for long, or there was no room); it may still become durable, so this is
    /// no refusal (E2). The only call that waits for the disk.
    #[must_use]
    fn commit(&self, at: u64) -> bool;
    /// Everything up to here is durable (A1). It only grows.
    fn durable(&self) -> u64;
    /// Why nothing new should be begun at the moment: the disk fails, or is full. It ends by itself.
    fn trouble(&self) -> Option<String>;
    /// `f` runs after each advance of `durable`, on a thread of the engine, and mustn't wait.
    fn on_durable(&self, f: Box<dyn Fn() + Send>);
}

/// A4: how a change is placed, apart from waiting for it (`Order`). `M` is what the change is of: a machine of `tree`, or `()` for the
/// log, which has one order for all; `C` is the change. Parameters, not associated types, so that `dyn Log` stays possible.
///
/// A change needs a `Room`, which only `wait_for_room` and `try_room` give: so whoever places changes can't skip the wait, and what
/// waits for the disk stays bounded (rule 5). A review's demand (27 December 2026). Going around it doesn't compile:
///
/// ```compile_fail
/// let _ = snowglob_storage::contract::Room(());
/// ```
///
/// And `Place` is sealed: only this crate implements it, or anybody could make Rooms with an engine that waits for nothing, and use
/// them on the log, as a Room isn't bound to its engine. A review's finding C at 5c95189, its input as it was:
///
/// ```compile_fail,E0277
/// use snowglob_storage::contract::{Order, Place, Room};
/// struct Free;
/// impl Order for Free {
///     fn request(&self, _: u64) {}
///     fn commit(&self, _: u64) -> bool { true }
///     fn durable(&self) -> u64 { 0 }
///     fn trouble(&self) -> Option<String> { None }
///     fn on_durable(&self, _: Box<dyn Fn() + Send>) {}
/// }
/// impl Place<(), ()> for Free {
///     fn take(&self, _: Room, _: (), _: ()) -> u64 { 0 }
///     fn make_room(&self) {}
///     fn has_room(&self) -> bool { true }
/// }
/// /// Any number of Rooms, none waited for.
/// pub fn rooms(n: usize) -> Vec<Room> {
///     (0..n).map(|_| Free.wait_for_room()).collect()
/// }
/// fn a_room_is_made_outside_of_the_crate_without_waiting() {
///     assert_eq!(rooms(1000).len(), 1000);
/// }
/// ```
pub trait Place<M, C>: Order + sealed::Sealed {
    /// Place a change made from the newest state of its machine, also one that isn't written yet; returns the position to give to
    /// `commit`. Never waits: neither for the disk nor for room. For whoever holds a lock that others need.
    fn take(&self, room: Room, on: M, change: C) -> u64;
    /// Wait until what waits for the disk is not too much: for memory, not for the disk.
    fn make_room(&self);
    /// Whether it is not too much now.
    fn has_room(&self) -> bool;
    /// Room for one change. Outside of the locks that others need.
    fn wait_for_room(&self) -> Room {
        self.make_room();
        Room(())
    }
    /// The same without waiting: none if it is too much now.
    fn try_room(&self) -> Option<Room> {
        self.has_room().then_some(Room(()))
    }
    /// Both, as one.
    fn place(&self, on: M, change: C) -> u64 {
        let room = self.wait_for_room();
        self.take(room, on, change)
    }
}
pub(crate) mod sealed {
    /// Only this crate's engines, and its fake (feature `fake`).
    pub trait Sealed {}
}
impl sealed::Sealed for crate::staged::Staged {}
impl sealed::Sealed for crate::wal::Wal {}

/// Room for one change in what waits for the disk. Only this crate makes one. It admits and doesn't reserve: callers that each got
/// one under the limit may all take, so what waits can pass the limit by one change for each caller that can hold a Room at once (for
/// the server: the threads that create sessions or copies, each with records of a few hundred bytes; the log's limit is its BUFFER).
/// It isn't bound to its engine either: a Room of one log is good for another. Accepted, as a server has one store.
#[must_use]
pub struct Room(());

/// `tree` places a change on a machine, whose lock the caller holds; what is too much for its share is refused by the writing threads
/// (E1), and so there is no room to wait for here. That holds because `hand_over` keeps one pending change per machine: a new one is
/// folded into what waits (`Todo::then`), so what waits for the disk is bounded by the machines and their size, not by the changes.
impl<'a> Place<crate::staged::On<'a>, crate::staged::Todo> for crate::staged::Staged {
    fn take(&self, _: Room, on: crate::staged::On<'a>, change: crate::staged::Todo) -> u64 {
        self.hand_over(on.last, on.machine, on.slot, change)
    }
    fn make_room(&self) {}
    fn has_room(&self) -> bool {
        true
    }
}

impl Order for crate::staged::Staged {
    /// Everything is on its way already: the threads write what was handed over as soon as they can.
    fn request(&self, _: u64) {}
    fn commit(&self, at: u64) -> bool {
        crate::staged::Staged::commit(self, at)
    }
    fn durable(&self) -> u64 {
        crate::staged::Staged::durable(self)
    }
    fn trouble(&self) -> Option<String> {
        crate::staged::Staged::trouble(self)
    }
    fn on_durable(&self, f: Box<dyn Fn() + Send>) {
        crate::staged::Staged::set_hook(self, f)
    }
}
