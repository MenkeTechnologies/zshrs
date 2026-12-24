//! fish's `ulimit` builtin (src/builtins/ulimit.rs).

use super::report;
use libc::{rlim_t, RLIM_INFINITY};

struct Resource {
    /// The option that names it.
    letter: char,
    long: &'static str,
    /// What it is here, `None` where the system has no such limit.
    id: Option<i32>,
    desc: &'static str,
    unit: rlim_t,
}

/// `RLIMIT_…` on the systems that have it.
macro_rules! on {
    ($name:ident: $($os:literal),+) => {{
        #[cfg(any($(target_os = $os),+))]
        { Some(libc::$name as i32) }
        #[cfg(not(any($(target_os = $os),+)))]
        { None }
    }};
}

/// In the order `ulimit -a` lists them.
fn resources() -> [Resource; 20] {
    let r = |letter, long, id, desc, unit| Resource { letter, long, id, desc, unit };
    [
        r('b', "socket-buffers", on!(RLIMIT_SBSIZE: "freebsd", "dragonfly"), "Maximum size of socket buffers", 1024),
        r('c', "core-size", Some(libc::RLIMIT_CORE as i32), "Maximum size of core files created", 1024),
        r('d', "data-size", Some(libc::RLIMIT_DATA as i32), "Maximum size of a process’s data segment", 1024),
        r('e', "nice", on!(RLIMIT_NICE: "linux"), "Control of maximum nice priority", 1),
        r('f', "file-size", Some(libc::RLIMIT_FSIZE as i32), "Maximum size of files created by the shell", 1024),
        r('i', "pending-signals", on!(RLIMIT_SIGPENDING: "linux"), "Maximum number of pending signals", 1),
        r('l', "lock-size", Some(libc::RLIMIT_MEMLOCK as i32), "Maximum size that may be locked into memory", 1024),
        r('m', "resident-set-size", on!(RLIMIT_RSS: "linux", "freebsd", "netbsd", "openbsd", "dragonfly"), "Maximum resident set size", 1024),
        r('n', "file-descriptor-count", Some(libc::RLIMIT_NOFILE as i32), "Maximum number of open file descriptors", 1),
        r('q', "queue-size", on!(RLIMIT_MSGQUEUE: "linux"), "Maximum bytes in POSIX message queues", 1024),
        r('r', "realtime-priority", on!(RLIMIT_RTPRIO: "linux"), "Maximum realtime scheduling priority", 1),
        r('s', "stack-size", Some(libc::RLIMIT_STACK as i32), "Maximum stack size", 1024),
        r('t', "cpu-time", Some(libc::RLIMIT_CPU as i32), "Maximum amount of CPU time in seconds", 1),
        r('u', "process-count", Some(libc::RLIMIT_NPROC as i32), "Maximum number of processes available to current user", 1),
        r('v', "virtual-memory-size", Some(libc::RLIMIT_AS as i32), "Maximum amount of virtual memory available to each process", 1024),
        r('w', "swap-size", on!(RLIMIT_SWAP: "freebsd"), "Maximum swap space", 1024),
        r('y', "realtime-maxtime", on!(RLIMIT_RTTIME: "linux"), "Maximum contiguous realtime CPU time", 1),
        r('K', "kernel-queues", on!(RLIMIT_KQUEUES: "freebsd"), "Maximum number of kqueues", 1),
        r('P', "ptys", on!(RLIMIT_NPTS: "freebsd"), "Maximum number of pseudo-terminals", 1),
        r('T', "threads", None, "Maximum number of simultaneous threads", 1),
    ]
}

/// The soft and the hard limit.
fn get(id: i32) -> Option<(rlim_t, rlim_t)> {
    let mut l = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: `l` is a valid rlimit to write to
    (unsafe { libc::getrlimit(id as _, &mut l) } == 0).then_some((l.rlim_cur, l.rlim_max))
}

fn shown(limit: rlim_t, unit: rlim_t) -> String {
    if limit == RLIM_INFINITY { "unlimited".to_string() } else { (limit / unit).to_string() }
}

/// `ulimit ARG…`.
pub fn run(args: &[String]) -> i32 {
    let fail = |msg: &str| {
        report::usage("ulimit", msg);
        2
    };
    let all = resources();
    let mut long = vec![("all", 'a', false), ("hard", 'H', false), ("soft", 'S', false), ("help", 'h', false)];
    long.extend(all.iter().map(|r| (r.long, r.letter, false)));
    let short: String = long.iter().map(|(_, c, _)| *c).collect();
    let (mut what, mut list, mut hard, mut soft, mut help) = ('f', false, false, false, false);
    let parsed = super::getopt::getopt(args, &short, &long, true, |c, _, _| {
        match c {
            'a' => list = true,
            'H' => hard = true,
            'S' => soft = true,
            'h' => help = true,
            c => what = c,
        }
        Ok(!help)
    });
    let operands = match parsed {
        Ok(o) => o,
        Err(msg) => return fail(&msg),
    };
    if help {
        let _ = crate::ported::exec::execute_script_zsh_pipeline("__fish_print_help ulimit");
        return 0;
    }
    if list {
        let here = || all.iter().filter_map(|r| Some((r, r.id?)));
        let width = here().map(|(r, _)| r.desc.chars().count()).max().unwrap_or(0);
        for (r, id) in here() {
            let Some((cur, max)) = get(id) else { continue };
            let unit = match (r.letter, r.unit) {
                ('t', _) => "(seconds, ",
                (_, 1) => "(",
                _ => "(kB, ",
            };
            println!("{:<width$} {unit:>10}-{}) {}", r.desc, r.letter, shown(if hard { max } else { cur }, r.unit));
        }
    }
    let Some((r, id)) = all.iter().find(|r| r.letter == what).and_then(|r| Some((r, r.id?))) else {
        return fail("Resource limit not available on this operating system");
    };
    let Some((mut cur, mut max)) = get(id) else { return 1 };
    let value = match &operands[..] {
        [] => {
            println!("{}", shown(if hard { max } else { cur }, r.unit));
            return 0;
        }
        [value] => value,
        _ => return fail("too many arguments"),
    };
    let both = !hard && !soft;
    let limit = match value.to_lowercase().as_str() {
        "unlimited" => RLIM_INFINITY,
        "hard" => max,
        // (fish takes the hard one when the soft one is what is set)
        "soft" => if soft || both { max } else { cur },
        n => match n.trim_start().parse::<i64>().ok().and_then(|n| r.unit.checked_mul(n as rlim_t)) {
            Some(n) => n,
            None => return fail(&format!("Invalid limit '{value}'")),
        },
    };
    if hard || both {
        max = limit;
    }
    if soft || both {
        // (no higher than the hard limit)
        cur = if (limit > max || limit == RLIM_INFINITY) && max != RLIM_INFINITY { max } else { limit };
    }
    let new = libc::rlimit { rlim_cur: cur, rlim_max: max };
    // SAFETY: `new` is a valid rlimit to read from
    if unsafe { libc::setrlimit(id as _, &new) } == 0 {
        return 0;
    }
    let e = std::io::Error::last_os_error();
    match e.raw_os_error() {
        Some(libc::EPERM) => eprintln!("ulimit: Permission denied when changing resource of type '{}'", r.desc),
        // SAFETY: strerror returns a valid string for any number
        n => eprintln!("ulimit: {}", unsafe { std::ffi::CStr::from_ptr(libc::strerror(n.unwrap_or(0))) }.to_string_lossy()),
    }
    1
}
