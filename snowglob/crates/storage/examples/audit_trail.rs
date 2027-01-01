use snowglob_flake::{Frame, PAGE_SIZE};
use snowglob_fs::{Cred, Errno, Fs, Ino, Kind, PageSink, SetTime, ROOT};
use snowglob_storage::image::{absorb, ImageFile, Pages};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::env;
use std::fmt::Write as _;
use std::fs as host;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const FIXED_TIME_NS: i64 = 1_700_000_000_000_000_000;
const PAGE_RECORD: u8 = b'P';
const COMMIT_RECORD: u8 = b'C';
const PAGE_BATCH: usize = 256;
const STEPS: &[&str] = &[
    "find shop tests tools native -type f | sort && git status --short",
    "python3 -m unittest discover -s tests -v",
    "printf '\\n# revision %s\\n' \"$CYCLE\" >> shop/pricing.py",
    "python3 -m unittest discover -s tests -v",
    "git diff --stat && git add -A && git commit -qm \"source $CYCLE\"",
    "mkdir -p build && python3 tools/report.py > build/report-$CYCLE.txt",
    "make -C native clean",
    "make -C native all && ./native/calc 20 22 | grep -q 42",
    "printf '\\nvolatile int audit_revision_%s = %s;\\n' \"$CYCLE\" \"$CYCLE\" >> native/calc.c",
    "make -C native all && ./native/calc 20 22 | grep -q 42",
    "python3 tools/analyse.py data/access.log build/summary-$CYCLE.json",
    "python3 -m compileall -q shop tools tests && python3 -m unittest discover -s tests",
    "git add -A && git commit -qm \"native $CYCLE\"",
    "python3 tools/append_log.py data/access.log \"$CYCLE\" && grep ' 500 ' data/access.log | head -5 > build/grep-$CYCLE.txt",
    "rm -rf build && mkdir build && git status --short && grep -R -n 'def ' shop tests tools | head -20",
];

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn error(e: impl std::fmt::Debug) -> io::Error {
    io::Error::other(format!("{e:?}"))
}

fn retained_indices(times_ms: &[u64], every_ms: u64) -> Vec<usize> {
    if times_ms.is_empty() {
        return vec![];
    }
    let mut out = vec![0];
    let mut next = times_ms[0].saturating_add(every_ms);
    for (i, &at) in times_ms.iter().enumerate().take(times_ms.len().saturating_sub(1)).skip(1) {
        if at >= next {
            out.push(i);
            next = at.saturating_add(every_ms);
        }
    }
    if times_ms.len() > 1 && out.last() != Some(&(times_ms.len() - 1)) {
        out.push(times_ms.len() - 1);
    }
    out
}

fn changed_chunks(old: &[u8], new: &[u8]) -> Vec<(u64, Vec<u8>)> {
    let mut out = vec![];
    for at in (0..old.len().max(new.len())).step_by(PAGE_SIZE) {
        let end = at.saturating_add(PAGE_SIZE);
        let before = old.get(at..end.min(old.len())).unwrap_or(&[]);
        let after = new.get(at..end.min(new.len())).unwrap_or(&[]);
        if before != after {
            out.push((at as u64, after.to_vec()));
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HostKind {
    File,
    Dir,
    Symlink,
}

#[derive(Clone, Copy)]
struct HostEntry {
    kind: HostKind,
    dev: u64,
    ino: u64,
    mode: u32,
    mtime_ns: i64,
}

impl HostEntry {
    fn identity(self) -> (HostKind, u64, u64) {
        (self.kind, self.dev, self.ino)
    }
}

#[derive(Default)]
struct Importer {
    entries: BTreeMap<PathBuf, HostEntry>,
}

fn nanoseconds(sec: i64, nsec: i64) -> i64 {
    sec.saturating_mul(1_000_000_000).saturating_add(nsec)
}

fn scan(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, HostEntry>) -> Result<()> {
    let mut entries = host::read_dir(dir)?.collect::<std::result::Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let meta = host::symlink_metadata(&path)?;
        let file_type = meta.file_type();
        let kind = if file_type.is_dir() {
            HostKind::Dir
        } else if file_type.is_file() {
            HostKind::File
        } else if file_type.is_symlink() {
            HostKind::Symlink
        } else {
            return Err(format!("unsupported file type at {}", path.display()).into());
        };
        let relative = path.strip_prefix(root)?.to_path_buf();
        out.insert(
            relative,
            HostEntry {
                kind,
                dev: meta.dev(),
                ino: meta.ino(),
                mode: meta.permissions().mode() & 0o7777,
                mtime_ns: nanoseconds(meta.mtime(), meta.mtime_nsec()),
            },
        );
        if kind == HostKind::Dir {
            scan(root, &path, out)?;
        }
    }
    Ok(())
}

fn resolve(fs: &Fs, path: &Path) -> std::result::Result<Ino, Errno> {
    let cred = Cred::root();
    let mut ino = ROOT;
    for part in path.iter() {
        ino = fs.resolve(ino, part.as_bytes(), false, &cred)?;
    }
    Ok(ino)
}

fn parent(fs: &Fs, path: &Path) -> Result<(Ino, Vec<u8>)> {
    let dir = resolve(fs, path.parent().unwrap_or_else(|| Path::new(""))).map_err(error)?;
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing file name"))?;
    Ok((dir, name.as_bytes().to_vec()))
}

fn remove(fs: &mut Fs, path: &Path) -> Result<()> {
    let ino = match resolve(fs, path) {
        Ok(ino) => ino,
        Err(Errno::ENOENT) => return Ok(()),
        Err(e) => return Err(error(e).into()),
    };
    let kind = fs.stat(ino).map_err(error)?.kind;
    let (dir, name) = parent(fs, path)?;
    let cred = Cred::root();
    if kind == Kind::Dir {
        fs.rmdir(dir, &name, &cred).map_err(error)?;
    } else {
        fs.unlink(dir, &name, &cred).map_err(error)?;
    }
    Ok(())
}

fn create(fs: &mut Fs, root: &Path, path: &Path, entry: HostEntry) -> Result<Ino> {
    let (dir, name) = parent(fs, path)?;
    let cred = Cred::root();
    match entry.kind {
        HostKind::File => fs.create(dir, &name, entry.mode, &cred).map_err(error).map_err(Into::into),
        HostKind::Dir => fs.mkdir(dir, &name, entry.mode, &cred).map_err(error).map_err(Into::into),
        HostKind::Symlink => {
            let target = host::read_link(root.join(path))?;
            fs.symlink(dir, &name, target.as_os_str().as_bytes(), &cred).map_err(error).map_err(Into::into)
        }
    }
}

fn read_fs_file(fs: &Fs, ino: Ino) -> Result<Vec<u8>> {
    let size = usize::try_from(fs.stat(ino).map_err(error)?.size)?;
    let mut out = vec![0; size];
    let mut at = 0;
    while at < size {
        let n = fs.read_at(ino, at as u64, &mut out[at..]).map_err(error)?;
        if n == 0 {
            break;
        }
        at += n;
    }
    out.truncate(at);
    Ok(out)
}

impl Importer {
    fn import(&mut self, fs: &mut Fs, root: &Path) -> Result<()> {
        let mut current = BTreeMap::new();
        scan(root, root, &mut current)?;
        fs.set_time(FIXED_TIME_NS);
        let cred = Cred::root();
        let mut removed: Vec<_> = self.entries.keys().filter(|path| !current.contains_key(*path)).cloned().collect();
        removed.sort_by_key(|path| Reverse(path.components().count()));
        for path in removed {
            remove(fs, &path)?;
        }
        let mut paths: Vec<_> = current.keys().cloned().collect();
        paths.sort_by_key(|path| path.components().count());
        for path in &paths {
            let entry = current[path];
            let previous = self.entries.get(path).copied();
            let existing = resolve(fs, path).ok();
            let replaced = existing.is_some() && previous.is_none_or(|old| old.identity() != entry.identity());
            if replaced {
                remove(fs, path)?;
            }
            let mut ino = match existing {
                Some(ino) if !replaced => ino,
                _ => create(fs, root, path, entry)?,
            };
            let is_new = replaced || previous.is_none();
            match entry.kind {
                HostKind::File => {
                    let new_data = host::read(root.join(path))?;
                    let old_data = if is_new { vec![] } else { read_fs_file(fs, ino)? };
                    for (at, data) in changed_chunks(&old_data, &new_data) {
                        if !data.is_empty() {
                            fs.write_at(ino, at, &data).map_err(error)?;
                        }
                    }
                    if old_data.len() != new_data.len() {
                        fs.truncate(ino, new_data.len() as u64).map_err(error)?;
                    }
                    if fs.stat(ino).map_err(error)?.mode != entry.mode {
                        fs.chmod(ino, entry.mode, &cred).map_err(error)?;
                    }
                    if is_new || old_data != new_data || previous.is_some_and(|old| old.mtime_ns != entry.mtime_ns) {
                        fs.utimens(ino, SetTime::At(entry.mtime_ns), SetTime::At(entry.mtime_ns), &cred).map_err(error)?;
                    }
                }
                HostKind::Symlink => {
                    let target = host::read_link(root.join(path))?;
                    if !is_new && fs.readlink(ino).map_err(error)? != target.as_os_str().as_bytes() {
                        remove(fs, path)?;
                        ino = create(fs, root, path, entry)?;
                    }
                    if is_new || previous.is_some_and(|old| old.mtime_ns != entry.mtime_ns) {
                        fs.utimens(ino, SetTime::At(entry.mtime_ns), SetTime::At(entry.mtime_ns), &cred).map_err(error)?;
                    }
                }
                HostKind::Dir => {
                    if fs.stat(ino).map_err(error)?.mode != entry.mode {
                        fs.chmod(ino, entry.mode, &cred).map_err(error)?;
                    }
                }
            }
        }
        for path in paths.iter().rev() {
            let entry = current[path];
            if entry.kind != HostKind::Dir {
                continue;
            }
            let previous = self.entries.get(path).copied();
            if previous.is_none_or(|old| old.mtime_ns != entry.mtime_ns || old.mode != entry.mode) {
                let ino = resolve(fs, path).map_err(error)?;
                fs.utimens(ino, SetTime::At(entry.mtime_ns), SetTime::At(entry.mtime_ns), &cred).map_err(error)?;
            }
        }
        self.entries = current;
        Ok(())
    }
}

fn mix(mut hash: u64, data: &[u8]) -> u64 {
    hash = snowglob_fs::hash(&hash.to_le_bytes());
    snowglob_fs::hash(&[&hash.to_le_bytes(), data].concat())
}

fn fingerprint(fs: &Fs) -> Result<u64> {
    fn walk(fs: &Fs, ino: Ino, hash: &mut u64) -> Result<()> {
        let stat = *fs.stat(ino).map_err(error)?;
        *hash = mix(*hash, format!("{stat:?}").as_bytes());
        match stat.kind {
            Kind::File => *hash = mix(*hash, &read_fs_file(fs, ino)?),
            Kind::Symlink => *hash = mix(*hash, fs.readlink(ino).map_err(error)?),
            Kind::Dir => {
                let mut entries: Vec<_> = fs
                    .readdir(ino, 0)
                    .map_err(error)?
                    .filter(|e| e.name != b"." && e.name != b"..")
                    .map(|e| (e.name.to_vec(), e.ino))
                    .collect();
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                for (name, child) in entries {
                    *hash = mix(*hash, &name);
                    walk(fs, child, hash)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    let mut hash = snowglob_fs::hash(b"audit-trail-v1");
    walk(fs, ROOT, &mut hash)?;
    Ok(hash)
}

struct Snapshot {
    at_ms: u64,
    fs: Fs,
    fingerprint: u64,
}

fn snapshot(fs: &Fs, at_ms: u64) -> Result<Snapshot> {
    let fs = unsafe { snowglob_flake::at_rest(|| fs.clone()) };
    let fingerprint = unsafe { snowglob_flake::at_rest(|| fingerprint(&fs)) }?;
    Ok(Snapshot { at_ms, fs, fingerprint })
}

#[derive(Default)]
struct ChainPager {
    ids: HashMap<u32, (u64, Frame)>,
    next: u64,
}

struct ChainSink<'a> {
    pager: &'a mut ChainPager,
    seen: HashMap<u32, u64>,
    fresh: Vec<(u64, Frame)>,
}

impl PageSink for ChainSink<'_> {
    fn page(&mut self, frame: &Frame) -> u64 {
        if let Some(id) = self.seen.get(&frame.index()) {
            return *id;
        }
        let id = match self.pager.ids.get(&frame.index()) {
            Some((id, _)) => *id,
            None => {
                self.pager.next += 1;
                let id = self.pager.next;
                self.pager.ids.insert(frame.index(), (id, frame.clone()));
                self.fresh.push((id, frame.clone()));
                id
            }
        };
        self.seen.insert(frame.index(), id);
        id
    }
}

impl ChainPager {
    fn encode(&mut self, fs: &Fs, base: Option<&Fs>) -> (Vec<Vec<u8>>, usize, usize) {
        let mut meta = vec![COMMIT_RECORD];
        let mut sink = ChainSink { pager: self, seen: HashMap::new(), fresh: vec![] };
        fs.encode_pages(base, &mut meta, &mut sink);
        let ChainSink { fresh, .. } = sink;
        let fresh_pages = fresh.len();
        let metadata_bytes = meta.len();
        let mut records = vec![];
        for batch in fresh.chunks(PAGE_BATCH) {
            let mut body = Vec::with_capacity(1 + batch.len() * (8 + PAGE_SIZE));
            body.push(PAGE_RECORD);
            for (id, frame) in batch {
                body.extend_from_slice(&id.to_le_bytes());
                let mut page = [0; PAGE_SIZE];
                assert!(frame.peek(&mut page), "a page could not be read");
                body.extend_from_slice(&page);
            }
            records.push(body);
        }
        records.push(meta);
        (records, fresh_pages, metadata_bytes)
    }
}

struct Sample {
    source_index: usize,
    at_ms: u64,
    bytes: u64,
    fresh_pages: usize,
    metadata_bytes: usize,
}

struct Chain {
    name: String,
    samples: Vec<Sample>,
    base_bytes: u64,
    diff_bytes: u64,
    total_bytes: u64,
    allocated_bytes: u64,
}

fn measure_chain(name: &str, snapshots: &[Snapshot], indices: &[usize], path: &Path) -> Result<Chain> {
    let mut image = ImageFile::create(path)?;
    let mut pager = ChainPager::default();
    let mut pages = Pages::default();
    let mut samples = vec![];
    let mut base_bytes = 0;
    let mut previous: Option<usize> = None;
    for (position, &source_index) in indices.iter().enumerate() {
        let base = previous.map(|index| &snapshots[index].fs);
        let (records, fresh_pages, metadata_bytes) = unsafe { snowglob_flake::at_rest(|| pager.encode(&snapshots[source_index].fs, base)) };
        let mut commit = None;
        for body in &records {
            if let Some(meta) = absorb(body, &mut pages) {
                commit = Some(meta.to_vec());
            }
        }
        let commit = commit.ok_or_else(|| io::Error::other("missing commit record"))?;
        let decoded = unsafe { snowglob_flake::at_rest(|| Fs::decode_pages(base, &commit, &mut pages)) }
            .ok_or_else(|| io::Error::other(format!("snapshot {} did not decode", snapshots[source_index].at_ms)))?;
        let decoded_fingerprint = unsafe { snowglob_flake::at_rest(|| fingerprint(&decoded)) }?;
        if decoded_fingerprint != snapshots[source_index].fingerprint {
            return Err(format!("snapshot {} changed while decoding", snapshots[source_index].at_ms).into());
        }
        let before = image.len();
        image.append(&records)?;
        let bytes = image.len() - before;
        if position == 0 {
            base_bytes = bytes;
        }
        samples.push(Sample { source_index, at_ms: snapshots[source_index].at_ms, bytes, fresh_pages, metadata_bytes });
        previous = Some(source_index);
    }
    let total_bytes = image.len();
    drop(image);
    let (_, meta, mut disk_pages) = ImageFile::load(path)?;
    let base = if indices.len() > 1 { Some(&snapshots[indices[indices.len() - 2]].fs) } else { None };
    let decoded = unsafe { snowglob_flake::at_rest(|| Fs::decode_pages(base, &meta, &mut disk_pages)) }
        .ok_or_else(|| io::Error::other("the final image on disk did not decode"))?;
    let decoded_fingerprint = unsafe { snowglob_flake::at_rest(|| fingerprint(&decoded)) }?;
    if decoded_fingerprint != snapshots[*indices.last().unwrap()].fingerprint {
        return Err("the final image on disk has the wrong contents".into());
    }
    Ok(Chain {
        name: name.into(),
        samples,
        base_bytes,
        diff_bytes: total_bytes - base_bytes,
        total_bytes,
        allocated_bytes: host::metadata(path)?.blocks() * 512,
    })
}

struct Opts {
    out: PathBuf,
    cycles: usize,
    interval_ms: u64,
    resample_ms: u64,
}

fn options() -> Result<Opts> {
    let mut opts = Opts { out: PathBuf::from("target/audit-trail"), cycles: 4, interval_ms: 1_000, resample_ms: 10_000 };
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, format!("{arg} needs a value")));
        match arg.as_str() {
            "--out" => opts.out = PathBuf::from(value()?),
            "--cycles" => opts.cycles = value()?.parse()?,
            "--interval-ms" => opts.interval_ms = value()?.parse()?,
            "--resample-ms" => opts.resample_ms = value()?.parse()?,
            _ => return Err(format!("unknown argument {arg}").into()),
        }
    }
    if opts.cycles == 0 || opts.interval_ms == 0 || opts.resample_ms == 0 {
        return Err("cycles and intervals must be positive".into());
    }
    Ok(opts)
}

fn put(root: &Path, path: &str, data: &str) -> Result<()> {
    let path = root.join(path);
    host::create_dir_all(path.parent().unwrap())?;
    host::write(path, data)?;
    Ok(())
}

fn run_command(root: &Path, command: &str, cycle: Option<usize>) -> Result<Duration> {
    let mut process = Command::new("sh");
    process.arg("-c").arg(command).current_dir(root);
    if let Some(cycle) = cycle {
        process.env("CYCLE", cycle.to_string());
    }
    let started = Instant::now();
    let out = process.output()?;
    if !out.status.success() {
        return Err(format!(
            "command failed ({}): {command}\nstdout:\n{}\nstderr:\n{}",
            out.status,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    }
    Ok(started.elapsed())
}

fn project(root: &Path) -> Result<()> {
    host::create_dir_all(root)?;
    put(root, "README.md", "# Audit workload\n\nA small Python and C project used by the storage prototype.\n")?;
    put(root, ".gitignore", "__pycache__/\n*.pyc\nbuild/\nnative/calc\nnative/*.o\n")?;
    put(root, "shop/__init__.py", "")?;
    put(
        root,
        "shop/pricing.py",
        "TIERS = [(100_000, 15), (50_000, 10), (10_000, 5)]\n\n\ndef discount_percent(total):\n    return next((p for limit, p in TIERS if total >= limit), 0)\n\n\ndef price(total):\n    return total - total * discount_percent(total) // 100\n",
    )?;
    put(
        root,
        "tests/test_pricing.py",
        "import unittest\nfrom shop.pricing import discount_percent, price\n\nclass PricingTest(unittest.TestCase):\n    def test_tiers(self):\n        self.assertEqual(discount_percent(100_000), 15)\n        self.assertEqual(discount_percent(50_000), 10)\n        self.assertEqual(discount_percent(10_000), 5)\n        self.assertEqual(discount_percent(1), 0)\n\n    def test_price(self):\n        self.assertEqual(price(100_000), 85_000)\n        self.assertEqual(price(1_000), 1_000)\n\nif __name__ == '__main__':\n    unittest.main()\n",
    )?;
    put(
        root,
        "tools/report.py",
        "from pathlib import Path\ntext = Path('shop/pricing.py').read_text()\nprint(f'pricing lines: {len(text.splitlines())}')\nprint(f'pricing bytes: {len(text)}')\n",
    )?;
    put(
        root,
        "tools/analyse.py",
        "import json\nimport sys\nfrom collections import Counter\ncounts = Counter()\nwith open(sys.argv[1]) as source:\n    for line in source:\n        counts[line.split()[2]] += 1\nwith open(sys.argv[2], 'w') as out:\n    json.dump(counts, out, sort_keys=True)\n    out.write('\\n')\n",
    )?;
    put(
        root,
        "tools/append_log.py",
        "import sys\ncycle = sys.argv[2]\nwith open(sys.argv[1], 'a') as out:\n    for i in range(200):\n        status = 500 if i % 7 == 0 else 200\n        out.write(f'10.0.0.{i % 256} - - [01/Jan/2027:00:00:{i % 60:02d} +0000] \"GET /item/{i} HTTP/1.1\" {status} {100 + i} cycle={cycle}\\n')\n",
    )?;
    put(
        root,
        "native/calc.c",
        "#include <stdio.h>\n#include <stdlib.h>\nint main(int argc, char **argv) {\n    if (argc != 3) return 2;\n    printf(\"%ld\\n\", strtol(argv[1], 0, 10) + strtol(argv[2], 0, 10));\n    return 0;\n}\n",
    )?;
    put(root, "native/Makefile", "CC ?= cc\nCFLAGS ?= -O2 -g\n\n.PHONY: all clean\nall: calc\n\ncalc: calc.c\n\t$(CC) $(CFLAGS) -o calc calc.c\n\nclean:\n\trm -f calc\n")?;
    let mut log = String::new();
    for i in 0..500 {
        let status = if i % 7 == 0 { 500 } else { 200 };
        log.push_str(&format!(
            "10.0.0.{} - - [01/Jan/2027:00:00:{:02} +0000] \"GET /item/{} HTTP/1.1\" {} {}\n",
            i % 256,
            i % 60,
            i,
            status,
            100 + i
        ));
    }
    put(root, "data/access.log", &log)?;
    host::create_dir_all(root.join("build"))?;
    run_command(
        root,
        "git init -q && git config user.name benchmark && git config user.email benchmark@localhost && git add -A && git commit -qm initial",
        None,
    )?;
    Ok(())
}

struct StepRun {
    cycle: usize,
    step: usize,
    command: String,
    elapsed_ms: u128,
}

fn mib(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

fn report(
    opts: &Opts,
    snapshots: &[Snapshot],
    chains: &[Chain],
    runs: &[StepRun],
    wall: Duration,
    final_usage: snowglob_fs::Usage,
) -> String {
    let mut out = String::new();
    let changed = snapshots.windows(2).filter(|pair| pair[0].fingerprint != pair[1].fingerprint).count();
    writeln!(out, "# Copy-on-write audit-trail storage prototype").unwrap();
    writeln!(out).unwrap();
    writeln!(out, "- Workload: {} real shell/Python unittest/Git/C make steps in {} cycle(s)", runs.len(), opts.cycles).unwrap();
    writeln!(
        out,
        "- Capture: {} snapshots including the initial state; target interval {} ms; wall time {:.3} s",
        snapshots.len(),
        opts.interval_ms,
        wall.as_secs_f64()
    )
    .unwrap();
    writeln!(out, "- Changed snapshots: {changed}; final workspace: {} bytes in {} inodes", final_usage.bytes, final_usage.inodes).unwrap();
    writeln!(out, "- Resampling: first snapshot at least {} ms after the previous retained one, plus the final state", opts.resample_ms)
        .unwrap();
    writeln!(out).unwrap();
    writeln!(out, "| retention | snapshots | base MiB | diff MiB | total MiB | allocated MiB | mean diff KiB | max diff KiB |").unwrap();
    writeln!(out, "|---|---:|---:|---:|---:|---:|---:|---:|").unwrap();
    for chain in chains {
        let diffs = chain.samples.iter().skip(1).map(|s| s.bytes).collect::<Vec<_>>();
        let mean = if diffs.is_empty() { 0.0 } else { chain.diff_bytes as f64 / diffs.len() as f64 / 1024.0 };
        let max = diffs.iter().max().copied().unwrap_or(0);
        writeln!(
            out,
            "| {} | {} | {:.3} | {:.3} | {:.3} | {:.3} | {:.1} | {:.1} |",
            chain.name,
            chain.samples.len(),
            mib(chain.base_bytes),
            mib(chain.diff_bytes),
            mib(chain.total_bytes),
            mib(chain.allocated_bytes),
            mean,
            max as f64 / 1024.0
        )
        .unwrap();
    }
    writeln!(out).unwrap();
    writeln!(out, "The diff columns exclude the initial base image; total includes it. Allocated bytes are the host filesystem's allocated blocks for the image file.").unwrap();
    writeln!(out).unwrap();
    writeln!(out, "## Scope and caveats").unwrap();
    writeln!(out).unwrap();
    writeln!(out, "- This measures one Linux workspace's files, not RAM, processes, or a whole computer.").unwrap();
    writeln!(out, "- Real commands run natively at command boundaries. A path-based importer reconciles them into snowglob's copy-on-write filesystem; this is not a kernel-level live capture.").unwrap();
    writeln!(out, "- The image writer uses 4 KiB page payloads, page IDs, filesystem metadata, and 8-byte record headers. It has no compression, encryption, WAL marks, or retention garbage collection.").unwrap();
    writeln!(out, "- Access times are normalized to modification times and change times are fixed, so observation and timestamp noise do not inflate the result. Inode replacements and changed 4 KiB chunks are preserved.").unwrap();
    writeln!(out, "- Every retained snapshot is decoded and fingerprint-checked during writing; the final state is decoded again from the file on disk.").unwrap();
    out
}

fn main() -> Result<()> {
    let opts = options()?;
    if opts.out.exists() {
        return Err(format!("{} already exists; choose a new --out", opts.out.display()).into());
    }
    host::create_dir_all(&opts.out)?;
    let work = opts.out.join("work");
    project(&work)?;
    let mut importer = Importer::default();
    let mut live = Fs::new();
    importer.import(&mut live, &work)?;
    unsafe { snowglob_flake::at_rest(|| live.freeze()) };
    let mut snapshots = vec![snapshot(&live, 0)?];
    let started = Instant::now();
    let mut runs = vec![];
    for cycle in 1..=opts.cycles {
        for (step, command) in STEPS.iter().enumerate() {
            let elapsed = run_command(&work, command, Some(cycle))?;
            runs.push(StepRun { cycle, step, command: (*command).into(), elapsed_ms: elapsed.as_millis() });
            let number = runs.len() as u64;
            let target = started + Duration::from_millis(number * opts.interval_ms);
            if let Some(left) = target.checked_duration_since(Instant::now()) {
                thread::sleep(left);
            }
            importer.import(&mut live, &work)?;
            snapshots.push(snapshot(&live, started.elapsed().as_millis() as u64)?);
        }
    }
    let wall = started.elapsed();
    let times: Vec<_> = snapshots.iter().map(|s| s.at_ms).collect();
    let raw_indices: Vec<_> = (0..snapshots.len()).collect();
    let resampled_indices = retained_indices(&times, opts.resample_ms);
    let raw = measure_chain("every snapshot", &snapshots, &raw_indices, &opts.out.join("every.img"))?;
    let resampled = measure_chain("resampled", &snapshots, &resampled_indices, &opts.out.join("resampled.img"))?;
    let chains = [raw, resampled];
    let result = report(&opts, &snapshots, &chains, &runs, wall, live.usage());
    host::write(opts.out.join("results.md"), &result)?;
    let mut samples = String::from("chain,source_index,at_ms,bytes,fresh_pages,metadata_bytes\n");
    for chain in &chains {
        for sample in &chain.samples {
            writeln!(
                samples,
                "{},{},{},{},{},{}",
                chain.name, sample.source_index, sample.at_ms, sample.bytes, sample.fresh_pages, sample.metadata_bytes
            )
            .unwrap();
        }
    }
    host::write(opts.out.join("samples.csv"), samples)?;
    let mut workload = String::from("cycle,step,elapsed_ms,command\n");
    for run in &runs {
        writeln!(workload, "{},{},{},{:?}", run.cycle, run.step, run.elapsed_ms, run.command).unwrap();
    }
    host::write(opts.out.join("workload.csv"), workload)?;
    print!("{result}");
    println!("\nRaw data and images: {}", opts.out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampling_keeps_endpoints_and_spacing() {
        assert_eq!(retained_indices(&[0, 1_000, 2_000, 9_000, 10_000, 11_000, 20_000, 21_000], 10_000), [0, 4, 6, 7]);
        assert_eq!(retained_indices(&[0, 1_000, 2_000], 10_000), [0, 2]);
        assert_eq!(retained_indices(&[0], 10_000), [0]);
        assert!(retained_indices(&[], 10_000).is_empty());
    }

    #[test]
    fn imports_write_only_changed_chunks() {
        let old = vec![b'a'; 8192];
        let mut new = old.clone();
        new[4096] = b'b';
        let chunks = changed_chunks(&old, &new);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].0, 4096);
        assert_eq!(chunks[0].1, new[4096..]);
        assert!(changed_chunks(&old, &old).is_empty());
        assert_eq!(changed_chunks(&old, &old[..5000])[0], (4096, old[4096..5000].to_vec()));
        assert_eq!(changed_chunks(&old[..5000], &old)[0], (4096, old[4096..].to_vec()));
    }
}
