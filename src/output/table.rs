//! The plain table: rows grouped by kind, then the notes and the summary line.

use crate::holds;
use crate::model::{InstallKind, InstalledState, Item, Kind, LatestState, Owner, Report, StatusWord};

#[derive(Clone, Debug, Default)]
pub struct TableOptions {
    /// Colour the status words. Only for a terminal.
    pub colour: bool,
    /// Show only these kinds. All when empty.
    pub kinds: Vec<Kind>,
    /// List rows that something else manages one by one. Otherwise they are
    /// counted per manager.
    pub expand_managed: bool,
}

const RESET: &str = "\u{1b}[0m";
const DIM: &str = "\u{1b}[2m";
const BOLD: &str = "\u{1b}[1m";

fn colour_of(word: StatusWord) -> &'static str {
    match word {
        StatusWord::Current => "\u{1b}[32m",
        StatusWord::UpdateAvailable => "\u{1b}[33m",
        StatusWord::Broken => "\u{1b}[31m",
        StatusWord::NotChecked | StatusWord::CannotTell => "\u{1b}[36m",
        StatusWord::NoVersion => DIM,
    }
}

/// A size as people write it: `285 MB`.
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 10.0 { format!("{value:.0} {}", UNITS[unit]) } else { format!("{value:.1} {}", UNITS[unit]) }
}

pub fn installed_cell(item: &Item) -> String {
    match item.installed.state {
        InstalledState::Read => item.installed.version.clone().unwrap_or_default(),
        InstalledState::Pending => "...".to_string(),
        InstalledState::CannotTell | InstalledState::Broken => "?".to_string(),
        InstalledState::None => "-".to_string(),
    }
}

pub fn latest_cell(item: &Item) -> String {
    match item.latest.state {
        LatestState::Read => {
            let version = item.latest.version.clone().unwrap_or_default();
            match &item.latest.channel {
                Some(channel) => format!("{version} ({channel})"),
                None => version,
            }
        }
        LatestState::Pending => "...".to_string(),
        LatestState::NotChecked | LatestState::CannotTell => "?".to_string(),
        LatestState::NoSource | LatestState::None => "-".to_string(),
    }
}

/// The command names a row answers to: its own, and other names that lead to
/// the same file.
pub fn names_of(item: &Item) -> Vec<String> {
    let kind = item.system.kind;
    let mut names = vec![item.name.clone()];
    for path in &item.paths.also {
        if let Some((name, _)) = kind.command_of(&kind.file_name(path))
            && !names.iter().any(|known| kind.name_key(known) == kind.name_key(&name))
        {
            names.push(name);
        }
    }
    names
}

/// True for a row that something else manages, that muster did not
/// identify, and that muster reads nothing about and offers nothing for:
/// these are counted per manager. A row a manager's records claimed has a
/// version or an action, and is listed with the programs.
pub fn is_managed(item: &Item) -> bool {
    item.kind == Kind::Program
        && item.catalog.is_none()
        && matches!(item.owner, Owner::Manager { .. } | Owner::Npm)
        && item.install.kind == InstallKind::Unknown
        && item.actions.is_empty()
        && item.installed.state == InstalledState::None
}

/// The status as the list shows it: `held` for a row the user holds, so
/// that it reads as settled whatever its versions say.
pub fn status_cell(item: &Item) -> String {
    if item.is_held() { "held".to_string() } else { item.status.word.as_str().to_string() }
}

/// For a held row: the hold, then what its status would say.
pub fn held_line(item: &Item) -> Option<String> {
    let hold = item.held.as_ref()?;
    let mut text = holds::describe(hold);
    let word = item.status.word;
    if !matches!(word, StatusWord::Current | StatusWord::NoVersion) {
        text.push_str(&format!("; {}", word.as_str()));
        if !item.status.reason.is_empty() {
            text.push_str(&format!(": {}", item.status.reason));
        }
    }
    Some(text)
}

/// The line under a row that says more than its columns do.
pub fn detail_line(item: &Item) -> Option<String> {
    let mut parts = Vec::new();
    let explains = matches!(item.status.word, StatusWord::NotChecked | StatusWord::CannotTell | StatusWord::Broken)
        || (item.status.word == StatusWord::NoVersion && !item.likely.is_empty());
    if let Some(held) = held_line(item) {
        parts.push(held);
    } else if explains && !item.status.reason.is_empty() {
        parts.push(item.status.reason.clone());
    }
    if let Some(earlier) = &item.paths.shadowed_by {
        parts.push(format!("shadowed: {earlier} comes first on PATH"));
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

struct Grid {
    rows: Vec<(Vec<String>, Option<StatusWord>, Option<String>)>,
}

impl Grid {
    fn render(&self, headings: &[&str], status_column: Option<usize>, colour: bool, out: &mut String) {
        let mut widths: Vec<usize> = headings.iter().map(|heading| heading.chars().count()).collect();
        for (cells, _, _) in &self.rows {
            for (index, cell) in cells.iter().enumerate() {
                widths[index] = widths[index].max(cell.chars().count());
            }
        }
        let last = headings.len() - 1;
        let pad = |text: &str, index: usize| {
            if index == last { text.to_string() } else { format!("{text:<width$}", width = widths[index]) }
        };
        let heading: Vec<String> = headings.iter().enumerate().map(|(index, text)| pad(text, index)).collect();
        let heading = format!("  {}", heading.join("  "));
        out.push_str(&if colour {
            format!("{DIM}{}{RESET}\n", heading.trim_end())
        } else {
            format!("{}\n", heading.trim_end())
        });
        for (cells, word, detail) in &self.rows {
            let line: Vec<String> = cells
                .iter()
                .enumerate()
                .map(|(index, cell)| {
                    let padded = pad(cell, index);
                    match (colour, word, status_column) {
                        (true, Some(word), Some(column)) if column == index => {
                            format!("{}{padded}{RESET}", colour_of(*word))
                        }
                        _ => padded,
                    }
                })
                .collect();
            out.push_str(format!("  {}", line.join("  ")).trim_end());
            out.push('\n');
            if let Some(detail) = detail {
                out.push_str(&if colour {
                    format!("      {DIM}{detail}{RESET}\n")
                } else {
                    format!("      {detail}\n")
                });
            }
        }
    }
}

fn heading(text: &str, count: usize, colour: bool, out: &mut String) {
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&if colour { format!("{BOLD}{text}{RESET} ({count})\n") } else { format!("{text} ({count})\n") });
}

fn date_of(item: &Item) -> String {
    item.file.modified.as_deref().map_or("-".to_string(), |time| time[..10.min(time.len())].to_string())
}

pub fn render(report: &Report, options: &TableOptions) -> String {
    let mut out = String::new();
    let wanted = |kind: Kind| options.kinds.is_empty() || options.kinds.contains(&kind);
    let colour = options.colour;

    for kind in Kind::ALL {
        if !wanted(kind) {
            continue;
        }
        let rows: Vec<&Item> = report
            .items
            .iter()
            .filter(|item| item.kind == kind && (options.expand_managed || !is_managed(item)))
            .collect();
        if rows.is_empty() {
            continue;
        }
        heading(kind.heading(), rows.len(), colour, &mut out);
        if kind == Kind::Skill {
            let rows = rows
                .into_iter()
                .filter_map(|item| {
                    let skill = item.skill.as_ref()?;
                    let source =
                        skill.source.as_deref().unwrap_or_default().split('/').take(2).collect::<Vec<_>>().join("/");
                    let cells = vec![
                        item.name.clone(),
                        item.system.label(),
                        skill.agents.join(", "),
                        crate::skills::Skill::label(item).to_string(),
                        source,
                    ];
                    // Keep one line per installation. The interactive details
                    // and JSON report carry the description and comparison.
                    Some((cells, Some(item.status.word), None))
                })
                .collect();
            Grid { rows }.render(&["NAME", "SYSTEM", "FOUND IN", "STATUS", "SOURCE"], Some(3), colour, &mut out);
            continue;
        }
        let versioned = matches!(kind, Kind::Agent | Kind::Program);
        let grid = Grid {
            rows: rows
                .iter()
                .map(|item| {
                    let cells = if versioned {
                        vec![
                            item.name.clone(),
                            item.system.label(),
                            installed_cell(item),
                            latest_cell(item),
                            status_cell(item),
                            item.owner.label(),
                            item.paths.found.clone(),
                        ]
                    } else {
                        vec![
                            item.name.clone(),
                            item.system.label(),
                            human_size(item.file.size),
                            date_of(item),
                            item.status.reason.clone(),
                            item.paths.found.clone(),
                        ]
                    };
                    // A held row is not coloured: it needs nothing.
                    let word = (!item.is_held()).then_some(item.status.word);
                    (cells, word, if versioned { detail_line(item) } else { None })
                })
                .collect(),
        };
        if versioned {
            grid.render(
                &["NAME", "SYSTEM", "INSTALLED", "LATEST", "STATUS", "MANAGED BY", "PATH"],
                Some(4),
                colour,
                &mut out,
            );
        } else {
            grid.render(&["NAME", "SYSTEM", "SIZE", "CHANGED", "WHAT IT IS", "PATH"], None, colour, &mut out);
        }
    }

    // Rows that something else manages: one line per manager and folder.
    if wanted(Kind::Program) && !options.expand_managed {
        let managed: Vec<&Item> = report.items.iter().filter(|item| is_managed(item)).collect();
        let mut groups: Vec<(String, String, String, Vec<String>)> = Vec::new();
        for item in &managed {
            let folder = item.paths.found.rsplit_once(['\\', '/']).map_or("", |(folder, _)| folder).to_string();
            let key = (item.owner.label(), item.system.label(), folder);
            match groups.iter_mut().find(|group| (&group.0, &group.1, &group.2) == (&key.0, &key.1, &key.2)) {
                Some(group) => group.3.extend(names_of(item)),
                None => groups.push((key.0, key.1, key.2, names_of(item))),
            }
        }
        if !groups.is_empty() {
            let programs = groups.iter().map(|group| group.3.len()).sum();
            heading("Managed by something else", programs, colour, &mut out);
            let grid = Grid {
                rows: groups
                    .iter()
                    .map(|(owner, system, folder, names)| {
                        (vec![owner.clone(), system.clone(), names.len().to_string(), folder.clone()], None, None)
                    })
                    .collect(),
            };
            grid.render(&["MANAGED BY", "SYSTEM", "PROGRAMS", "FOLDER"], None, colour, &mut out);
            out.push_str("  (muster list --kind programs lists each one)\n");
        }
    }

    if !report.notes.is_empty() {
        out.push_str("\nNotes\n");
        for note in &report.notes {
            out.push_str(&format!("  - {}\n", note.text));
        }
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&report.summary.line());
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_sizes_the_way_people_do() {
        assert_eq!(human_size(96), "96 B");
        assert_eq!(human_size(2_599), "2.5 KB");
        assert_eq!(human_size(285_426_664), "272 MB");
        assert_eq!(human_size(5 * 1024 * 1024 * 1024), "5.0 GB");
    }
}
