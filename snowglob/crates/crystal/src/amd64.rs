//! What differs between Linux/amd64 and the asm-generic system call interface.
use crate::guest::Reach;
use crate::kern::regs;
use snowglob_flurry::hands::{FS, GS};
use snowglob_flurry::RET;
use snowglob_fs::{Errno, Stat};

use crate::kern::{Res, DONE, K};
use crate::mm::VDSO_VA;
use crate::signal::*;
use crate::state::*;
use crate::time::Limit;

/// The first address that can belong to no program on amd64. No base of a thread lies here or above.
pub const BASE_END: u64 = 0x7fff_ffff_f000;
/// Of ELF files.
pub const MACHINE: u64 = 62;
/// As filters see it (AUDIT_ARCH_X86_64).
pub const AUDIT: u32 = 0xc000_003e;
/// rt_sigtimedwait.
pub const SIGTIMEDWAIT: u64 = 128;
pub const NAME: &[u8] = b"x86_64";
pub const VDSO: &[u8] = include_bytes!("vdso/amd64.so");
pub const HWCAP: u64 = 0x1f8bfbff;
/// Auxiliary vector entries: AT_HWCAP2 (FSGSBASE), AT_SYSINFO_EHDR, AT_MINSIGSTKSZ.
pub const AUX: [(u64, u64); 3] = [(26, 2), (33, VDSO_VA), (51, 3632)];
pub const STAT: usize = 144;
/// Size of an epoll_event, and where its data is.
pub const EPOLL: (usize, usize) = (12, 4);
/// Size of a semid_ds, and where its times and count are.
pub const SEMID: (usize, [usize; 3]) = (104, [48, 64, 80]);
/// Where a `sigaction` has its mask, after the restorer.
pub const SIGMASK: u64 = 24;
const CWD: u64 = -100i64 as u64;

/// amd64 numbers of calls that exist in the generic table with the same arguments.
const SAME: [(u16, u16); 176] = [
    // setxattr to fremovexattr.
    (188, 5),
    (189, 6),
    (190, 7),
    (191, 8),
    (192, 9),
    (193, 10),
    (194, 11),
    (195, 12),
    (196, 13),
    (197, 14),
    (198, 15),
    (199, 16),
    (0, 63),
    (1, 64),
    (3, 57),
    (5, 80),
    (8, 62),
    (9, 222),
    (10, 226),
    (11, 215),
    (12, 214),
    (13, 134),
    (14, 135),
    (15, 139),
    (16, 29),
    (17, 67),
    (18, 68),
    (19, 65),
    (20, 66),
    (24, 124),
    (25, 216),
    (26, 227),
    (27, 232),
    (28, 233),
    (29, 194),
    (30, 196),
    (31, 195),
    (32, 23),
    (35, 101),
    (36, 102),
    (38, 103),
    (39, 172),
    (40, 71),
    (41, 198),
    (42, 203),
    (43, 202),
    (44, 206),
    (45, 207),
    (46, 211),
    (47, 212),
    (48, 210),
    (49, 200),
    (50, 201),
    (51, 204),
    (52, 205),
    (53, 199),
    (54, 208),
    (55, 209),
    (59, 221),
    (60, 93),
    (61, 260),
    (62, 129),
    (63, 160),
    (64, 190),
    (65, 193),
    (66, 191),
    (67, 197),
    (68, 186),
    (69, 189),
    (70, 188),
    (71, 187),
    (72, 25),
    (73, 32),
    (74, 82),
    (75, 83),
    (76, 45),
    (77, 46),
    (79, 17),
    (80, 49),
    (81, 50),
    (91, 52),
    (93, 55),
    (95, 166),
    (96, 169),
    (97, 163),
    (98, 165),
    (99, 179),
    (100, 153),
    (101, 117),
    (102, 174),
    (103, 116),
    (104, 176),
    (105, 146),
    (106, 144),
    (107, 175),
    (108, 177),
    (109, 154),
    (110, 173),
    (112, 157),
    (113, 145),
    (114, 143),
    (115, 158),
    (116, 159),
    (117, 147),
    (118, 148),
    (119, 149),
    (120, 150),
    (121, 155),
    (122, 151),
    (123, 152),
    (124, 156),
    (125, 90),
    (126, 91),
    (127, 136),
    (128, 137),
    (129, 138),
    (130, 133),
    (131, 132),
    (135, 92),
    (137, 43),
    (138, 44),
    (140, 141),
    (141, 140),
    (142, 118),
    (143, 121),
    (144, 119),
    (145, 120),
    (146, 125),
    (147, 126),
    (148, 127),
    (149, 228),
    (150, 229),
    (151, 230),
    (152, 231),
    (155, 41),
    (157, 167),
    (159, 171),
    (160, 164),
    (164, 170),
    (305, 266),
    (161, 51),
    (162, 81),
    (165, 40),
    (166, 39),
    (170, 161),
    (186, 178),
    (200, 130),
    (202, 98),
    (203, 122),
    (204, 123),
    (217, 61),
    (218, 96),
    (220, 192),
    (221, 223),
    (222, 107),
    (223, 110),
    (224, 108),
    (225, 109),
    (226, 111),
    (227, 112),
    (228, 113),
    (229, 114),
    (230, 115),
    (231, 94),
    (233, 21),
    (234, 131),
    (240, 180),
    (241, 181),
    (242, 182),
    (243, 183),
    (244, 184),
    (245, 185),
    (247, 95),
    (251, 30),
    (252, 31),
    (273, 99),
];
/// The same from 257 on, where amd64 mostly follows its own order.
const HIGH: [(u16, u16); 48] = [
    (257, 56),
    (258, 34),
    (259, 33),
    (260, 54),
    (262, 79),
    (263, 35),
    (264, 38),
    (265, 37),
    (266, 36),
    (267, 78),
    (268, 53),
    (269, 48),
    (270, 72),
    (271, 73),
    (272, 97),
    (274, 100),
    (275, 76),
    (276, 77),
    (277, 84),
    (280, 88),
    (281, 22),
    (283, 85),
    (285, 47),
    (286, 86),
    (287, 87),
    (288, 242),
    (289, 74),
    (290, 19),
    (291, 20),
    (292, 24),
    (293, 59),
    (294, 26),
    (295, 69),
    (296, 70),
    (297, 240),
    (299, 243),
    (302, 261),
    (306, 267),
    (307, 269),
    (308, 268),
    (309, 168),
    (310, 270),
    (316, 276),
    (317, 277),
    (318, 278),
    (319, 279),
    (322, 281),
    (324, 283),
];
const LAST: [(u16, u16); 9] = [(153, 58), (163, 89), (187, 213), (325, 284), (326, 285), (327, 286), (328, 287), (332, 291), (334, 293)];

fn table() -> &'static [u16; 512] {
    static T: std::sync::OnceLock<[u16; 512]> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut t = [u16::MAX; 512];
        for (a, g) in SAME.iter().chain(&HIGH).chain(&LAST) {
            t[*a as usize] = *g;
        }
        // From 424 on all architectures agree.
        (424..512).for_each(|i| t[i] = i as u16);
        t
    })
}
/// The types of the arguments in Linux's prototypes (`SYSCALL_DEFINE`), by number: `i` int, `u` unsigned int, `h` umode_t (16 bits), `-` a whole
/// register (a pointer, a length, or not there). A program may leave anything above an int, and Linux does not look. Checked by `fuzz.py uppers`.
const TYPES: &str = "0:u 1:u 2:-ih 3:u 5:u 7:-ui 8:u-u 9:----u 13:i 14:i 16:uu 17:u 18:u 19:u-u 20:u-u 21:-i 23:i 26:--i 28:--i 29:i-i 30:i-i 31:ii 32:u 33:uu 36:i 37:u 38:i 40:ii \
41:iii 42:i-i 43:i 44:i--u-i 45:i--u 46:i-u 47:i-u 48:ii 49:i-i 50:ii 51:i 52:i 53:iii 54:iii-i 55:iii 60:i 61:i-i 62:ii 64:iii 65:i-u 66:iii 68:ii 69:i--i 70:i---i 71:ii 72:uu 73:uu 74:u 75:u 77:u \
78:u-u 81:u 83:-h 85:-h 89:--i 90:-h 91:uh 92:-uu 93:uuu 94:-uu 95:i 97:u 98:i 103:i-i 105:u 106:u 109:ii 113:uu 114:uu 115:i 116:i 117:uuu 119:uuu 121:i 122:u 123:u 124:i 129:ii 133:-hu 135:u 138:u \
140:ii 141:iii 142:i 143:i 144:ii 145:i 146:i 147:i 148:i 151:i 157:i 158:i 160:u 166:-i 169:iiu 170:-i 171:-i 180:-ih- 181:- 182:i--u- 183:i---- 184:i- 185:i-- 187:i 188:----i 189:----i 190:i---i 193:i 196:i 199:i 200:ii 202:-iu--u 203:iu 204:iu 206:u \
213:i 217:u-u 220:i-u 221:i--i 222:i 223:ii 224:i 225:i 226:i 227:i 228:i 229:i 230:ii 231:i 232:i-ii 233:iii 234:iii 247:ii-i 250:i 251:iii 252:ii 254:i-u 255:ii 257:i-ih 258:i-h 259:i-hu 260:i-uui 261:i \
262:i--i 263:i-i 264:i-i 265:i-i-i 266:-i 267:i--i 268:i-h 269:i-i 270:i 271:-u 274:i 275:i-i--u 276:ii-u 277:i--u 278:i--u 280:i--i 281:i-ii 282:i 283:ii 284:u 285:ii 286:ii 287:i 288:i--i 289:i--i 290:ui \
291:i 292:uui 293:-i 294:i 295:u-u 296:u-u 297:iii 299:i-uu 302:iu 306:i 307:i-uu 308:ii 310:i 311:i 314:i-u 315:i-uu 316:i-i-u 317:uu 318:--u 319:-u 322:i---i 324:iui 325:--i 326:i-i--u 327:u-u--i 328:u-u--i \
332:i-uu 424:ii-u 434:iu 436:uuu 437:i 438:iiu 439:i-ii 441:i-i 452:i-hu";
static CUTS: [u16; 512] = {
    let (t, mut r, mut i) = (TYPES.as_bytes(), [0; 512], 0);
    while i < t.len() {
        let mut nr = 0;
        while t[i] != b':' {
            nr = nr * 10 + (t[i] - b'0') as usize;
            i += 1;
        }
        i += 1;
        let mut shift = 0;
        while i < t.len() && t[i] != b' ' {
            r[nr] |= match t[i] {
                b'-' => 0,
                b'i' => 1,
                b'u' => 2,
                b'h' => 3,
                _ => panic!("no such type"),
            } << shift;
            shift += 2;
            i += 1;
        }
        i += 1;
    }
    r
};
fn cut(nr: u64, mut a: [u64; 6]) -> [u64; 6] {
    let mut c = CUTS.get(nr as usize).copied().unwrap_or(0);
    // The commands of fcntl that take a number: F_DUPFD, F_SETFD, F_SETFL, F_SETOWN, F_SETSIG, F_SETLEASE, F_NOTIFY, F_DUPFD_CLOEXEC, F_SETPIPE_SZ, F_ADD_SEALS.
    if nr == 72 && matches!(a[1] as u32, 0 | 2 | 4 | 8 | 10 | 1024 | 1026 | 1030 | 1031 | 1033) {
        c |= 1 << 4;
    }
    for v in &mut a {
        if c == 0 {
            break;
        }
        *v = match c & 3 {
            0 => *v,
            1 => *v as i32 as u64,
            2 => *v as u32 as u64,
            _ => *v as u16 as u64,
        };
        c >>= 2;
    }
    a
}
/// Generic number and arguments of an amd64 call. Linux takes the low 32 bits of the number, and so do the guest's filters: with all
/// 64 one that they let through could become the number of a call that they refuse.
pub fn translate(nr: u64, a: [u64; 6]) -> (u64, [u64; 6]) {
    let nr = nr as u32 as u64;
    let a = cut(nr, a);
    let [a0, a1, a2, a3, a4, _] = a;
    let at = |g: u64, v: &[u64]| {
        let mut b = [0; 6];
        b[..v.len()].copy_from_slice(v);
        (g, b)
    };
    match nr {
        2 => at(56, &[CWD, a0, a1, a2]),
        4 => at(79, &[CWD, a0, a1, 0]),
        6 => at(79, &[CWD, a0, a1, 0x100]),
        21 => at(48, &[CWD, a0, a1]),
        22 => at(59, &[a0, 0]),
        34 => at(73, &[0, 0, 0, 0, 0]),
        56 => at(220, &[a0, a1, a2, a4, a3]),
        57 => at(220, &[17]),
        58 => at(220, &[0x4100 | 17]),
        82 => at(38, &[CWD, a0, CWD, a1]),
        83 => at(34, &[CWD, a0, a1]),
        84 => at(35, &[CWD, a0, 0x200]),
        85 => at(56, &[CWD, a0, 0o1101, a1]),
        86 => at(37, &[CWD, a0, CWD, a1, 0]),
        87 => at(35, &[CWD, a0, 0]),
        88 => at(36, &[a0, CWD, a1]),
        89 => at(78, &[CWD, a0, a1, a2]),
        90 => at(53, &[CWD, a0, a1]),
        92 => at(54, &[CWD, a0, a1, a2, 0]),
        94 => at(54, &[CWD, a0, a1, a2, 0x100]),
        111 => at(155, &[0]),
        133 => at(33, &[CWD, a0, a1, a2]),
        213 if a0 as i32 <= 0 => (2213, a),
        213 => at(20, &[0]),
        232 => at(22, &[a0, a1, a2, a3, 0, 0]),
        253 => at(26, &[0]),
        254 => at(27, &[a0, a1, a2]),
        255 => at(28, &[a0, a1]),
        282 => at(74, &[a0, a1, a2, 0]),
        284 => at(19, &[a0, 0]),
        // poll, select, dup2, alarm, getdents, time, arch_prctl, utimes have no generic form.
        7 | 23 | 33 | 37 | 78 | 132 | 158 | 201 | 235 | 261 => (2000 + nr, a),
        _ => (table().get(nr as usize).map_or(10000 + nr, |&g| if g == u16::MAX { 10000 + nr } else { g as u64 }), a),
    }
}
/// Linux/amd64 `rt_sigframe`: return address, ucontext, siginfo; then the FPU state, 64-byte aligned.
const UC: u64 = 8;
const UC_LEN: usize = 304;
const FRAME: u64 = UC + UC_LEN as u64 + 128;
/// (index in `Regs::x`, offset in ucontext)
const GREGS: [(usize, usize); 17] = [
    (14, 40),
    (15, 48),
    (13, 56),
    (8, 64),
    (9, 72),
    (16, 80),
    (18, 88),
    (19, 96),
    (10, 104),
    (11, 112),
    (7, 120),
    (6, 128),
    (12, 136),
    (17, 144),
    (1, 152),
    (2, 160),
    (5, 176),
];

pub fn start(regs: &mut snowglob_flurry::Regs, pc: u64, sp: u64) {
    regs.pc = pc;
    regs.x[2] = sp;
    regs.x[5] = 0x202;
}
pub fn put_owner(s: &Stat, mode: u32, mut w: impl FnMut(usize, &[u8])) {
    w(16, &(s.nlink as u64).to_le_bytes());
    w(24, &mode.to_le_bytes());
    w(28, &s.uid.to_le_bytes());
    w(32, &s.gid.to_le_bytes());
    w(40, &s.rdev.to_le_bytes());
}
pub fn cpuinfo(n: usize) -> String {
    let flags = "fpu tsc cx8 cmov mmx fxsr sse sse2 syscall nx lm constant_tsc pni ssse3 cx16 sse4_1 sse4_2 popcnt avx avx2";
    let one = |i| {
        let id = format!("processor\t: {i}\nvendor_id\t: GenuineIntel\nmodel name\t: snowglob\n");
        format!("{id}physical id\t: 0\nsiblings\t: {n}\ncore id\t\t: {i}\ncpu cores\t: {n}\nflags\t\t: {flags}\n\n")
    };
    (0..n).map(one).collect()
}

/// Linux's `user_regs_struct`, for tracers.
pub fn user_regs(r: &snowglob_flurry::Regs, rax: u64, orig: u64) -> Vec<u8> {
    let g = |uc: usize| GREGS.iter().find(|p| p.1 == uc).map_or(0, |p| r.x[p.0]);
    // r15 r14 r13 r12 rbp rbx r11 r10 r9 r8, rax rcx rdx rsi rdi orig_rax, rip cs eflags rsp ss, fs_base gs_base, ds es fs gs
    let v = [
        [g(96), g(88), g(80), g(72), g(120), g(128), g(64), g(56), g(48)],
        [g(40), rax, g(152), g(136), g(112), g(104), orig, r.pc, 0x33],
        [g(176), g(160), 0x2b, r.x[4], 0, 0, 0, 0, 0],
    ];
    v.concat().iter().flat_map(|w| w.to_le_bytes()).collect()
}
/// The XSAVE area, with the features in the word where Linux shows them.
pub fn fp_regs(r: &snowglob_flurry::Regs) -> Vec<u8> {
    let mut f = r.f;
    let features = f[59];
    f[58..64].fill(0);
    f[58] = features;
    f[..r.fp_used() / 8].iter().flat_map(|w| w.to_le_bytes()).collect()
}

impl K<'_> {
    pub fn push_frame(&mut self, s: SigInfo, act: SigAction) -> Result<(), Errno> {
        self.cpu.icount += crate::kern::SIGNAL_COST;
        let r = regs!(self).clone();
        let (base, size, fl) = self.task().altstack;
        let mut sp = r.x[2].wrapping_sub(128);
        let mut alt = self.on_altstack(r.x[2]) && size > 0;
        if act.flags & SA_ONSTACK != 0 && !alt && fl & 2 == 0 && size > 0 {
            sp = base.wrapping_add(size);
            alt = true;
        }
        let n = r.fp_used();
        let fp = sp.wrapping_sub(n as u64 + 4) & !63;
        let at = (fp.wrapping_sub(FRAME) & !15).wrapping_sub(8);
        if alt && at < base {
            // It would reach into whatever lies below the stack.
            return Err(Errno::EFAULT);
        }
        let fault = self.task().fault;
        let mask = self.task().saved_mask.unwrap_or(self.task().mask);
        let mut b = [0u8; FRAME as usize];
        b[FRAME as usize - 128..].copy_from_slice(&s.to_bytes());
        let mut w = |o: usize, v: u64| b[o..o + 8].copy_from_slice(&v.to_le_bytes());
        // SA_RESTORER is not optional on amd64.
        w(0, act.restorer);
        let u = UC as usize;
        w(u, 7);
        w(u + 16, base);
        w(u + 24, fl as u64);
        w(u + 32, size);
        for (x, o) in GREGS {
            w(u + o, r.x[x]);
        }
        w(u + 168, r.pc);
        w(u + 184, 0x002b_0000_0000_0033);
        w(u + 192, fault[0]);
        w(u + 200, fault[1]);
        w(u + 208, mask);
        w(u + 216, fault[2]);
        w(u + 224, fp);
        w(u + 296, mask);
        self.put(fp, &r.fp_bytes()[..n])?;
        self.put(fp + n as u64, &0x4650_5845u32.to_le_bytes())?;
        self.put(at, &b)?;
        let x = &mut regs!(self).x;
        x[2] = at;
        x[RET] = 0;
        x[5] &= !0x500; // DF, TF
        x[10] = s.sig as u64;
        x[11] = at + UC + UC_LEN as u64;
        x[12] = at + UC;
        regs!(self).pc = act.handler;
        // A handler starts with the default floating point state, not with that of what it interrupts.
        let own = regs!(self).f;
        regs!(self).f[..58].fill(0);
        regs!(self).f[0] = 0x37f;
        regs!(self).f[3] = own[3] & 0xffff_ffff_0000_0000 | 0x1f80;
        regs!(self).f[64] = 0;
        let t = self.task_mut();
        t.saved_mask = None;
        if fl & AUTODISARM != 0 {
            t.altstack = (0, 0, 2);
        }
        t.mask = (t.mask | act.mask | if act.flags & SA_NODEFER != 0 { 0 } else { bit(s.sig) }) & !UNBLOCKABLE;
        Ok(())
    }
    pub fn sigreturn(&mut self) -> Res {
        // `ret` has popped the return address.
        let at = regs!(self).x[2];
        let mut b = [0u8; UC_LEN];
        let n = regs!(self).fp_used();
        let mut f = vec![0u8; n];
        let mut ok = self.get(at, &mut b).is_ok();
        let r = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        let fp = r(224);
        if fp != 0 {
            ok &= fp & 63 == 0 && self.get(fp, &mut f).is_ok();
        }
        if !ok {
            self.fault_signal(SigInfo { sig: SIGSEGV, code: 1, val: at, ..Default::default() });
            return Err(DONE);
        }
        let regs = &mut regs!(self);
        for (x, o) in GREGS {
            regs.x[x] = r(o);
        }
        regs.pc = r(168);
        if fp != 0 {
            let own = regs.f;
            regs.fp_bytes_mut()[..n].copy_from_slice(&f[..n]);
            // The host refuses frames with a bad header: keep its own words, and only features it knows.
            regs.f[3] &= 0xffff_ffff_0000_ffff | (own[3] & 0xffff_0000_0000);
            regs.f[58..64].copy_from_slice(&own[58..64]);
            regs.f[64] &= own[59];
            regs.f[65..72].fill(0);
        }
        let t = self.task_mut();
        t.mask = r(296) & !UNBLOCKABLE;
        t.altstack = (r(16), r(32), (r(24) as u32) & (2 | AUTODISARM));
        t.check = true;
        Err(DONE)
    }
    pub fn amd64_only(&mut self, nr: u64, a: [u64; 6]) -> Res {
        match nr {
            7 => self.sys_ppoll(a[0], a[1], Limit::Millis(a[2] as i32), 0, 0),
            23 => self.sys_pselect(a[0], [a[1], a[2], a[3]], Limit::Timeval(a[4]), 0),
            33 => {
                if a[0] == a[1] {
                    self.fd(a[0])?;
                    return Ok(a[1]);
                }
                self.sys_dup3(a[0], a[1], 0)
            }
            37 => {
                let now = self.now();
                let t = &mut self.proc_mut().itimer;
                let left = if t.at == 0 { 0 } else { t.at.saturating_sub(now).div_ceil(1_000_000_000) };
                let at = if a[0] as u32 == 0 { 0 } else { now + a[0] as u32 as u64 * 1_000_000_000 };
                *t = Itimer { at, ..Default::default() };
                if at != 0 {
                    self.m.timer_at(at);
                }
                Ok(left)
            }
            78 => self.sys_getdents(a[0], a[1], a[2], true),
            213 => Err(Errno::EINVAL),
            // Not an address of a program: the host would end the process that loads it.
            // The control of `arch_prctl_with_bad_addresses` (abi.rs): PK_ANYBASE=1 takes any.
            158 if matches!(a[0], 0x1001 | 0x1002) && a[1] >= BASE_END && snowglob_flurry::mem::switch("PK_ANYBASE").is_err() => {
                Err(Errno::EPERM)
            }
            158 => match a[0] {
                0x1002 => {
                    regs!(self).x[FS] = a[1];
                    Ok(0)
                }
                0x1001 => {
                    regs!(self).x[GS] = a[1];
                    Ok(0)
                }
                0x1003 | 0x1004 => {
                    let v = regs!(self).x[if a[0] == 0x1003 { FS } else { GS }];
                    self.put_u64(a[1], v)?;
                    Ok(0)
                }
                _ => Err(Errno::EINVAL),
            },
            201 => {
                let t = self.wall() / 1_000_000_000;
                if a[0] != 0 {
                    self.put_u64(a[0], t)?;
                }
                Ok(t)
            }
            132 | 235 | 261 => {
                let (dfd, path, times) = if nr == 261 { (a[0], a[1], a[2]) } else { (CWD, a[0], a[1]) };
                let mut t = [snowglob_fs::SetTime::Now; 2];
                if times != 0 {
                    let mut all = [(0, 0); 2];
                    for (k, t) in all.iter_mut().enumerate() {
                        let at = times.wrapping_add((k as u64).wrapping_mul(if nr == 132 { 8 } else { 16 }));
                        *t = (self.get_u64(at)? as i64, if nr == 132 { 0 } else { self.get_u64(at.wrapping_add(8))? });
                    }
                    if all.iter().any(|t| t.1 >= 1_000_000) {
                        return Err(Errno::EINVAL);
                    }
                    t = all.map(|(s, us)| {
                        snowglob_fs::SetTime::At(s.saturating_mul(1_000_000_000).saturating_add((us as i64).saturating_mul(1000)))
                    });
                }
                // As on Linux only after the times.
                let i = self.at_ino(dfd, path, 0)?;
                let c = self.cred();
                self.fsw().utimens(i, t[0], t[1], &c)?;
                self.m.note(i, crate::inotify::ATTRIB);
                Ok(0)
            }
            _ => Err(Errno::ENOSYS),
        }
    }
}
