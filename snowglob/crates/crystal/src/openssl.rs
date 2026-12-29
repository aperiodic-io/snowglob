//! Is a call made by OpenSSL's random number generator? Asked at every `getpid`, see `K::fork_id`.
//!
//! The library names itself. A program that contains OpenSSL, as Node does, exports its functions for its own plugins, so they are
//! found the way the dynamic linker finds them: through the hash table of the file. All of it is the guest's: any number may be
//! wrong, every loop has an end, and the worst that a forged file gets is a wrong answer about itself.
use std::ops::Range;

/// Where in the file these functions lie. The first does nothing but `getpid`, mostly by a jump, so that its caller is the one who
/// seems to ask. That is one of the others, or any function a compiler made them a part of: see `asks`.
pub type Places = [Range<u64>; 3];
const NAMES: [&[u8]; 3] = [b"openssl_get_fork_id", b"ossl_prov_drbg_generate", b"ossl_drbg_get_seed"];

/// Does the call that returns to `at` in the file come from the generator? `before` are the 5 bytes in front of it.
pub fn asks(p: &Places, at: u64, before: Option<[u8; 5]>) -> bool {
    // On x86-64: call openssl_get_fork_id.
    let called = before.filter(|b| b[0] == 0xe8).map(|b| at.wrapping_add_signed(i32::from_le_bytes(b[1..].try_into().unwrap()) as i64));
    // A call may be the last thing in a function, and then it returns to the byte after it.
    !p[0].is_empty() && called == Some(p[0].start) || p.iter().any(|r| r.contains(&at.wrapping_sub(1)))
}

/// The last few files, those without the functions too: programs that take turns at `getpid` don't have theirs read each time.
#[derive(Clone, Default)]
pub struct Known(Vec<(FileId, Option<Places>)>);
/// Number, length and time of change.
type FileId = (snowglob_fs::Ino, u64, i64);
pub fn id(s: &snowglob_fs::Stat) -> FileId {
    // `ctime`: a program can put the other one back.
    (s.ino, s.size, s.ctime)
}
impl Known {
    const MOST: usize = 8;
    pub fn get(&mut self, file: FileId, read: &dyn Fn(u64, &mut [u8]) -> usize) -> Option<&Places> {
        let i = self.0.iter().position(|k| k.0 == file).unwrap_or_else(|| {
            if self.0.len() == Self::MOST {
                self.0.remove(0);
            }
            self.0.push((file, places(read)));
            self.0.len() - 1
        });
        self.0[i].1.as_ref()
    }
}

struct Elf<'a> {
    read: &'a dyn Fn(u64, &mut [u8]) -> usize,
    /// Address, offset and length of what is loaded from the file.
    loads: Vec<(u64, u64, u64)>,
}
impl Elf<'_> {
    fn at<const N: usize>(&self, off: u64) -> Option<[u8; N]> {
        let mut b = [0; N];
        ((self.read)(off, &mut b) == N).then_some(b)
    }
    fn u32(&self, off: u64) -> Option<u32> {
        self.at(off).map(u32::from_le_bytes)
    }
    fn u64(&self, off: u64) -> Option<u64> {
        self.at(off).map(u64::from_le_bytes)
    }
    fn offset(&self, va: u64) -> Option<u64> {
        self.loads.iter().find(|l| va.wrapping_sub(l.0) < l.2).and_then(|l| l.1.checked_add(va.wrapping_sub(l.0)))
    }
}

/// `None` if this is no ELF file with a table of its symbols, or not one of the functions is in it.
pub fn places(read: &dyn Fn(u64, &mut [u8]) -> usize) -> Option<Places> {
    let mut e = Elf { read, loads: vec![] };
    let head: [u8; 64] = e.at(0)?;
    if head[..6] != *b"\x7fELF\x02\x01" {
        return None;
    }
    let phoff = u64::from_le_bytes(head[32..40].try_into().unwrap());
    let (size, n) = (u16::from_le_bytes([head[54], head[55]]), u16::from_le_bytes([head[56], head[57]]));
    if size != 56 {
        return None;
    }
    let mut dynamic = None;
    for i in 0..n.min(64) as u64 {
        let p = phoff.checked_add(i * 56)?;
        let (kind, off, va, len) = (e.u32(p)?, e.u64(p + 8)?, e.u64(p + 16)?, e.u64(p + 32)?);
        match kind {
            1 => e.loads.push((va, off, len)),
            2 => dynamic = Some(off),
            _ => {}
        }
    }
    let (mut strings, mut symbols, mut hash) = (None, None, None);
    for i in 0..256 {
        let d = dynamic?.checked_add(i * 16)?;
        let (tag, v) = (e.u64(d)?, e.u64(d.checked_add(8)?)?);
        match tag {
            0 => break,
            5 => strings = Some(v),
            6 => symbols = Some(v),
            0x6fff_fef5 => hash = Some(v),
            _ => {}
        }
    }
    let (strings, symbols, hash) = (strings?, symbols?, e.offset(hash?)?);
    let (buckets, first, bloom) = (e.u32(hash)?, e.u32(hash.checked_add(4)?)?, e.u32(hash.checked_add(8)?)?);
    let table = hash.checked_add(16 + bloom as u64 * 8)?;
    let find = |name: &[u8]| -> Option<Range<u64>> {
        let h = name.iter().fold(5381u32, |h, c| h.wrapping_mul(33).wrapping_add(*c as u32));
        let mut i = e.u32(table.checked_add(h.checked_rem(buckets)? as u64 * 4)?)?;
        for _ in 0..64 {
            let link = e.u32(table.checked_add((buckets as u64 + i.checked_sub(first)? as u64) * 4)?)?;
            if link | 1 == h | 1 {
                let s = e.offset(symbols.checked_add(i as u64 * 24)?)?;
                let (at, va, len) = (e.u32(s)?, e.u64(s.checked_add(8)?)?, e.u64(s.checked_add(16)?)?);
                let mut have = [0; 32];
                let have = &mut have[..=name.len()];
                let whole = (e.read)(e.offset(strings.checked_add(at as u64)?)?, have) == have.len();
                if whole && have.strip_suffix(&[0]) == Some(name) {
                    let start = e.offset(va)?;
                    return Some(start..start.checked_add(len)?);
                }
            }
            if link & 1 == 1 {
                return None;
            }
            i = i.checked_add(1)?;
        }
        None
    };
    let l = NAMES.map(|n| find(n).unwrap_or(0..0));
    l.iter().any(|r| !r.is_empty()).then_some(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(b: &[u8]) -> impl Fn(u64, &mut [u8]) -> usize + '_ {
        |off, to| {
            let from = b.get(off.min(b.len() as u64) as usize..).unwrap();
            let n = from.len().min(to.len());
            to[..n].copy_from_slice(&from[..n]);
            n
        }
    }
    #[test]
    fn functions_are_found_by_name_and_forged_files_do_no_harm() {
        let d = std::env::temp_dir().join(format!("snowglob-openssl-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let build = |name: &str, code: &str| {
            let (c, so) = (d.join(format!("{name}.c")), d.join(format!("{name}.so")));
            std::fs::write(&c, code).unwrap();
            let mut cc = std::process::Command::new("cc");
            cc.args(["-shared", "-fPIC", "-O1", "-Wl,--hash-style=gnu", "-o"]).arg(&so).arg(&c);
            assert!(cc.status().unwrap().success());
            std::fs::read(so).unwrap()
        };
        let other = "int a(int x){return x*77+5;} int b(int x){return x^0x1234567;} int RAND_bytes(int x){return a(x)+b(x);}";
        let with = build("with", &format!("{other} __attribute__((noinline)) int ossl_prov_drbg_generate(int x){{return x*0x1234abcd;}}"));
        let without = build("without", other);
        assert!(places(&file(&without)).is_none());
        let p = places(&file(&with)).expect("the function is there");
        assert!(p[0].is_empty() && p[2].is_empty());
        let code = &with[p[1].start as usize..p[1].end as usize];
        assert!(code.windows(4).any(|w| w == 0x1234_abcdu32.to_le_bytes()), "another function: {code:x?}");
        assert!(asks(&p, p[1].start + 1, None) && asks(&p, p[1].end, None) && !asks(&p, p[1].start, None) && !asks(&p, p[1].end + 1, None));
        let p = [0x1000..0x1005, 0..0, 0..0];
        let call = |rel: i32| Some([&[0xe8][..], &rel.to_le_bytes()].concat().try_into().unwrap());
        assert!(asks(&p, 0x5000, call(-0x4000)) && !asks(&p, 0x5000, call(-0x4001)) && !asks(&p, 0x5000, Some([0; 5])));
        assert!(!asks(&[0..0, 0..0, 0..0], 0x5000, call(-0x5000)), "no such function");
        // Anything but a panic or an endless loop: cut off anywhere, and with wrong words.
        (0..with.len()).step_by(7).for_each(|n| _ = places(&file(&with[..n])));
        let (mut b, mut r) = (with.clone(), 1u64);
        for _ in 0..200_000 {
            r = r.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            // The tables are at the start and in the dynamic section, wherever that is.
            let at = (r >> 33) as usize % if r & 1 == 0 { 0x600 } else { b.len() - 8 };
            let old: [u8; 8] = b[at..at + 8].try_into().unwrap();
            b[at..at + 8].copy_from_slice(&[u64::MAX, 0, r, r >> 40][(r >> 20) as usize % 4].to_le_bytes());
            places(&file(&b));
            b[at..at + 8].copy_from_slice(&old);
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    /// A segment of nearly 2^64 bytes holds every address, also those in front of it.
    #[test]
    fn a_segment_that_wraps_around_does_no_harm() {
        let mut b = vec![0; 0x400];
        let mut put = |at: usize, v: u64| b[at..at + 8].copy_from_slice(&v.to_le_bytes());
        put(0, u64::from_le_bytes(*b"\x7fELF\x02\x01\x01\0"));
        put(32, 64);
        put(48, 56 << 48);
        put(56, 2);
        // Loaded at 0x1000 with all lengths; the dynamic section is at 0x200, and its tables are said to be in front of 0x1000.
        for (at, v) in [(64, 1), (64 + 16, 0x1000), (64 + 32, u64::MAX), (120, 2), (120 + 8, 0x200)] {
            put(at, v);
        }
        [5, 0x10, 6, 0x20, 0x6fff_fef5, 0x30].iter().enumerate().for_each(|(i, v)| put(0x200 + i * 8, *v));
        assert!(places(&file(&b)).is_none());
    }
    #[test]
    fn programs_that_take_turns_do_not_have_their_files_read_again() {
        let reads = std::cell::Cell::new(0);
        let read = |_: u64, _: &mut [u8]| {
            reads.set(reads.get() + 1);
            0
        };
        let mut k = Known::default();
        (0..100).for_each(|i| assert!(k.get((i % 4, 1, 1), &read).is_none()));
        assert_eq!(reads.get(), 4);
        // Another content, another answer; and it does not grow.
        (0..100).for_each(|i| _ = k.get((1, 1, 2 + i), &read));
        assert_eq!((reads.get(), k.0.len()), (104, Known::MOST));
    }

    /// Asked by the review session. A file that is written in place, with the old length and the old time put back, is another file: where the
    /// functions were in the old one says nothing.
    #[test]
    fn a_file_that_hides_its_change_is_read_again() {
        #[cfg(feature = "native")]
        let (mut fs, root) = (snowglob_fs::Fs::new(), snowglob_fs::Cred::root());
        fs.set_time(1_000);
        let f = fs.create(1, b"lib", 0o644, &root).unwrap();
        fs.write_at(f, 0, b"old").unwrap();
        let old = *fs.stat(f).unwrap();
        fs.set_time(2_000);
        fs.write_at(f, 0, b"new").unwrap();
        fs.utimens(f, snowglob_fs::SetTime::At(old.atime), snowglob_fs::SetTime::At(old.mtime), &root).unwrap();
        let new = *fs.stat(f).unwrap();
        assert_eq!((new.size, new.mtime), (old.size, old.mtime));
        assert_ne!(id(&new), id(&old));
    }

    // Written by the review session. Millions of hostile files (gate: SNOWGLOB_FUZZ). Millions of hostile files against `places`, checking: no panic, no call
    // slower than a cap (catches super-linear blow-up / "endless loop"), bounded memory (loads is capped at
    // 64 by construction). Run: SNOWGLOB_FUZZ=1 SNOWGLOB_FUZZ_N=8000000 cargo test ... fuzz_places_millions -- --nocapture
    #[test]
    fn fuzz_places_millions() {
        if std::env::var_os("SNOWGLOB_FUZZ").is_none() {
            return;
        }
        let d = std::env::temp_dir().join(format!("snowglob-ossl-fuzz-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (c, so) = (d.join("w.c"), d.join("w.so"));
        std::fs::write(&c, "int a(int x){return x*77+5;} __attribute__((noinline)) int ossl_prov_drbg_generate(int x){return x*0x1234abcd+a(x);} __attribute__((noinline)) int openssl_get_fork_id(void){return a(3);}").unwrap();
        let mut cc = std::process::Command::new("cc");
        cc.args(["-shared", "-fPIC", "-O1", "-Wl,--hash-style=gnu", "-o"]).arg(&so).arg(&c);
        assert!(cc.status().unwrap().success());
        let base = std::fs::read(&so).unwrap();
        let n: u64 = std::env::var("SNOWGLOB_FUZZ_N").ok().and_then(|s| s.parse().ok()).unwrap_or(8_000_000);
        let cap = std::time::Duration::from_millis(40);
        let extremes = [0u64, 1, u64::MAX, u64::MAX - 1, 0x8000_0000, 0xffff_ffff, 56, 64, 0x6fff_fef5, 1 << 40, 0x7fff_ffff_ffff_ffff];
        let (mut r, mut worst, mut slow) = (0x9e3779b97f4a7c15u64, std::time::Duration::ZERO, 0u64);
        let mut buf = base.clone();
        for it in 0..n {
            let rng = |r: &mut u64| {
                *r ^= *r << 13;
                *r ^= *r >> 7;
                *r ^= *r << 17;
                *r
            };
            let mode = rng(&mut r) % 3;
            let run = |bytes: &[u8]| {
                let f = file(bytes);
                let t = std::time::Instant::now();
                let p = places(&f);
                // If it found functions, exercise `asks` across the file too (the other half of the surface).
                if let Some(pl) = &p {
                    for _ in 0..4 {
                        let at = rng_local(bytes.len() as u64);
                        let _ = asks(pl, at, Some([0xe8, 0, 0, 0, 0]));
                    }
                }
                t.elapsed()
            };
            let el = match mode {
                0 => {
                    // Mutate a copy of the real ELF: several simultaneous extreme writes, cumulative within the iter.
                    buf.copy_from_slice(&base);
                    let k = 1 + rng(&mut r) % 6;
                    for _ in 0..k {
                        let at = (rng(&mut r) % (buf.len() as u64 - 8)) as usize;
                        let v = extremes[(rng(&mut r) % extremes.len() as u64) as usize] ^ (rng(&mut r) & 0xff);
                        buf[at..at + 8].copy_from_slice(&v.to_le_bytes());
                    }
                    run(&buf)
                }
                1 => {
                    // Truncate the real ELF anywhere, plus one header-field smash.
                    let cut = (rng(&mut r) % base.len() as u64) as usize;
                    let mut b = base[..cut].to_vec();
                    if b.len() >= 64 {
                        let at = (rng(&mut r) % 58) as usize & !7;
                        let v = extremes[(rng(&mut r) % extremes.len() as u64) as usize];
                        let w = 8.min(b.len() - at);
                        b[at..at + w].copy_from_slice(&v.to_le_bytes()[..w]);
                    }
                    run(&b)
                }
                _ => {
                    // A plausible ELF head over random bytes: forces the parser deep with arbitrary tables.
                    let len = (rng(&mut r) % 4096) as usize;
                    let mut b: Vec<u8> = (0..len)
                        .map(|i| {
                            rng(&mut r);
                            (r >> (i as u64 & 1)) as u8
                        })
                        .collect();
                    if b.len() >= 64 {
                        b[..6].copy_from_slice(b"\x7fELF\x02\x01");
                        b[54] = 56;
                        b[55] = 0; // phentsize = 56
                    }
                    run(&b)
                }
            };
            worst = worst.max(el);
            if el > cap {
                slow += 1;
                if slow <= 3 {
                    eprintln!("SLOW iter {it} mode {mode}: {el:?}");
                }
            }
        }
        eprintln!("fuzz done: {n} files, worst single call {worst:?}, slow(>{cap:?})={slow}");
        assert_eq!(slow, 0, "a file drove places() past the cap — possible super-linear cost under the lock");
        std::fs::remove_dir_all(d).unwrap();
    }

    fn rng_local(m: u64) -> u64 {
        use std::cell::Cell;
        thread_local!(static S: Cell<u64> = const { Cell::new(0x243f6a8885a308d3) });
        S.with(|s| {
            let mut x = s.get();
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            s.set(x);
            if m == 0 {
                0
            } else {
                x % m
            }
        })
    }
}
