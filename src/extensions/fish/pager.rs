//! fish's pager (fish 4.9 `pager.rs`): the list of completions TAB shows
//! under the line in `zshrs --fish`, laid out and worded as fish does it.
//!
//! zsh draws the list. Each cell goes in as the display string (`compadd -d`)
//! of the match it stands for, already padded to its column, and `calclist`
//! takes the number of rows from [`forced_rows`] instead of choosing its own.
//! fish decides rows from at most six columns; zsh fills as many as fit.

use unicode_width::UnicodeWidthChar;

/// fish `PAGER_SPACER_STRING`: the space between adjacent columns. zsh adds it
/// itself (`CM_SPACE`), so it is only counted here.
const SPACER: usize = 2;
/// fish `PAGER_UNDISCLOSED_MAX_ROWS`: rows shown at least before disclosure.
const UNDISCLOSED_MAX_ROWS: usize = 4;
/// fish `PAGER_MIN_WIDTH` / `PAGER_MIN_HEIGHT`: below these nothing is listed.
const MIN_WIDTH: usize = 16;
const MIN_HEIGHT: usize = 4;
/// fish `PAGER_MAX_COLS`.
const MAX_COLS: usize = 6;
/// fish reader.rs `PREFIX_MAX_LEN`: a longer pager prefix is shortened.
const PREFIX_MAX_LEN: usize = 9;
const ELLIPSIS: char = '…';

/// One completion as the pager shows it: its text (pager prefix included)
/// and its description. `prefix`: how many characters the text starts with
/// are the pager prefix (0 when it is shown without one).
pub struct Item {
    pub text: String,
    pub desc: String,
    pub prefix: usize,
}

/// The parts of a cell fish paints in a colour of their own (pager.rs
/// `completion_print_item`); the rest of the cell is the background.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// the pager prefix (`fish_pager_color_prefix`)
    Prefix,
    /// the completion, and the parentheses round the description
    Completion,
    /// the description
    Description,
}

/// How a cell is painted: its parts as (first, last) character positions,
/// and whether it is on a secondary (odd) row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paint {
    pub spans: Vec<(usize, usize, Part)>,
    pub secondary: bool,
}

/// What the list looks like.
#[derive(Debug, Default, PartialEq)]
pub struct Page {
    /// Per item, the cell it is shown as; empty for an item that is not
    /// listed (joined into an earlier item's cell, or in a row not disclosed).
    pub cells: Vec<String>,
    /// Per item, how its cell is painted.
    pub paint: Vec<Paint>,
    /// Rows shown.
    pub rows: usize,
    /// fish's progress line (`…and 3 more rows`), empty when there is none.
    pub progress: String,
}

/// fish `PagerComp`: one cell, the completions sharing a description.
struct Cell {
    /// each completion's text, and how long its pager prefix is
    texts: Vec<(String, usize)>,
    /// the items it stands for, the first one listed
    first: usize,
    desc: String,
    comp_width: usize,
    desc_width: usize,
}

impl Cell {
    /// `completion  (description)`: two spaces and the parentheses.
    fn desc_punctuated_width(&self) -> usize {
        self.desc_width + if self.desc_width != 0 { 4 } else { 0 }
    }
    fn preferred_width(&self) -> usize {
        self.comp_width + self.desc_punctuated_width()
    }
}

#[derive(Clone, Copy, Default)]
struct Column {
    width: usize,
    desc_align: usize,
}

/// fish `wcswidth_rendered`: a non-printable character takes no room.
fn width(s: &str) -> usize {
    s.chars().filter_map(UnicodeWidthChar::width).sum()
}

/// fish `escape_string` with `no_printables | no_quoted | symbolic`, as the
/// pager shows a completion: a control character becomes its Unicode
/// control picture (`␤` for a newline), anything else stays as it is.
pub fn escape_symbolic(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\x7f' => '␡',
            '\x00'..='\x1f' => char::from_u32(0x2400 + c as u32).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// fish reader.rs `handle_completions`: the pager prefix, shortened to its
/// last path component (`…/lib/`) or its last characters when long.
pub fn pager_prefix(full: &str) -> String {
    let n = full.chars().count();
    if n <= PREFIX_MAX_LEN {
        return full.to_string();
    }
    let truncated: String = full.chars().skip(n - PREFIX_MAX_LEN).collect();
    match truncated.rsplit_once('/') {
        None => format!("{ELLIPSIS}{truncated}"),
        Some((_, last)) => format!("{ELLIPSIS}/{last}"),
    }
}

/// fish `mangle_1_completion_description`: trim, and one space for every
/// run of whitespace.
pub(crate) fn mangle_description(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// fish `print_max_impl`: append `s` in at most `max` columns, ending it with
/// an ellipsis when it does not fit (or when it fits exactly but `has_more`).
/// Returns the columns used.
fn print_max(out: &mut String, s: &str, max: usize, has_more: bool) -> usize {
    let mut remaining = max;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        let Some(w) = c.width() else { continue };
        if w > remaining {
            break;
        }
        if w == remaining && (has_more || chars.peek().is_some()) {
            out.push(ELLIPSIS);
            remaining = remaining.saturating_sub(1);
            break;
        }
        out.push(c);
        remaining -= w;
    }
    max - remaining
}

fn spaces(out: &mut String, n: usize, max: usize) -> usize {
    print_max(out, &" ".repeat(n), max, false)
}

/// [`print_max`], recording the characters it appended as `part` of the cell.
fn print_part(out: &mut String, paint: &mut Vec<(usize, usize, Part)>, s: &str, max: usize, part: Part) -> usize {
    let start = out.chars().count();
    let used = print_max(out, s, max, false);
    let end = out.chars().count();
    if end > start {
        paint.push((start, end - 1, part));
    }
    used
}

/// fish `completion_print_item`: one cell in its column's width, and how it
/// is painted.
fn print_cell(c: &Cell, col: Column) -> (String, Vec<(usize, usize, Part)>) {
    let comp_width = if c.preferred_width() <= col.width {
        c.comp_width
    } else {
        // no room for both: at most 2/3 of the column for the completion,
        // more when the description is short
        let w = col.width.saturating_sub(4);
        let two_thirds = (w / 3) * 2 + ((w % 3) * 2) / 3;
        let mut cw = c.comp_width.min(two_thirds);
        let desc = c.desc_punctuated_width();
        if col.width > desc {
            cw = cw.max(col.width - desc);
        }
        cw
    };
    let mut out = String::new();
    let mut paint = Vec::new();
    let mut comp_remaining = comp_width;
    for (i, (t, prefix)) in c.texts.iter().enumerate() {
        if i > 0 {
            comp_remaining -= print_max(&mut out, "  ", comp_remaining, true);
        }
        let start = out.chars().count();
        comp_remaining -= print_max(&mut out, t, comp_remaining, i + 1 < c.texts.len());
        // the prefix in its role, what follows it in the completion's
        let end = out.chars().count();
        let split = (start + prefix).min(end);
        if split > start {
            paint.push((start, split - 1, Part::Prefix));
        }
        if end > split {
            paint.push((split, end - 1, Part::Completion));
        }
    }
    let mut desc_remaining = col.width - comp_width + comp_remaining;
    if c.desc_width > 0 && desc_remaining > 4 {
        desc_remaining -= print_max(&mut out, "  ", desc_remaining, false);
        // descriptions line up in the column unless one is too wide
        let pad = desc_remaining.saturating_sub(col.width.saturating_sub(col.desc_align).max(c.desc_width + 2));
        desc_remaining -= spaces(&mut out, pad, desc_remaining);
        desc_remaining -= print_part(&mut out, &mut paint, "(", 1, Part::Completion);
        desc_remaining -= print_part(&mut out, &mut paint, &c.desc, desc_remaining - 1, Part::Description);
        desc_remaining -= print_part(&mut out, &mut paint, ")", 1, Part::Completion);
    }
    spaces(&mut out, desc_remaining, desc_remaining);
    (out, paint)
}

fn divide_round_up(n: usize, d: usize) -> usize {
    if n == 0 { 0 } else { n.div_ceil(d) }
}

/// Where fish's pager is in a run of TABs.
#[derive(Clone, Copy, PartialEq)]
pub enum Disclosure {
    /// The first TAB: at most half the terminal, then `…and N more rows`.
    First,
    /// The TAB after a list cut short: as many rows as the terminal holds,
    /// then `rows 1 to N of M` when there are more.
    Disclosed,
    /// Selecting in the list: every row is listed, so zsh's menu selection
    /// can reach every match (it scrolls a list taller than the terminal
    /// itself, where fish scrolls its pager).
    Selecting,
}

/// fish `Pager::render` and `completion_try_print`: lay the items out in a
/// `term_width` × `term_height` area under the command line. `prefix` is
/// the pager prefix: only under a bare `-` do options sharing a description
/// share a cell (fish `set_completions`). `search`: the pager has its search
/// field (complete-and-search), which takes a row of its own.
pub fn render(items: &[Item], prefix: &str, term_width: usize, term_height: usize, state: Disclosure, search: bool) -> Page {
    let fully_disclosed = state != Disclosure::First;
    // fish `process_completions_into_infos` + `join_completions`: one cell
    // per description, the completions sharing it side by side
    let mut cells: Vec<Cell> = Vec::new();
    let mut by_desc: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (i, item) in items.iter().enumerate() {
        let desc = mangle_description(&item.desc);
        if prefix == "-" && !desc.is_empty() {
            if let Some(&at) = by_desc.get(&desc) {
                cells[at].texts.push((item.text.clone(), item.prefix));
                continue;
            }
            by_desc.insert(desc.clone(), cells.len());
        }
        cells.push(Cell { texts: vec![(item.text.clone(), item.prefix)], first: i, desc, comp_width: 0, desc_width: 0 });
    }
    // fish `measure_completion_infos`
    for c in &mut cells {
        c.comp_width = c.texts.iter().map(|(t, _)| width(t)).sum::<usize>() + SPACER * (c.texts.len() - 1);
        c.desc_width = width(&c.desc);
    }
    let mut page = Page { cells: vec![String::new(); items.len()], paint: vec![Paint::default(); items.len()], ..Page::default() };
    if cells.is_empty() && search {
        // everything is filtered out
        page.progress = "(no matches)".to_string();
    }
    if cells.is_empty() || term_width < MIN_WIDTH || term_height < MIN_HEIGHT {
        return page;
    }
    let n = cells.len();
    for cols in (1..=MAX_COLS).rev() {
        let rows = divide_round_up(n, cols);
        // fewer columns with the same rows is better: the next try does it
        if cols > 1 && divide_round_up(n, rows) < cols {
            continue;
        }
        // a row is kept for the progress line, and one for the search field
        let mut height = term_height - 1 - usize::from(search);
        if !fully_disclosed {
            height = height.min((height / 2).max(UNDISCLOSED_MAX_ROWS));
        }
        let mut remaining = if !fully_disclosed && rows > height { rows - height } else { 0 };
        // one row left to disclose is shown instead of a line saying so
        if remaining == 1 {
            height += 1;
            remaining = 0;
        }
        let columns: Vec<Column> = (0..cols)
            .map(|col| {
                let mut max_comp = 0;
                let mut max_desc = 0;
                for c in cells.iter().skip(col * rows).take(rows) {
                    max_comp = max_comp.max(c.comp_width);
                    max_desc = max_desc.max(c.desc_punctuated_width());
                }
                Column { width: (max_comp + max_desc).min(term_width), desc_align: max_comp + 2 }
            })
            .collect();
        if cols > 1 && columns.iter().map(|c| c.width).sum::<usize>() + (cols - 1) * SPACER > term_width {
            continue;
        }
        let shown = if state == Disclosure::Selecting { rows } else { rows.min(height) };
        for (idx, c) in cells.iter().enumerate() {
            if idx % rows < shown {
                let (cell, spans) = print_cell(c, columns[idx / rows]);
                page.cells[c.first] = cell;
                // fish render_completions paints odd rows as secondary (`row % 2 != 0`)
                page.paint[c.first] = Paint { spans, secondary: idx % rows % 2 != 0 };
            }
        }
        page.rows = shown;
        if remaining > 1 {
            page.progress = format!("{ELLIPSIS}and {remaining} more rows");
        } else if shown < rows {
            page.progress = format!("rows 1 to {shown} of {rows}");
        }
        return page;
    }
    page
}

/// The rows `calclist` gives the group of fish's matches, when the list is
/// fish's: in `--fish`, for the `fish` group, from `__fish_pager_rows` (set by
/// `__fish_complete_query`, read by every redraw of the list).
pub fn forced_rows(group: Option<&str>) -> Option<usize> {
    if group != Some("fish") || !crate::extensions::emulation_startup::fish_mode() {
        return None;
    }
    crate::ported::params::getsparam("__fish_pager_rows")?.parse().ok().filter(|&r| r > 0)
}

/// fish reader.rs `command_ends_paging` for the zle widgets that do what
/// fish's commands do: editing the line or moving by words or lines, the
/// history searches, cancel. Completion, moving by characters, up and down
/// and repainting leave the pager up.
fn ends_paging(widget: &str) -> bool {
    matches!(
        widget.trim_start_matches('.'),
        "self-insert"
            | "self-insert-unmeta"
            | "bracketed-paste"
            | "backward-delete-char"
            | "vi-backward-delete-char"
            | "delete-char"
            | "delete-char-or-list"
            | "kill-line"
            | "backward-kill-line"
            | "kill-whole-line"
            | "kill-buffer"
            | "kill-word"
            | "backward-kill-word"
            | "vi-kill-word"
            | "yank"
            | "yank-pop"
            | "transpose-chars"
            | "transpose-words"
            | "up-case-word"
            | "down-case-word"
            | "capitalize-word"
            | "beginning-of-line"
            | "end-of-line"
            | "forward-word"
            | "emacs-forward-word"
            | "vi-forward-word"
            | "vi-forward-blank-word"
            | "backward-word"
            | "emacs-backward-word"
            | "vi-backward-word"
            | "vi-backward-blank-word"
            | "beginning-of-buffer-or-history"
            | "end-of-buffer-or-history"
            | "undo"
            | "redo"
            | "history-search-backward"
            | "history-search-forward"
            | "history-beginning-search-backward"
            | "history-beginning-search-forward"
            | "history-incremental-search-backward"
            | "history-incremental-search-forward"
            | "history-incremental-pattern-search-backward"
            | "history-incremental-pattern-search-forward"
            | "send-break"
            | "__fish_cancel"
    )
}

/// Before zle runs the widget bound to a key: fish takes its pager down
/// when the command ends paging, so a list zsh would leave on screen goes
/// and the next TAB completes afresh.
pub fn end_paging(widget: &str) {
    use crate::ported::zle::zle_refresh::{CLEARLIST, LISTSHOWN};
    use std::sync::atomic::Ordering;
    if LISTSHOWN.load(Ordering::Relaxed) != 0 && ends_paging(widget) {
        CLEARLIST.store(1, Ordering::Relaxed);
        crate::ported::zle::zle_h::invalidatelist();
    }
}

use super::set_color::{transition, Face};

/// The face a list of colour variables gives (fish `resolve_spec_uncached`):
/// the first that names one, else the terminal's.
fn face_of(vars: &[&str]) -> Face {
    vars.iter()
        .find_map(|v| {
            let words = crate::ported::params::getaparam(v).or_else(|| crate::ported::params::getsparam(v).map(|s| vec![s]))?;
            if words.iter().all(String::is_empty) {
                return None;
            }
            Face::from_words(&words)
        })
        .unwrap_or(Face::DEFAULT)
}

/// The face of pager role `role` (`background`, `prefix`, `completion`,
/// `description`) in a cell that is `selected` or on a `secondary` row:
/// fish's role variable, then its fallback (highlight.rs `get_fallback`: a
/// selected or secondary role falls back to the plain one, the selected
/// background to `fish_color_search_match`), then `fish_color_normal`.
fn role_face(role: &str, selected: bool, secondary: bool) -> Face {
    let state = if selected { "selected_" } else if secondary { "secondary_" } else { "" };
    let var = format!("fish_pager_color_{state}{role}");
    let fallback = if state.is_empty() {
        String::new()
    } else if selected && role == "background" {
        "fish_color_search_match".to_string()
    } else {
        format!("fish_pager_color_{role}")
    };
    face_of(&[&var, &fallback, "fish_color_normal"])
}

/// A face as the parameters of its SGR sequence from the terminal's
/// default, after a reset (`0;1;4`), as complist's colour slots hold them;
/// `0` for the default itself.
fn sgr_params(face: Face) -> String {
    let seq = transition(Face::DEFAULT, face).0;
    let params = seq.trim_start_matches("\x1b[").trim_end_matches('m');
    // from a reset: going back to a cell's background after its bold prefix
    // must end the bold
    if params.is_empty() { "0".to_string() } else { format!("0;{params}") }
}

/// The colours of a cell: its background, then its prefix, completion and
/// description, each a foreground role over the background role (fish
/// `HighlightSpec::with_fg_bg`).
fn cell_faces(selected: bool, secondary: bool) -> [String; 4] {
    let bg = role_face("background", selected, secondary);
    let over_bg = |role: &str| sgr_params(role_face(role, selected, secondary).with_background_of(bg));
    [
        sgr_params(face_of(&["fish_color_normal"]).with_background_of(bg)),
        over_bg("prefix"),
        over_bg("completion"),
        over_bg("description"),
    ]
}

/// The cells of the list on screen, by the text they are shown as, with
/// the colours of each kind of cell ([plain, secondary] × [unselected,
/// selected]).
struct Painted {
    cells: std::collections::HashMap<String, Paint>,
    faces: [[[String; 4]; 2]; 2],
}

static PAINTED: std::sync::Mutex<Option<Painted>> = std::sync::Mutex::new(None);

/// Keep how the cells of `page` are painted, for complist to draw them in
/// fish's colours (see [`cell_colours`]); the colour variables are read now.
pub fn remember(page: &Page) {
    let cells = page.cells.iter().zip(&page.paint).filter(|(c, _)| !c.is_empty()).map(|(c, p)| (c.clone(), p.clone())).collect();
    let faces = [false, true].map(|secondary| [false, true].map(|selected| cell_faces(selected, secondary)));
    *PAINTED.lock().unwrap() = Some(Painted { cells, faces });
}

/// complist's colours for cell `display` of group `group`, when the list is
/// fish's pager: the colour of the cell, then one per part, and the
/// (first, last) character of each part (complist's `patcols`, `begpos`
/// and `endpos`).
pub fn cell_colours(group: &str, display: &str, selected: bool) -> Option<(Vec<String>, Vec<(i32, i32)>)> {
    if group != "fish" || !crate::extensions::emulation_startup::fish_mode() {
        return None;
    }
    let painted = PAINTED.lock().unwrap();
    let painted = painted.as_ref()?;
    let paint = painted.cells.get(display)?;
    let faces = &painted.faces[usize::from(paint.secondary)][usize::from(selected)];
    // complist counts bytes (clnicezputs `doiscol(i++)` per byte): from the
    // first byte of a part's first character to the last of its last
    let starts: Vec<usize> = display.char_indices().map(|(b, _)| b).chain(std::iter::once(display.len())).collect();
    let mut cols = vec![faces[0].clone()];
    let mut regions = Vec::new();
    for &(first, last, part) in &paint.spans {
        let (Some(&b), Some(&e)) = (starts.get(first), starts.get(last + 1)) else { continue };
        cols.push(faces[1 + part as usize].clone());
        regions.push((b as i32, e as i32 - 1));
    }
    Some((cols, regions))
}

/// The escape sequences that start and end fish's progress line (`…and 3
/// more rows`, `rows 1 to 9 of 20`, `(no matches)`): `fish_pager_color_progress`.
pub fn progress_sgr() -> (String, String) {
    let face = face_of(&["fish_pager_color_progress", "fish_color_normal"]);
    (transition(Face::DEFAULT, face).0, transition(face, Face::DEFAULT).0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(v: &[(&str, &str)]) -> Vec<Item> {
        v.iter().map(|(t, d)| Item { text: t.to_string(), desc: d.to_string(), prefix: 0 }).collect()
    }

    /// fish lists `tig <TAB>` in an 80-column terminal as three columns,
    /// descriptions in parentheses lined up per column, cut with `…`.
    #[test]
    fn columns_descriptions_and_ellipsis_as_fish() {
        let p = render(
            &items(&[
                ("-m", "Set file mode (as in chmod)"),
                ("-p", "Make parent directories as needed"),
                ("-v", "Print a message for each created directory"),
            ]),
            "-",
            200,
            40,
            Disclosure::First,
            false,
        );
        assert_eq!(p.rows, 1);
        assert_eq!(p.cells[0], "-m  (Set file mode (as in chmod))");
        assert_eq!(p.cells[2], "-v  (Print a message for each created directory)");
        // too narrow for the three side by side: one column, each cell as wide as the widest
        let p = render(&items(&[("-m", "Set file mode"), ("-p", "Make parents")]), "-", 20, 40, Disclosure::First, false);
        assert_eq!(p.rows, 2);
        assert_eq!(p.cells[0], "-m  (Set file mode)");
        assert_eq!(p.cells[1], "-p  (Make parents) ");
        let p = render(&items(&[("--long-option", "a long description here")]), "--", 20, 40, Disclosure::First, false);
        assert_eq!(p.cells[0], "--long-op…  (a lon…)");
    }

    /// Under a bare `-`, completions with the same description share a cell
    /// and the rest of them are not listed on their own; under `--co` (fish
    /// lists `--color` and `--color=` apart) they keep their own cells.
    #[test]
    fn same_description_joins_under_a_dash() {
        let v = items(&[("-p", "parents"), ("-v", "verbose"), ("--parents", "parents")]);
        let p = render(&v, "-", 80, 40, Disclosure::First, false);
        assert_eq!(p.cells[0], "-p  --parents  (parents)");
        assert_eq!(p.cells[2], "");
        let p = render(&v, "--co", 80, 40, Disclosure::First, false);
        assert_eq!(p.cells[2], "--parents  (parents)");
    }

    /// The first TAB shows at most half the terminal (4 rows at least) and
    /// says how many rows are left; once disclosed every row is shown.
    #[test]
    fn disclosure() {
        let many: Vec<Item> = (0..60).map(|i| Item { text: format!("item{i:02}-with-a-long-name-x"), desc: String::new(), prefix: 0 }).collect();
        let p = render(&many, "item", 80, 20, Disclosure::First, false);
        assert_eq!(p.rows, 9);
        assert_eq!(p.progress, "…and 11 more rows");
        assert_eq!(p.cells.iter().filter(|c| !c.is_empty()).count(), 27);
        let p = render(&many, "item", 80, 20, Disclosure::Disclosed, false);
        assert_eq!(p.rows, 19);
        assert_eq!(p.progress, "rows 1 to 19 of 20");
        let p = render(&many, "item", 80, 20, Disclosure::Selecting, false);
        assert_eq!(p.rows, 20);
        assert_eq!(p.progress, "");
    }

    /// A cell's parts as fish paints them: the pager prefix, the rest of the
    /// completion, the parentheses with the completion, the description; a
    /// cell on an odd row is secondary.
    #[test]
    fn cells_are_painted_in_parts() {
        let v = vec![
            Item { text: "…/afclip".into(), desc: "Audio".into(), prefix: 3 },
            Item { text: "/usr/bin/Asset".into(), desc: String::new(), prefix: 0 },
        ];
        // 20 columns: one column, the description lined up with the
        // second completion's
        let p = render(&v, "…/a", 20, 40, Disclosure::First, false);
        assert_eq!(p.cells[0], "…/afclip     (Audio)");
        assert_eq!(
            p.paint[0],
            Paint {
                spans: vec![
                    (0, 2, Part::Prefix),
                    (3, 7, Part::Completion),
                    (13, 13, Part::Completion),
                    (14, 18, Part::Description),
                    (19, 19, Part::Completion),
                ],
                secondary: false,
            }
        );
        assert_eq!(p.paint[1], Paint { spans: vec![(0, 13, Part::Completion)], secondary: true });
    }

    /// The search field of complete-and-search takes a row: with 23 rows
    /// free the first list shows 11 rows, with the field 10 (fish shows
    /// `/usr/bin/a` that way in a 24-row terminal); a search that leaves
    /// nothing says so.
    #[test]
    fn search_field_takes_a_row() {
        let many: Vec<Item> = (0..60).map(|i| Item { text: format!("item{i:02}-with-a-long-name-x"), desc: String::new(), prefix: 0 }).collect();
        assert_eq!(render(&many, "item", 80, 23, Disclosure::First, false).rows, 11);
        let p = render(&many, "item", 80, 23, Disclosure::First, true);
        assert_eq!(p.rows, 10);
        assert_eq!(p.progress, "…and 10 more rows");
        assert_eq!(render(&[], "item", 80, 23, Disclosure::First, true).progress, "(no matches)");
        assert_eq!(render(&[], "item", 80, 23, Disclosure::First, false).progress, "");
    }

    #[test]
    fn prefix_is_shortened() {
        assert_eq!(pager_prefix("src/ex"), "src/ex");
        assert_eq!(pager_prefix("/usr/local/lib/"), "…/");
        assert_eq!(pager_prefix("/usr/local/lib/py"), "…/py");
        assert_eq!(pager_prefix("abcdefghijkl"), "…defghijkl");
    }
}
