//! For tests that look at the processes a program started: `#[path = "../../children.rs"] mod children;`

/// The children of a process, of all its threads. Not from /proc/PID/task/TID/children, which kernels built without CONFIG_PROC_CHILDREN
/// don't have: there every process seemed to have none.
pub fn children(of: u32) -> Vec<u32> {
    let all = std::fs::read_dir("/proc").unwrap().flatten().filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok());
    // "PID (NAME) STATE PARENT ...", and a name may hold anything, brackets too.
    let parent = |p: &u32| std::fs::read_to_string(format!("/proc/{p}/stat")).ok()?.rsplit_once(") ")?.1.split(' ').nth(1)?.parse().ok();
    all.filter(|p| parent(p) == Some(of)).collect()
}
