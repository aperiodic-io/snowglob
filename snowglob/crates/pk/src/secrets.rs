//! `pk secrets ROOT`: a program that has used OpenSSL's generator before the snapshot must not draw the same numbers in every instance.
//! ROOT has python3 (the container xpy). Plain clones are the same machine and must repeat each other; that shows that the test looks at the generator.
use crate::*;
const PROGRAM: &str = "import os,ssl,time
ssl.RAND_bytes(8); open('/tmp/ready','w').write('x')
while not os.path.exists('/tmp/go'): time.sleep(0.01)
open('/tmp/t','w').write(ssl.RAND_bytes(16).hex()+' '+str(os.getpid())); os.rename('/tmp/t','/tmp/r')";

pub fn main(a: &[String]) {
    let sh = |c: String| spec(&["/bin/sh".into(), "-c".into(), c], 0);
    native::NCPU.store(4, Relaxed);
    let (s, t) = smp(image(&a[0]), 4);
    let (st, out, _) = exec(&s, sh(format!("rm -f /tmp/go /tmp/r /tmp/ready; python3 -c \"{PROGRAM}\" >/dev/null 2>&1 & i=0; while [ ! -s /tmp/ready ] && [ $i -lt 500 ]; do sleep 0.02; i=$((i+1)); done; cat /tmp/ready")), false);
    assert!(st == 0 && out == b"x", "the program did not start");
    s.freeze();
    let base = s.with(|m, _| m.clone());
    s.thaw();
    s.finish(t);
    let ask = |m: Machine| {
        let (s, t) = smp(m, 4);
        let (_, out, _) = exec(
            &s,
            sh("touch /tmp/go; i=0; while [ ! -s /tmp/r ] && [ $i -lt 500 ]; do sleep 0.02; i=$((i+1)); done; cat /tmp/r".into()),
            false,
        );
        s.finish(t);
        let s = String::from_utf8(out).unwrap();
        let (r, pid) = s.split_once(' ').expect("no answer");
        (r.to_string(), pid.to_string())
    };
    let v = [
        ask(unsafe { snowglob_flake::at_rest(|| base.instantiate([1; 32])) }),
        ask(unsafe { snowglob_flake::at_rest(|| base.instantiate([2; 32])) }),
        ask(unsafe { snowglob_flake::at_rest(|| base.instantiate([2; 32]).instantiate([3; 32])) }),
        ask(unsafe { crate::twin(&base) }),
        ask(unsafe { crate::twin(&base) }),
    ];
    let differ = (0..4).all(|i| (0..i).all(|k| v[i].0 != v[k].0));
    let (repeat, pids) = (v[3].0 == v[4].0, v.iter().all(|x| x.1 == v[0].1));
    println!(
        "{} secrets: instances draw different numbers {differ}, clones the same {repeat}, everybody sees the real pid {pids}",
        if differ && repeat && pids { "ok" } else { "WRONG" }
    );
    std::process::exit(!(differ && repeat && pids) as i32);
}
