//! The terminal title (OSC 2) of a native interactive zshrs.
//!
//! zshrs-original — no zsh C counterpart. It completes the shell integration
//! of `Src/Zle/termquery.c` (OSC 7 / OSC 133): kitty, zellij and tmux name a
//! tab or pane after the last OSC 2 they read. As in kitty's own zsh
//! integration, the title is the directory at a prompt and the command line
//! while a command runs.
//!
//! Both are written BEFORE the user's `precmd` / `preexec` hooks, so a hook or
//! theme that sets its own title is the last writer and wins.

use std::sync::atomic::Ordering;

/// Directory title: components kept when the path is shortened.
const KEEP: usize = 3;

/// Command title: longest text written; a pasted script is not a title.
const MAX_CHARS: usize = 256;

/// The title before a prompt.
pub fn at_prompt() {
    if enabled() {
        let pwd = crate::ported::params::getsparam("PWD").unwrap_or_default();
        write(&directory_title(&crate::ported::prompt::promptpath(&pwd, 0, true, "")));
    }
}

/// The title while the line just read runs; `event_src` is the text of that
/// event, used when the history does not hold the line.
pub fn before_command(event_src: Option<&str>) {
    if !enabled() {
        return;
    }
    let typed = {
        let ring = crate::ported::hist::hist_ring.lock().unwrap();
        let line = crate::ported::hist::curline.lock().unwrap();
        // the test `preexec`'s $1 uses (c:Src/init.c:195)
        let current = line.as_ref().map(|l| l.histnum).unwrap_or(0)
            == crate::ported::hist::curhist.load(Ordering::SeqCst);
        ring.first().filter(|_| current).map(|h| h.node.nam.clone())
    };
    let title = command_title(typed.as_deref().or(event_src).unwrap_or_default());
    if !title.is_empty() {
        write(&title);
    }
}

/// Native mode with the line editor on a terminal — where the OSC 133 marks
/// are written — unless `.term.extensions` holds `-integration[-title]` or the
/// terminal is `dumb`, which would show the title as text.
fn enabled() -> bool {
    !crate::extensions::emulation_startup::emulating()
        && crate::ported::zsh_h::interact()
        && crate::ported::params::getsparam("TERM").is_some_and(|t| !t.is_empty() && t != "dumb")
        && crate::ported::init::zle_load_state.load(Ordering::SeqCst) == 1
        && crate::ported::zle::termquery::extension_enabled("integration", "title", true)
}

fn write(title: &str) {
    let shtty = crate::ported::init::SHTTY.load(Ordering::Relaxed);
    if shtty >= 0 {
        let osc = format!("\x1b]2;{}\x1b\\", printable(title));
        let _ = crate::ported::utils::write_loop(shtty, osc.as_bytes());
    }
}

/// `path` (already `~`-abbreviated) cut to its last [`KEEP`] components.
fn directory_title(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() <= KEEP {
        return path.to_string();
    }
    format!("…/{}", parts[parts.len() - KEEP..].join("/"))
}

fn command_title(line: &str) -> String {
    let line = crate::ported::utils::unmeta(line);
    let line = line.trim();
    match line.char_indices().nth(MAX_CHARS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line.to_string(),
    }
}

/// Every control character (C0, DEL, C1) as a space: none may end the OSC
/// early or start another sequence.
fn printable(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deep_directory_keeps_its_last_three_components() {
        for (path, title) in [
            ("~", "~"),
            ("/", "/"),
            ("~/a/b", "~/a/b"),
            ("/a/b/c", "/a/b/c"),
            ("~/a/b/c", "…/a/b/c"),
            ("/a/b/c/d", "…/b/c/d"),
            ("~proj/a/b/c d", "…/a/b/c d"),
        ] {
            assert_eq!(directory_title(path), title, "{path}");
        }
    }

    #[test]
    fn no_control_character_reaches_the_terminal() {
        assert_eq!(printable("a\nb\x1b]2;x\x07\u{9c}\x7fé"), "a b ]2;x   é");
    }

    #[test]
    fn a_long_command_is_cut_on_a_character_boundary() {
        let title = command_title(&"é".repeat(MAX_CHARS + 1));
        assert_eq!(title, format!("{}…", "é".repeat(MAX_CHARS)));
        assert_eq!(command_title("  ls -l \n"), "ls -l");
    }
}
