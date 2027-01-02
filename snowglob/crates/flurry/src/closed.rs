//! What Linux can't write down, each as a program that must not compile, with a neighbour that does. Rules 1 to 4 of CONTRACT.md
//! rest on this: whoever holds one of these can make a confined process or our kernel map a frame that the machine doesn't have.
//!
//! The first is what a review ran on 27 December 2026 against 2aa4a09f, in a crate that forbids `unsafe`: a page of one machine, and
//! 4,095 frames after it, whoever has those.
//! ```compile_fail
//! #![forbid(unsafe_code)]
//! use snowglob_flurry::guest::Memory;
//! use snowglob_flurry::mm::{Note, Space};
//! use snowglob_flurry::{Access, Cpu, Mmu};
//! fn f(m: &mut impl Memory) {
//!     let (mms, fs) = m.spaces();
//!     let mm = mms.get_mut(1).unwrap();
//!     let hp = Space { mm, fs, max_own: usize::MAX, note: Note::Segv }.translate(0x40_1000, Access::Read).unwrap();
//!     let mut cpu = Cpu::new();
//!     cpu.shadow.fill(0x401, &hp, 4096);
//! }
//! ```
//! Step by step. An address space ready to be asked for a page:
//! ```compile_fail,E0603
//! use snowglob_flurry::mm::{Mm, Note, Space};
//! fn f<'a>(mm: &'a mut Mm, fs: &'a mut snowglob_fs::Fs) -> Space<'a> {
//!     Space { mm, fs, max_own: usize::MAX, note: Note::Segv }
//! }
//! ```
//! Whoever answers with a page:
//! ```compile_fail,E0603
//! use snowglob_flurry::Mmu;
//! ```
//! ```compile_fail,E0603
//! use snowglob_flurry::HostPage;
//! ```
//! What a confined process has mapped. More than there is:
//! ```compile_fail,E0603
//! fn f(s: &mut snowglob_flurry::native::Shadow, p: &snowglob_flurry::HostPage) { s.fill(1, p, 4096); }
//! ```
//! Forgotten here, and still mapped there:
//! ```compile_fail,E0603
//! fn f(s: &mut snowglob_flurry::native::Shadow) { s.unmap_quietly(1); }
//! ```
//! The CPU, whose parts change places with those of another one, so that `flush_tlb` finds nothing:
//! ```compile_fail,E0603
//! fn f(a: &mut snowglob_flurry::Cpu, b: &mut snowglob_flurry::Cpu) { std::mem::swap(&mut a.tlb, &mut b.tlb); }
//! ```
//! ```compile_fail,E0603
//! fn f(a: &mut snowglob_flurry::Cpu) { std::mem::take(&mut a.shadow); }
//! ```
//! What is lent for one access is no way there either:
//! ```compile_fail,E0616
//! fn f(l: snowglob_flurry::hands::Lent) { l.0.flush_tlb(); }
//! ```
//! What is mapped before a process runs, and the processes of a machine:
//! ```compile_fail,E0624
//! let p = snowglob_flurry::host::Plan::new([(1u64, 1u32, false)].into_iter(), Default::default());
//! ```
//! ```compile_fail,E0603
//! use snowglob_flurry::slots::Procs;
//! ```
//! ```compile_fail,E0616
//! fn f(h: &mut snowglob_flurry::smp::Hold) { std::mem::take(h.0); }
//! ```
//! A second pair of hands, to keep after the turn:
//! ```compile_fail,E0624
//! use snowglob_flurry::hands::Hands;
//! let f = Hands::new;
//! ```
//! ```compile_fail,E0521
//! fn f(h: snowglob_flurry::hands::Hands<'_>) { std::thread::spawn(move || drop(h)); }
//! ```
//! What was asked for reading, written to: the page may be a copy's too, or that of another tenant's machine (a review, 27 December 2026).
//! ```compile_fail,E0624
//! use snowglob_flurry::guest::Reach;
//! fn f(k: &mut impl Reach) { k.piece(0, 1).unwrap().copy_from(b"Z"); }
//! ```
//! ```compile_fail,E0624
//! use snowglob_flurry::guest::{Iov, Reach};
//! fn f(k: &mut impl Reach, v: &Iov) { k.gather(v, 0, 1, |p| p.copy_from(b"Z")).unwrap(); }
//! ```
//! ```compile_fail,E0599
//! use snowglob_flurry::guest::Reach;
//! fn f(k: &mut impl Reach) { k.peek(0).unwrap().store(1, std::sync::atomic::Ordering::SeqCst); }
//! ```
//! For writing, and to look:
//! ```
//! #![forbid(unsafe_code)]
//! use snowglob_flurry::guest::{Iov, Reach};
//! fn f(k: &mut impl Reach, v: &Iov) {
//!     k.put(0, b"Z").unwrap();
//!     k.word(0).unwrap().store(1, std::sync::atomic::Ordering::SeqCst);
//!     k.piece(0, 1).unwrap().copy_to(&mut [0]);
//!     k.gather(v, 0, 1, |p| p.push_to(&mut vec![])).unwrap();
//!     let _: u32 = k.peek(0).unwrap();
//! }
//! ```
//! The same places, as Linux may use them:
//! ```
//! #![forbid(unsafe_code)]
//! use snowglob_flurry::guest::Memory;
//! use snowglob_flurry::hands::{Hands, Lent, Stop, Who};
//! use snowglob_flurry::mm::{Mm, Note, Vma};
//! use snowglob_flurry::smp::Hold;
//! fn f<M: Memory>(h: &mut Hands, m: &mut M, s: &Stop) {
//!     h.use_mm(m, 1);
//!     let _: (Option<snowglob_flurry::Exit>, Note) = h.handle(m, 1, s);
//!     h.forget(m, 1, 0x40_1000, 0x40_2000);
//!     h.flush_tlb();
//! }
//! fn g(h: &Hold) -> usize { h.made() }
//! ```
//! A page read without saying that nobody writes it meanwhile:
//! ```compile_fail,E0133
//! #![forbid(unsafe_code)]
//! fn f(frame: &snowglob_flurry::mem::Frame) { let _ = frame.bytes(); }
//! ```
