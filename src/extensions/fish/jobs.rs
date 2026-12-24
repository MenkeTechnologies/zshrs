//! fish's job builtins (fish 4.10 `src/builtins/{jobs,bg,fg,disown,wait}.rs`) and the exits
//! that `--on-process-exit` and `--on-job-exit` handlers are told of.
//!
//! The engine's job table is cleared in a subshell and drops a job as soon as it is done,
//! where fish still lists it to `(jobs -p)` and can `wait` for it. So the jobs are kept
//! here, and whether a process runs is asked of the system.

use super::getopt::getopt;
use crate::ported::jobs::{bgstatus_list, deletejob, makerunning, stat, JOBTAB};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

/// A background (or stopped) job.
struct Job {
    id: u32,
    pids: Vec<i32>,
    /// The group of its own that job control gave it.
    group: Option<i32>,
    command: String,
    /// The first word of each command in the pipeline.
    names: Vec<String>,
    disowned: bool,
    /// Processes whose exit was handed to the event handlers.
    reported: Vec<i32>,
    waited: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Running,
    Stopped,
    Gone,
}

/// Newest first, as fish lists them.
static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());
/// Foreground processes that ended since the handlers last ran, once there are handlers.
static FOREGROUND: Mutex<Vec<(i32, i32)>> = Mutex::new(Vec::new());
static WATCHING: AtomicBool = AtomicBool::new(false);

/// Finished jobs kept for a later `wait` or handler.
const KEEP_FINISHED: usize = 1024;

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the system says of a process; one that ended but was not collected yet is gone.
#[cfg(target_os = "macos")]
fn state(pid: i32) -> State {
    const STOPPED: u32 = 4;
    const ZOMBIE: u32 = 5;
    // SAFETY: the buffer is a proc_bsdinfo and its size is passed with it.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
    let got = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    match info.pbi_status {
        _ if got < size => State::Gone,
        ZOMBIE => State::Gone,
        STOPPED => State::Stopped,
        _ => State::Running,
    }
}

#[cfg(not(target_os = "macos"))]
fn state(pid: i32) -> State {
    if let Ok(line) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        // (the state follows the name, which may hold anything, in parentheses)
        return match line.rsplit_once(") ").and_then(|(_, rest)| rest.chars().next()) {
            Some('Z' | 'X') => State::Gone,
            Some('T' | 't') => State::Stopped,
            _ => State::Running,
        };
    }
    // SAFETY: signal 0 only asks whether the process is there.
    if !std::path::Path::new("/proc/self/stat").exists() && unsafe { libc::kill(pid, 0) } == 0 {
        return State::Running;
    }
    State::Gone
}

impl Job {
    /// Done when every process is, stopped when none of those left runs.
    fn state(&self) -> State {
        let states: Vec<State> = self.pids.iter().map(|p| state(*p)).filter(|s| *s != State::Gone).collect();
        match states.iter().any(|s| *s == State::Running) {
            true => State::Running,
            false if states.is_empty() => State::Gone,
            false => State::Stopped,
        }
    }

    fn listed(&self) -> bool {
        !self.disowned && self.state() != State::Gone
    }

    /// Let a stopped job run on, for the engine's table too.
    fn resume(&self) {
        // SAFETY: plain signal sends to the job's own processes.
        match self.group {
            Some(g) => unsafe { libc::killpg(g, libc::SIGCONT) },
            None => self.pids.iter().fold(0, |_, p| unsafe { libc::kill(*p, libc::SIGCONT) }),
        };
        if let Some(n) = self.engine_job() {
            if let Some(table) = JOBTAB.get() {
                makerunning(&mut lock(table), n);
            }
        }
    }

    /// Its number in the engine's table.
    fn engine_job(&self) -> Option<usize> {
        let table = lock(JOBTAB.get()?);
        table.iter().position(|j| j.stat & stat::INUSE != 0 && j.procs.iter().any(|p| self.pids.contains(&p.pid)))
    }
}

/// `STATUS` of a wait status, as fish reports it.
fn exit_status(raw: i32) -> i32 {
    if libc::WIFSIGNALED(raw) { 128 + libc::WTERMSIG(raw) } else { libc::WEXITSTATUS(raw) }
}

/// A foreground process ended, with this wait status.
pub fn foreground_exit(pid: i32, raw: i32) {
    if WATCHING.load(Ordering::Relaxed) {
        lock(&FOREGROUND).push((pid, exit_status(raw)));
    }
}

/// `__fish_job_add PID CONTROLLED COMMAND NAME…`: the job just started with `&`, whose last
/// process is PID.
fn add(args: &[String]) -> i32 {
    let [pid, controlled, command, names @ ..] = args else { return 2 };
    let Ok(pid) = pid.parse::<i32>() else { return 2 };
    let pids = JOBTAB
        .get()
        .and_then(|t| lock(t).iter().find(|j| j.procs.iter().any(|p| p.pid == pid)).map(|j| j.procs.iter().map(|p| p.pid).collect()))
        .unwrap_or_else(|| vec![pid]);
    let mut group = None;
    if controlled == "1" {
        // (the engine gives a job its group only when the shell has a terminal; one that has
        // run its program already keeps the group it is in)
        // SAFETY: group changes of the shell's own children.
        unsafe {
            for p in &pids {
                libc::setpgid(*p, pids[0]);
            }
            let g = libc::getpgid(pids[0]);
            group = (g > 0 && g != libc::getpgrp()).then_some(g);
        }
    }
    insert(pids, group, command.clone(), names.to_vec());
    0
}

fn insert(pids: Vec<i32>, group: Option<i32>, command: String, names: Vec<String>) {
    let mut jobs = lock(&JOBS);
    // (a process id the system used again)
    for job in jobs.iter_mut() {
        job.disowned |= job.pids.iter().any(|p| pids.contains(p));
    }
    let id = jobs.iter().filter(|j| j.listed()).map(|j| j.id).max().unwrap_or(0) + 1;
    jobs.insert(0, Job { id, pids, group, command, names, disowned: false, reported: Vec::new(), waited: false });
    let mut finished = 0;
    jobs.retain(|j| {
        if j.state() != State::Gone {
            return true;
        }
        finished += 1;
        !j.disowned && !(j.waited && j.reported.len() == j.pids.len()) && finished <= KEEP_FINISHED
    });
}

/// Jobs stopped from the keyboard, which only the engine knows of.
fn note_stopped() {
    let known: Vec<i32> = lock(&JOBS).iter().flat_map(|j| j.pids.clone()).collect();
    let Some(table) = JOBTAB.get() else { return };
    let new: Vec<_> = lock(table)
        .iter()
        .filter(|j| j.stat & stat::INUSE != 0 && j.stat & stat::STOPPED != 0 && !j.procs.is_empty())
        .filter(|j| !j.procs.iter().any(|p| known.contains(&p.pid)))
        .map(|j| {
            let names = j.procs.iter().map(|p| p.text.split(' ').next().unwrap_or("").to_string()).collect();
            let command = j.procs.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" | ");
            (j.procs.iter().map(|p| p.pid).collect(), (j.gleader > 0).then_some(j.gleader), command, names)
        })
        .collect();
    for (pids, group, command, names) in new {
        insert(pids, group, command, names);
    }
}

/// fish `parse_pid`.
fn parse_pid(cmd: &str, arg: &str) -> Result<i32, i32> {
    arg.trim().parse::<i32>().ok().filter(|p| *p > 0).ok_or_else(|| {
        eprintln!("{cmd}: '{arg}' is not a valid process ID");
        2
    })
}

fn all_pids(cmd: &str, args: &[String]) -> Result<Vec<i32>, i32> {
    // (each wrong one is reported)
    let pids: Vec<_> = args.iter().map(|a| parse_pid(cmd, a)).collect();
    pids.into_iter().collect()
}

/// The command as `jobs` shows it: control characters and backslashes escaped.
fn shown(command: &str) -> String {
    let mut out = String::new();
    for c in command.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{8}' => out.push_str("\\b"),
            '\u{1b}' => out.push_str("\\e"),
            c if (c as u32) < 32 => out.push_str(&format!("\\c{}", (c as u8 + b'a' - 1) as char)),
            '\u{7f}' => out.push_str("\\x7f"),
            c => out.push(c),
        }
    }
    out
}

/// Is stdout something other than what the shell was started with? fish leaves the headings
/// out then.
fn redirected() -> bool {
    stdout_file() != *SHELL_STDOUT.get_or_init(stdout_file)
}

static SHELL_STDOUT: std::sync::OnceLock<Option<(u64, u64)>> = std::sync::OnceLock::new();

fn stdout_file() -> Option<(u64, u64)> {
    // SAFETY: fstat fills the zeroed buffer it is given.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    (unsafe { libc::fstat(1, &mut st) } == 0).then_some((st.st_dev as u64, st.st_ino as u64))
}

fn list(args: &[String]) -> Result<(), i32> {
    let long = [("command", 'c', false), ("group", 'g', false), ("last", 'l', false), ("pid", 'p', false), ("quiet", 'q', false), ("query", 'q', false)];
    let (mut mode, mut last) = (' ', false);
    let operands = getopt(args, "cglpq", &long, true, |c, _, _| {
        if c == 'l' { last = true } else { mode = c }
        Ok(true)
    })
    .map_err(|msg| {
        super::report::usage("jobs", &msg);
        2
    })?;
    note_stopped();
    let jobs = lock(&JOBS);
    let visible: Vec<&Job> = jobs.iter().filter(|j| j.listed()).collect();
    let print = |job: &Job, heading: bool| {
        let group = job.group.map_or("-".to_string(), |g| g.to_string());
        let (title, lines) = match mode {
            'q' => return,
            'g' => ("Group", group),
            'p' => ("Process", job.pids.iter().map(i32::to_string).collect::<Vec<_>>().join("\n")),
            'c' => ("Command", job.names.join("\n")),
            _ => {
                let state = if job.state() == State::Stopped { "stopped" } else { "running" };
                ("Job\tGroup\tState\tCommand", format!("{}\t{group}\t{state}\t{}", job.id, shown(&job.command)))
            }
        };
        if heading {
            println!("{title}");
        }
        println!("{lines}");
    };
    if last {
        print(visible.first().ok_or(1)?, !redirected());
        return Ok(());
    }
    for arg in &operands {
        let found = if let Some(id) = arg.strip_prefix('%') {
            let id = id.trim().parse::<i32>().ok().filter(|n| *n >= 0).ok_or_else(|| {
                eprintln!("jobs: '{arg}' is not a valid job ID");
                2
            })?;
            visible.iter().find(|j| j.id as i32 == id)
        } else {
            let pid = parse_pid("jobs", arg)?;
            visible.iter().find(|j| j.pids.contains(&pid))
        };
        match found {
            Some(job) => print(job, false),
            None => {
                if mode != 'q' {
                    eprintln!("jobs: No suitable job: {arg}");
                }
                return Err(1);
            }
        }
    }
    if !operands.is_empty() {
        return Ok(());
    }
    for (n, job) in visible.iter().enumerate() {
        print(job, n == 0 && !redirected());
    }
    if visible.is_empty() {
        if mode != 'q' && !redirected() {
            println!("jobs: There are no jobs");
        }
        return Err(1);
    }
    Ok(())
}

/// The operands of a command whose only option is `--help` (answered before this).
fn plain_operands(cmd: &str, args: &[String]) -> Result<Vec<String>, i32> {
    getopt(args, "", &[], true, |_, _, _| Ok(true)).map_err(|msg| {
        super::report::usage(cmd, &msg);
        2
    })
}

const NO_SUITABLE: &str = "There are no suitable jobs";

fn background(args: &[String]) -> Result<(), i32> {
    let operands = plain_operands("bg", args)?;
    note_stopped();
    let mut jobs = lock(&JOBS);
    let mut chosen: Vec<u32> = Vec::new();
    if operands.is_empty() {
        let Some(job) = jobs.iter().find(|j| j.listed() && j.group.is_some() && j.state() == State::Stopped) else {
            eprintln!("bg: {NO_SUITABLE}");
            return Err(1);
        };
        chosen.push(job.id);
    }
    for pid in all_pids("bg", &operands)? {
        match jobs.iter().find(|j| j.listed() && j.pids.contains(&pid)) {
            Some(job) if !chosen.contains(&job.id) => chosen.push(job.id),
            Some(_) => {}
            None => eprintln!("bg: Could not find job '{pid}'"),
        }
    }
    for id in chosen {
        let Some(at) = jobs.iter().position(|j| j.id == id && j.listed()) else { continue };
        let job = &jobs[at];
        if job.group.is_none() {
            eprintln!("bg: Can't put job {id}, '{}' to background because it is not under job control", job.command);
            return Err(1);
        }
        eprintln!("Send job {id} '{}' to background", job.command);
        job.resume();
        let job = jobs.remove(at);
        jobs.insert(0, job);
    }
    Ok(())
}

/// Picks the job and says so; its number in the engine's table goes to `__fish_fg_job` (empty
/// when the engine cannot give it the terminal, and it is waited for here).
fn foreground(args: &[String]) -> Result<(), i32> {
    let operands = plain_operands("fg", args)?;
    note_stopped();
    let mut jobs = lock(&JOBS);
    let at = match &operands[..] {
        [] => jobs.iter().position(|j| j.listed() && j.group.is_some()).ok_or_else(|| {
            eprintln!("fg: {NO_SUITABLE}");
            2
        })?,
        [arg] => {
            let Ok(pid) = parse_pid("fg", arg) else {
                eprint!("\n{}", super::report::trailer("fg"));
                return Err(2);
            };
            let Some(at) = jobs.iter().position(|j| j.listed() && j.pids.contains(&pid)) else {
                eprintln!("fg: No suitable job: {pid}");
                return Err(2);
            };
            if jobs[at].group.is_none() {
                eprintln!("fg: Can't put job {pid}, '{}' to foreground because it is not under job control", jobs[at].command);
                return Err(2);
            }
            at
        }
        [first, ..] => {
            let known = parse_pid("fg", first).is_ok_and(|pid| jobs.iter().any(|j| j.listed() && j.pids.contains(&pid)));
            super::report::usage("fg", &if known { "Ambiguous job".to_string() } else { format!("'{first}' is not a job") });
            return Err(2);
        }
    };
    let job = jobs.remove(at);
    eprintln!("Send job {} ({}) to foreground", job.id, job.command);
    let engine = job.engine_job().filter(|_| crate::ported::zsh_h::interact());
    crate::ported::params::setsparam("__fish_fg_job", &engine.map_or(String::new(), |n| n.to_string()));
    let pids = job.pids.clone();
    if engine.is_none() {
        job.resume();
    }
    jobs.insert(0, job);
    drop(jobs);
    if engine.is_none() {
        return poll(|| pids.iter().all(|p| state(*p) != State::Running));
    }
    Ok(())
}

fn disown(args: &[String]) -> Result<(), i32> {
    let operands = plain_operands("disown", args)?;
    note_stopped();
    let mut jobs = lock(&JOBS);
    let mut chosen: Vec<u32> = Vec::new();
    if operands.is_empty() {
        let Some(job) = jobs.iter().find(|j| j.listed()) else {
            eprintln!("disown: {NO_SUITABLE}");
            return Err(1);
        };
        chosen.push(job.id);
    }
    for pid in all_pids("disown", &operands)? {
        match jobs.iter().find(|j| j.listed() && j.pids.contains(&pid)) {
            Some(job) => chosen.push(job.id),
            // (a process of the statement that is running, which is no job yet here)
            // SAFETY: plain queries.
            None if state(pid) != State::Gone && unsafe { libc::getpgid(pid) == libc::getpgrp() } => {}
            None => eprintln!("disown: Could not find job '{pid}'"),
        }
    }
    chosen.sort_unstable();
    chosen.dedup();
    for id in chosen {
        let Some(job) = jobs.iter_mut().find(|j| j.id == id && !j.disowned && j.state() != State::Gone) else { continue };
        if job.state() == State::Stopped {
            job.resume();
            eprintln!("disown: job {id} ('{}') was stopped and has been signalled to continue.", job.command);
        }
        if let (Some(n), Some(table)) = (job.engine_job(), JOBTAB.get()) {
            deletejob(&mut lock(table), n, true);
        }
        job.disowned = true;
    }
    Ok(())
}

/// Look every few milliseconds until `done`; an interrupt ends it with status 130.
fn poll(mut done: impl FnMut() -> bool) -> Result<(), i32> {
    use crate::ported::utils::errflag;
    while !done() {
        if errflag.load(Ordering::Relaxed) & crate::ported::zsh_h::ERRFLAG_INT != 0 {
            return Err(128 + libc::SIGINT);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    Ok(())
}

fn wait(args: &[String]) -> Result<(), i32> {
    let mut any = false;
    let operands = getopt(args, "n", &[("any", 'n', false)], true, |_, _, _| {
        any = true;
        Ok(true)
    })
    .map_err(|msg| {
        eprintln!("wait: {msg}");
        2
    })?;
    // (process, may be waited for): a stopped one is known but not waited for
    let known: Vec<(i32, String, bool)> = lock(&JOBS)
        .iter()
        .filter(|j| !j.disowned && !j.waited)
        .flat_map(|j| {
            let waitable = j.state() != State::Stopped;
            j.pids.iter().enumerate().map(move |(n, p)| {
                // (one process stands for a pipeline the shell runs in a subshell)
                let name = j.names.get(n).map_or("", |s| s.rsplit('/').next().unwrap_or(s));
                (*p, name.to_string(), waitable)
            })
        })
        .collect();
    let mut pids: Vec<i32> = Vec::new();
    if operands.is_empty() {
        pids.extend(known.iter().filter(|k| k.2).map(|k| k.0));
    }
    for arg in &operands {
        let matching: Vec<_> = if arg.bytes().all(|b| b.is_ascii_digit()) {
            let Ok(pid) = parse_pid("wait", arg) else { continue };
            let found: Vec<_> = known.iter().filter(|k| k.0 == pid).collect();
            if found.is_empty() {
                eprintln!("wait: Could not find a job with process ID '{pid}'");
            }
            found
        } else {
            let found: Vec<_> = known.iter().filter(|k| k.1 == *arg).collect();
            if found.is_empty() {
                eprintln!("wait: Could not find child processes with the name '{arg}'");
            }
            found
        };
        pids.extend(matching.iter().filter(|k| k.2).map(|k| k.0));
    }
    if pids.is_empty() {
        return if operands.is_empty() { Ok(()) } else { Err(2) };
    }
    let gone = |p: &i32| state(*p) == State::Gone;
    poll(|| if any { pids.iter().any(gone) } else { pids.iter().all(gone) })?;
    // (`-n` uses up the one it saw)
    let ended: Vec<i32> = pids.into_iter().filter(gone).take(if any { 1 } else { usize::MAX }).collect();
    for job in lock(&JOBS).iter_mut() {
        job.waited |= job.pids.iter().any(|p| ended.contains(p));
    }
    Ok(())
}

/// `__fish_exits`: what ended since the last call, for the handlers, to the array
/// `__fish_ended`: `process PID STATUS` for each process and `job PID` after a job's last.
fn exits() -> i32 {
    let mut out = Vec::new();
    // (the processes of one foreground statement are one job)
    let mut foreground = std::mem::take(&mut *lock(&FOREGROUND));
    foreground.sort_unstable_by_key(|(pid, _)| *pid);
    out.extend(foreground.iter().map(|(pid, status)| format!("process {pid} {status}")));
    // (every process first, then the jobs)
    let mut jobs: Vec<String> = foreground.first().map(|(pid, _)| format!("job {pid}")).into_iter().collect();
    let statuses: Vec<(i32, i32)> = bgstatus_list.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|b| (b.pid, b.status)).collect();
    // (oldest first)
    for job in lock(&JOBS).iter_mut().rev().filter(|j| !j.disowned) {
        for pid in &job.pids {
            if !job.reported.contains(pid) && state(*pid) == State::Gone {
                let status = statuses.iter().rev().find(|s| s.0 == *pid).map_or(0, |s| s.1);
                job.reported.push(*pid);
                out.push(format!("process {pid} {status}"));
                if job.reported.len() == job.pids.len() {
                    jobs.push(format!("job {}", job.pids.iter().map(i32::to_string).collect::<Vec<_>>().join(" ")));
                }
            }
        }
    }
    out.append(&mut jobs);
    let some = !out.is_empty();
    crate::ported::params::setaparam("__fish_ended", out);
    i32::from(!some)
}

/// `__fish_watch_exit PID`: there is a handler for PID now, which is also told of a process
/// that ended before.
fn watch(args: &[String]) -> i32 {
    let Some(arg) = args.first() else { return 2 };
    let Ok(pid) = arg.parse::<i32>() else { return 2 };
    if !WATCHING.swap(true, Ordering::Relaxed) {
        // (jobs that ended before the first handler are of no interest to one for any process)
        exits();
    }
    for job in lock(&JOBS).iter_mut().filter(|j| j.pids.contains(&pid)) {
        job.reported.clear();
    }
    0
}

pub(super) fn run(argv: &[String]) -> i32 {
    let args = &argv[1..];
    let result = match argv[0].as_str() {
        "__fish_job_add" => return add(args),
        "__fish_exits" => return exits(),
        "__fish_watch_exit" => return watch(args),
        "__fish_jobs" => list(args),
        "__fish_job_bg" => background(args),
        "__fish_job_fg" => foreground(args),
        "__fish_job_disown" => disown(args),
        _ => wait(args),
    };
    result.err().unwrap_or(0)
}

pub(super) const COMMANDS: [&str; 8] =
    ["__fish_job_add", "__fish_exits", "__fish_watch_exit", "__fish_jobs", "__fish_job_bg", "__fish_job_fg", "__fish_job_disown", "__fish_job_wait"];

/// Remember what the shell's stdout is before anything redirects it.
pub(super) fn init() {
    SHELL_STDOUT.get_or_init(stdout_file);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_is_seen_running_stopped_and_gone() {
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let pid = child.id() as i32;
        let reaches = |want: State| (0..400).any(|_| state(pid) == want || { std::thread::sleep(std::time::Duration::from_millis(5)); false });
        assert!(reaches(State::Running));
        unsafe { libc::kill(pid, libc::SIGSTOP) };
        assert!(reaches(State::Stopped));
        unsafe { libc::kill(pid, libc::SIGKILL) };
        // (not collected yet: a zombie counts as gone)
        assert!(reaches(State::Gone));
        child.wait().unwrap();
        assert!(state(pid) == State::Gone);
    }

    #[test]
    fn a_command_is_shown_on_one_line() {
        assert_eq!(shown("sleep \\\n100 &"), "sleep \\\\\\n100 &");
        assert_eq!(shown("echo \"a\tb\" é"), "echo \"a\\tb\" é");
    }
}
