//! Images from files: what is good is kept whole, what is not leaves nothing behind.
mod common;
use common::*;
use serde_json::{json, Value};
use snowglob_mold::{pull, read_file, Digest, Images, Loaded, PullRequest};
use std::path::{Path, PathBuf};

struct Dir(PathBuf);
impl Dir {
    fn new(n: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("snowglob-local-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn req(&self, image: &str) -> PullRequest {
        let mut r = PullRequest::new(image);
        r.images = Some(self.0.join("images"));
        r
    }
    fn load(&self, tar: &[u8], name: Option<&str>) -> Result<Vec<Loaded>, String> {
        let f = self.0.join("file");
        std::fs::write(&f, tar).unwrap();
        self.load_file(&f, name)
    }
    fn load_file(&self, f: &Path, name: Option<&str>) -> Result<Vec<Loaded>, String> {
        Images::new(self.0.join("images")).load(f, name, &self.req("")).map_err(|e| e.to_string())
    }
    fn text(&self, image: &str) -> Result<String, String> {
        let i = pull(&self.req(image)).map_err(|e| e.to_string())?;
        Ok(String::from_utf8(read_file(&i.fs, "/v", 100).unwrap_or_default()).unwrap())
    }
    /// Files kept, in all: blobs and the rest.
    fn kept(&self) -> usize {
        fn count(d: &Path) -> usize {
            let l = std::fs::read_dir(d).into_iter().flatten().flatten();
            l.map(|e| if e.path().is_dir() { count(&e.path()) } else { (e.file_name() != "lock") as usize }).sum()
        }
        count(&self.0.join("images"))
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn layer(v: &str) -> Vec<u8> {
    T::new().file("v", v.as_bytes()).end()
}
fn config(layers: &[&[u8]]) -> Vec<u8> {
    let ids: Vec<_> = layers.iter().map(|l| Digest::of(l).to_string()).collect();
    json!({"os": "linux", "architecture": "amd64", "config": {"Env": ["A=b"]}, "rootfs": {"diff_ids": ids}}).to_string().into_bytes()
}
/// As Docker before version 25 saves them: plain layers, a directory for each.
fn docker(images: &[(&[&str], &str)]) -> T {
    let (mut t, mut list) = (T::new(), vec![]);
    for (i, (names, v)) in images.iter().enumerate() {
        let (l, dir) = (layer(v), format!("{i:064x}"));
        let c = config(&[&l]);
        let cn = format!("{}.json", Digest::of(&c).hex);
        t = t.dir(&dir, 0o755).file(&format!("{dir}/layer.tar"), &l).file(&cn, &c);
        list.push(json!({"Config": cn, "RepoTags": names, "Layers": [format!("{dir}/layer.tar")]}));
    }
    t.file("manifest.json", json!(list).to_string().as_bytes())
}
/// The files of an OCI layout with one image, and the digest of its manifest.
fn oci(v: &str, annotations: Value) -> (Vec<(String, Vec<u8>)>, Digest) {
    let l = layer(v);
    let (z, c) = (gz(&l), config(&[&l]));
    let d = |b: &[u8]| json!({"mediaType": "x", "digest": Digest::of(b).to_string(), "size": b.len()});
    let m = json!({"schemaVersion": 2, "config": d(&c), "layers": [d(&z)]}).to_string().into_bytes();
    let mut e = d(&m);
    e["annotations"] = annotations;
    let ix = json!({"schemaVersion": 2, "manifests": [e]}).to_string().into_bytes();
    let mut out: Vec<_> = [&z, &c, &m].iter().map(|b| (format!("blobs/sha256/{}", Digest::of(b).hex), b.to_vec())).collect();
    out.push(("index.json".into(), ix));
    out.push(("oci-layout".into(), br#"{"imageLayoutVersion": "1.0.0"}"#.to_vec()));
    (out, Digest::of(&m))
}
fn packed(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    files.iter().fold(T::new(), |t, (n, b)| t.file(n, b)).end()
}

#[test]
fn archives_of_docker() {
    let d = Dir::new("docker");
    let l = d.load(&docker(&[(&["app:1", "example.com/team/app:x"], "one"), (&["app:2"], "two")]).end(), None).unwrap();
    assert_eq!(l.iter().map(|l| &l.name[..]).collect::<Vec<_>>(), ["app:1", "example.com/team/app:x", "app:2"]);
    assert!(l[0].digest == l[1].digest && l[0].digest != l[2].digest && l[0].usage.bytes == 4096);
    for (n, v) in [
        ("app:1", "one"),
        ("example.com/team/app:x", "one"),
        ("app:2", "two"),
        ("docker.io/library/app:2", "two"),
        (&l[2].digest.to_string(), "two"),
    ] {
        assert_eq!(d.text(&format!("local:{n}")).unwrap(), v, "{n}");
    }
    assert!(d.text("local:app").unwrap_err().contains("no loaded image is named \"app:latest\""));
    // The same name again, compressed as a whole: the new one, and nothing of the old one is left.
    let n = d.kept();
    d.load(&gz(&docker(&[(&["app:2"], "three")]).end()), None).unwrap();
    assert_eq!((d.text("local:app:2").unwrap(), d.kept()), ("three".into(), n));
    // No name in it: by digest, or as the caller says.
    let l = d.load(&docker(&[(&[], "four")]).end(), None).unwrap();
    assert_eq!(d.text(&format!("local:{}", l[0].name)).unwrap(), "four");
    d.load(&docker(&[(&["whatever:1"], "five")]).end(), Some("mine")).unwrap();
    assert_eq!(d.text("local:mine:latest").unwrap(), "five");
    assert!(d.text("local:whatever:1").is_err());
    // Without a name nothing remains.
    let all = Images::new(d.0.join("images"));
    let names: Vec<String> = all.list().unwrap().into_keys().collect();
    assert_eq!(names.len(), 5);
    assert!(!all.remove("nobody").unwrap());
    names.iter().for_each(|n| assert!(all.remove(n).unwrap()));
    assert_eq!(d.kept(), 1);
}
/// Layers that images share are links in some versions.
#[test]
fn links_between_layers() {
    let d = Dir::new("links");
    let l = layer("shared");
    let c = config(&[&l]);
    let m = |p: &str| json!([{"Config": "c.json", "RepoTags": ["a:1"], "Layers": [p]}]).to_string();
    let base = || T::new().file("x/layer.tar", &l).file("c.json", &c);
    d.load(&base().symlink("y/layer.tar", "../x/layer.tar").file("manifest.json", m("y/layer.tar").as_bytes()).end(), None).unwrap();
    assert_eq!(d.text("local:a:1").unwrap(), "shared");
    d.load(&base().link("z", "x/layer.tar").file("manifest.json", m("z").as_bytes()).end(), None).unwrap();
    // In a circle, out of the archive, and to a file of this computer.
    for to in ["y", "../../etc/passwd", "/etc/passwd"] {
        let e = d.load(&base().symlink("y", to).file("manifest.json", m("y").as_bytes()).end(), None).unwrap_err();
        assert!(e.contains("not in the file") || e.contains("leaves the root"), "{to}: {e}");
    }
}
#[test]
fn layouts() {
    let d = Dir::new("layouts");
    let (f, m) = oci("whole", json!({"io.containerd.image.name": "docker.io/library/app:3", "org.opencontainers.image.ref.name": "3"}));
    let l = d.load(&packed(&f), None).unwrap();
    assert_eq!((&l[0].name[..], &l[0].digest), ("app:3", &m));
    // Only a tag is no name.
    let (f, m) = oci("tag", json!({"org.opencontainers.image.ref.name": "latest"}));
    assert_eq!(d.load(&packed(&f), None).unwrap()[0].name, m.to_string());
    let (f, _) = oci("ref", json!({"org.opencontainers.image.ref.name": "quay.io/a/b:c"}));
    assert_eq!(d.load(&packed(&f), None).unwrap()[0].name, "quay.io/a/b:c");
    // Never packed. A link in the directory is not followed.
    let (f, _) = oci("dir", json!({}));
    let dir = d.0.join("layout");
    std::fs::create_dir_all(dir.join("blobs/sha256")).unwrap();
    f.iter().for_each(|(n, b)| std::fs::write(dir.join(n), b).unwrap());
    d.load_file(&dir, Some("dir")).unwrap();
    assert_eq!(d.text("local:dir").unwrap(), "dir");
    let blob = dir.join(&f[0].0);
    std::fs::rename(&blob, d.0.join("elsewhere")).unwrap();
    std::os::unix::fs::symlink(d.0.join("elsewhere"), &blob).unwrap();
    assert!(d.load_file(&dir, Some("dir")).unwrap_err().contains("missing"));
}
/// Every part is checked, and a file that is refused changes nothing.
#[test]
fn hostile_files() {
    let d = Dir::new("hostile");
    d.load(&docker(&[(&["good:1"], "good")]).end(), None).unwrap();
    let kept = d.kept();
    let (good, _) = oci("x", json!({"io.containerd.image.name": "good:1"}));
    let mut bad: Vec<(String, Vec<u8>, &str)> = vec![];
    for i in 0..4 {
        let mut f = good.clone();
        let n = f[i].1.len() / 2;
        f[i].1[n] ^= 1;
        bad.push((format!("a flipped bit in {i}"), packed(&f), ""));
        let mut f = good.clone();
        f.remove(i);
        bad.push((format!("without {i}"), packed(&f), if i < 3 { "missing" } else { "neither" }));
    }
    let l = layer("x");
    let other = layer("y");
    let one = |c: &[u8], cn: &str, names: Value, l: &[u8]| {
        let m = json!([{"Config": cn, "RepoTags": names, "Layers": ["l"]}]).to_string();
        T::new().file("l", l).file(cn, c).file("manifest.json", m.as_bytes()).end()
    };
    let c = config(&[&l]);
    bad.push(("another layer than the config says".into(), one(&c, "c", json!(["good:1"]), &other), "digest mismatch"));
    bad.push(("a config with a wrong name".into(), one(&c, &format!("{}.json", "0".repeat(64)), json!([]), &l), "digest mismatch"));
    for n in ["../../x:1", "/etc/x", "a b", "UPPER:1", "x\n:1", "a@sha256:00", "", &"n".repeat(5000)] {
        bad.push((format!("the name {:.20}", n), one(&c, "c", json!([n]), &l), "invalid image reference"));
    }
    let evil = T::new().symlink("s", "/etc").file("s/x", b"x").end();
    bad.push((
        "a layer that leaves its root".into(),
        one(&config(&[&T::new().file("../../x", b"").end()]), "c", json!(["e:1"]), &T::new().file("../../x", b"").end()),
        "leaves the root",
    ));
    bad.push(("a link that leads out of the image".into(), one(&config(&[&evil]), "c", json!(["link:1"]), &evil), "filesystem error"));
    bad.push((
        "two files of one name".into(),
        T::new().file("manifest.json", b"[]").file("./manifest.json", b"{}").end(),
        "two different files",
    ));
    bad.push(("no images".into(), T::new().file("manifest.json", b"[]").end(), "0 images"));
    bad.push(("not a list".into(), T::new().file("manifest.json", b"{}").end(), "malformed"));
    bad.push(("not JSON".into(), T::new().file("manifest.json", b"[[[").end(), "JSON"));
    bad.push(("something else".into(), b"hello".to_vec(), "neither"));
    bad.push(("an end too early".into(), docker(&[(&["good:1"], "x")]).0[..3000].to_vec(), "ends too early"));
    bad.push(("too many files".into(), (0..10_001).fold(T::new(), |t, i| t.symlink(&i.to_string(), "x")).end(), "more than 10000 files"));
    bad.push((
        "too many layers".into(),
        T::new()
            .file("c", &c)
            .file("l", &l)
            .file("manifest.json", json!([{"Config": "c", "Layers": vec!["l"; 600]}]).to_string().as_bytes())
            .end(),
        "more than 512 layers",
    ));
    for (what, tar, want) in bad {
        let e = d.load(&tar, None).map(|l| format!("accepted: {l:?}")).unwrap_or_else(|e| e);
        assert!(!e.starts_with("accepted") && e.contains(want), "{what}: {e}");
        assert_eq!((d.text("local:good:1").unwrap(), d.kept()), ("good".into(), kept), "{what}");
    }
    assert!(!Path::new("/etc/x").exists());
    // One name for two images.
    assert!(d.load(&docker(&[(&["a:1"], "a"), (&["b:1"], "b")]).end(), Some("n")).is_err());
}
/// The limits of a pull, for the file as it is and for what comes out of it.
#[test]
fn large_files() {
    let d = Dir::new("large");
    let zeros = vec![0; 80 << 20];
    let l = T::new().file("z", &zeros).end();
    let m = json!([{"Config": "c", "RepoTags": ["z:1"], "Layers": ["l"]}]).to_string();
    let tar = T::new().file("l", &gz(&l)).file("c", &config(&[&l])).file("manifest.json", m.as_bytes()).end();
    let bomb = gz(&T::new().file("junk", &zeros).file("junk2", &zeros).end());
    let load = |b: &[u8], change: &dyn Fn(&mut PullRequest)| {
        let f = d.0.join("file");
        std::fs::write(&f, b).unwrap();
        let mut r = d.req("");
        change(&mut r);
        let t = std::time::Instant::now();
        let e = Images::new(d.0.join("images")).load(&f, None, &r).map(|_| String::new()).unwrap_or_else(|e| e.to_string());
        assert!(t.elapsed().as_secs() < 20);
        e
    };
    let small = |r: &mut PullRequest| (r.max_bytes, r.max_unpacked_bytes) = (50 << 20, 50 << 20);
    let e = load(&tar, &small);
    assert!(e.contains("limit exceeded"), "{e}");
    assert!(load(&bomb, &small).contains("more in it than an image may have"));
    assert!(load(&tar, &|r| r.max_entries = 0).contains("more than 0 files"));
    assert!(load(&tar, &|r| r.timeout = Some(std::time::Duration::ZERO)).contains("the time for the pull is over"));
    assert_eq!((load(&tar, &|_| ()), d.text("local:z:1").is_ok()), (String::new(), true));
}
/// Killed in the middle of it: what is left goes at the next occasion, but not from under somebody who is at it.
#[test]
fn killed_while_loading() {
    let d = Dir::new("killed");
    d.load(&docker(&[(&["app:1"], "one")]).end(), None).unwrap();
    let (all, new) = (Images::new(d.0.join("images")), d.0.join("images/new"));
    std::fs::create_dir_all(new.join("blobs/sha256")).unwrap();
    let lock = std::fs::File::open(d.0.join("images/lock")).unwrap();
    lock.lock().unwrap();
    all.tidy();
    assert!(new.exists());
    drop(lock);
    all.tidy();
    assert!(!new.exists() && d.text("local:app:1").unwrap() == "one");
}
/// Damaged on the server's disk afterwards: noticed, not used.
#[test]
fn damaged_later() {
    let d = Dir::new("later");
    d.load(&docker(&[(&["app:1"], "one")]).end(), None).unwrap();
    for e in std::fs::read_dir(d.0.join("images/blobs/sha256")).unwrap() {
        let p = e.unwrap().path();
        let good = std::fs::read(&p).unwrap();
        let mut b = good.clone();
        b[good.len() / 2] ^= 4;
        std::fs::write(&p, b).unwrap();
        assert!(d.text("local:app:1").is_err());
        std::fs::write(&p, good).unwrap();
        assert_eq!(d.text("local:app:1").unwrap(), "one");
    }
}
