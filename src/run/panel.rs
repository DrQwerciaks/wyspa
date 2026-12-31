//! The Run tab: the programs OpenIDEA can start for the project folders in
//! Settings, each a click away. Programs that are starting, running or
//! stopping are gathered at the top, where they can be watched and stopped.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::{News, ProjectRuns, RunConfig, classpath_jar, launch, refresh, stop, stop_local, watch};
use crate::config::RunFavorite;
use crate::events::{AppEvent, EventSender};
use crate::i18n::tr;
use crate::layout::RectF;
use crate::panels::{Capsule, Ctx, Panel, PanelId};
use crate::settings::edit::{save_key, toml_string};
use crate::ui::confirm::DANGER;
use crate::ui::hit::{Action, HitRegion};
use crate::ui::painter::{Align, Painter, TextStyle};

const HEADER_H: f32 = 32.0;
const ROW_H: f32 = 36.0;
const ROW_GAP: f32 = 4.0;
const PROJECT_H: f32 = 22.0;
const AFTER_PROJECT: f32 = 12.0;
const AFTER_GROUP: f32 = 8.0;
const WHEEL_STEP: f32 = 34.0;
/// How old the list may be when the tab opens again before it is asked anew.
const FRESH: Duration = Duration::from_secs(20);
/// Room on the right of a program for "Starting…" or "Finished".
const STATE_W: f32 = 86.0;
/// The Stop button on a running program.
const STOP_W: f32 = 28.0;
/// The Restart button beside it.
const RESTART_W: f32 = 28.0;
/// The star button at the right of a program.
const STAR_W: f32 = 26.0;
/// The circle-arrow and pin buttons at the right of the header.
const TOP_BTN_W: f32 = 28.0;

const GLYPH_PLAY: char = '\u{E768}';
const GLYPH_FOLDER: char = '\u{E8B7}';
/// A filled circle, for a program that is running.
const GLYPH_RUNNING: char = '\u{E7C8}';
/// Two arrows in a ring, for one that is starting or stopping.
const GLYPH_SYNC: char = '\u{E895}';
/// A small square, for Stop.
const GLYPH_STOP: char = '\u{E71A}';
/// A ring arrow, for Restart.
const GLYPH_RESTART: char = '\u{E72C}';
/// A ring arrow for asking the list again.
const GLYPH_REFRESH: char = '\u{E72C}';
/// An outline pin, for keeping the island on show; filled while it does.
const GLYPH_PIN: char = '\u{E718}';
const GLYPH_PINNED: char = '\u{E840}';
/// An empty star, for a program not kept at the top; filled, for one kept.
const GLYPH_STAR: char = '\u{E734}';
const GLYPH_STAR_FULL: char = '\u{E735}';
const RUNNING_GREEN: crate::config::Rgba = crate::config::Rgba(0x4C, 0xD1, 0x7C, 0xFF);
const FAVORITE_GOLD: crate::config::Rgba = crate::config::Rgba(0xFF, 0xC8, 0x3D, 0xFF);

#[derive(Clone, Debug, PartialEq)]
pub enum RunAction {
    Refresh,
    /// Start program `config` of project `project` (its places in the list).
    Launch(usize, usize),
    /// Stop program `config` of project `project` (its places in the list).
    Stop(usize, usize),
    /// Stop program `config` of project `project` and start it again.
    Restart(usize, usize),
    /// Keep program `config` of project `project` among the favorites, or drop it.
    Favorite(usize, usize),
    /// Keep the island from hiding while this tab is open, or let it close again.
    Pin,
}

#[derive(Clone, Debug, PartialEq)]
enum LaunchState {
    Starting,
    Running { run_id: Option<i64> },
    /// On its way out; `restart` says to start it again once it has ended.
    Stopping { run_id: Option<i64>, restart: bool },
    Finished,
    Failed(String),
}

impl LaunchState {
    /// In the group at the top: still on its way, running or on its way out.
    fn is_active(&self) -> bool {
        matches!(self, LaunchState::Starting | LaunchState::Running { .. } | LaunchState::Stopping { .. })
    }
}

/// The states of programs: project folder -> program name -> state.
type ByProgram<V> = HashMap<String, HashMap<String, V>>;

fn get_at<'a, V>(map: &'a ByProgram<V>, project: &str, name: &str) -> Option<&'a V> {
    map.get(project)?.get(name)
}

fn put_at<V>(map: &mut ByProgram<V>, project: &str, name: &str, value: V) {
    map.entry(project.to_string()).or_default().insert(name.to_string(), value);
}

fn take_at<V>(map: &mut ByProgram<V>, project: &str, name: &str) {
    if let Some(programs) = map.get_mut(project) {
        programs.remove(name);
        if programs.is_empty() {
            map.remove(project);
        }
    }
}

/// The programs of the loaded lists that belong in the top group, in the
/// order they show in their folders.
fn active_programs(projects: &[ProjectRuns], launched: &ByProgram<LaunchState>) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (pi, project) in projects.iter().enumerate() {
        for (ci, config) in project.configs.iter().enumerate() {
            if get_at(launched, &project.path, &config.name).is_some_and(LaunchState::is_active) {
                out.push((pi, ci));
            }
        }
    }
    out
}

/// The favorites of the loaded lists that belong in the favorites group, in
/// the order they were starred; programs already in the running group are
/// left to it.
fn favorite_programs(projects: &[ProjectRuns], favorites: &[RunFavorite], launched: &ByProgram<LaunchState>) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for favorite in favorites {
        let Some(pi) = projects.iter().position(|p| p.path == favorite.path) else { continue };
        let Some(ci) = projects[pi].configs.iter().position(|c| c.name == favorite.name) else { continue };
        if !get_at(launched, &favorite.path, &favorite.name).is_some_and(LaunchState::is_active) {
            out.push((pi, ci));
        }
    }
    out
}

/// `favorites` with the program added at the end, or taken out.
fn toggled(favorites: &[RunFavorite], project: &str, name: &str) -> Vec<RunFavorite> {
    let mut list = favorites.to_vec();
    if let Some(i) = list.iter().position(|f| f.path == project && f.name == name) {
        list.remove(i);
    } else {
        list.push(RunFavorite { path: project.to_string(), name: name.to_string() });
    }
    list
}

/// The `favorites` value as the config keeps it: a TOML array of inline tables.
fn favorites_toml(favorites: &[RunFavorite]) -> String {
    let items: Vec<String> = favorites
        .iter()
        .map(|f| format!("{{ path = {}, name = {} }}", toml_string(&f.path), toml_string(&f.name)))
        .collect();
    format!("[{}]", items.join(", "))
}

pub struct RunPanel {
    tx: EventSender,
    folders: Vec<String>,
    projects: Vec<ProjectRuns>,
    loading: bool,
    /// When the list last came in.
    last: Option<Instant>,
    launched: ByProgram<LaunchState>,
    /// Why the last Stop didn't go through, while the program still runs.
    notes: ByProgram<String>,
    /// Programs kept at the top, in the order they were starred.
    favorites: Vec<RunFavorite>,
    /// Processes of programs found running in OpenIDEA that this island did
    /// not start itself (no run id to stop them by): project -> program -> pids.
    found_pids: ByProgram<Vec<u32>>,
    /// Processes of programs this island started itself without OpenIDEA (a
    /// restart, or a command that needs no classpath from OpenIDEA).
    local_pids: ByProgram<Vec<u32>>,
    /// The classpath jar a Java program ran with, kept so that a restart can
    /// start it again here instead of asking OpenIDEA.
    classpath_jars: ByProgram<String>,
    /// While pinned the island stays open on this tab, like music keeps it on show.
    pinned: bool,
    scroll: f32,
    list: RectF,
    over_list: bool,
    hover: Option<(f32, f32)>,
}

impl RunPanel {
    pub fn new(tx: EventSender) -> Self {
        RunPanel {
            tx,
            folders: Vec::new(),
            projects: Vec::new(),
            loading: false,
            last: None,
            launched: HashMap::new(),
            notes: HashMap::new(),
            favorites: Vec::new(),
            found_pids: HashMap::new(),
            local_pids: HashMap::new(),
            classpath_jars: HashMap::new(),
            pinned: false,
            scroll: 0.0,
            list: RectF::default(),
            over_list: false,
            hover: None,
        }
    }

    /// Takes the folders from the config; true when they changed.
    fn sync(&mut self, folders: &[String]) -> bool {
        if self.folders == folders {
            return false;
        }
        self.folders = folders.to_vec();
        self.projects.clear();
        self.launched.clear();
        self.notes.clear();
        self.found_pids.clear();
        self.local_pids.clear();
        self.classpath_jars.clear();
        self.last = None;
        // An answer asked for for the old folders is on its way and will be let go.
        self.loading = false;
        self.scroll = 0.0;
        true
    }

    fn start_refresh(&mut self) {
        if self.loading {
            return;
        }
        if self.folders.is_empty() {
            self.projects.clear();
            self.last = Some(Instant::now());
            return;
        }
        self.loading = true;
        refresh(self.tx.clone(), self.folders.clone());
    }

    fn state_of(&self, project: &str, name: &str) -> Option<&LaunchState> {
        get_at(&self.launched, project, name)
    }

    fn is_favorite(&self, project: &str, name: &str) -> bool {
        self.favorites.iter().any(|f| f.path == project && f.name == name)
    }

    /// Takes the favorites from the config; true when they changed.
    fn sync_favorites(&mut self, favorites: &[RunFavorite]) -> bool {
        if self.favorites == favorites {
            return false;
        }
        self.favorites = favorites.to_vec();
        true
    }

    /// Stars or unstars a program, and writes the list to the config.
    fn toggle_favorite(&mut self, project: &str, name: &str) {
        let list = toggled(&self.favorites, project, name);
        match save_key("run", "favorites", &favorites_toml(&list)) {
            Ok(_) => self.favorites = list,
            Err(e) => crate::log::debug(&format!("run favorites: {e}")),
        }
    }

    /// Keeps the island open on this tab, or lets it hide again; the choice
    /// is kept in the config.
    fn toggle_pin(&mut self) {
        let pinned = !self.pinned;
        match save_key("run", "pinned", if pinned { "true" } else { "false" }) {
            Ok(_) => self.pinned = pinned,
            Err(e) => crate::log::debug(&format!("run pinned: {e}")),
        }
    }

    fn note_of(&self, project: &str, name: &str) -> Option<&String> {
        get_at(&self.notes, project, name)
    }

    /// Whether the program can be stopped or restarted now: one this island
    /// started (its run id) or one found running in OpenIDEA (its processes).
    fn can_stop(&self, project: &str, name: &str, state: Option<&LaunchState>) -> bool {
        match state {
            Some(LaunchState::Running { run_id: Some(_) }) => true,
            Some(LaunchState::Running { run_id: None }) => {
                get_at(&self.local_pids, project, name).is_some_and(|pids| !pids.is_empty())
                    || get_at(&self.found_pids, project, name).is_some_and(|pids| !pids.is_empty())
            }
            _ => false,
        }
    }

    /// The processes of a run that has no run id of ours: one found in
    /// OpenIDEA, or one started here.
    fn pids_of(&self, project: &str, name: &str) -> Vec<u32> {
        get_at(&self.local_pids, project, name)
            .or_else(|| get_at(&self.found_pids, project, name))
            .cloned()
            .unwrap_or_default()
    }

    /// Takes in the programs `refresh` found running in OpenIDEA: ones
    /// started before this island began, or from OpenIDEA's own window.
    /// Returns the ones that need watching for their end.
    fn adopt_running(&mut self, list: &[ProjectRuns]) -> Vec<(String, String, Vec<u32>)> {
        let mut watch_these = Vec::new();
        for project in list {
            for found in &project.running {
                match self.state_of(&project.path, &found.name) {
                    Some(LaunchState::Running { run_id: None }) => {
                        // A run this island started here keeps its own processes;
                        // one found before keeps its list up to date.
                        if get_at(&self.local_pids, &project.path, &found.name).is_none() {
                            put_at(&mut self.found_pids, &project.path, &found.name, found.pids.clone());
                        }
                    }
                    Some(LaunchState::Running { run_id: Some(_) } | LaunchState::Starting | LaunchState::Stopping { .. } | LaunchState::Failed(_)) => {}
                    _ => {
                        put_at(&mut self.launched, &project.path, &found.name, LaunchState::Running { run_id: None });
                        put_at(&mut self.found_pids, &project.path, &found.name, found.pids.clone());
                        watch_these.push((project.path.clone(), found.name.clone(), found.pids.clone()));
                    }
                }
            }
        }
        // A program taken in before that the refresh no longer finds has ended.
        let listed = |path: &str, name: &str| list.iter().any(|p| p.path == path && p.running.iter().any(|r| r.name == name));
        let gone: Vec<(String, String)> = self
            .found_pids
            .iter()
            .flat_map(|(path, names)| names.keys().map(move |name| (path.clone(), name.clone())))
            .filter(|(path, name)| list.iter().any(|p| &p.path == path) && !listed(path, name))
            .collect();
        for (path, name) in gone {
            take_at(&mut self.found_pids, &path, &name);
            if matches!(self.state_of(&path, &name), Some(LaunchState::Running { run_id: None })) {
                put_at(&mut self.launched, &path, &name, LaunchState::Finished);
            }
        }
        watch_these
    }

    /// Takes in what the background threads say about the programs: their
    /// folders' lists, a start, an end or a stop.
    fn handle_news(&mut self, news: &News) -> bool {
        match news {
            News::Configs(list) => {
                if answers_folders(&self.folders, list) {
                    for (path, name, pids) in self.adopt_running(list) {
                        watch(self.tx.clone(), path, name, pids);
                    }
                    self.projects = list.clone();
                    self.loading = false;
                    self.last = Some(Instant::now());
                    return true;
                }
                false
            }
            News::Launched { path, name, result } => {
                if !self.folders.contains(path) {
                    return false;
                }
                let (state, pids) = match result {
                    Ok(info) => {
                        let state = if info.exit_code.is_some() { LaunchState::Finished } else { LaunchState::Running { run_id: info.run_id } };
                        (state, info.pids.clone())
                    }
                    Err(why) => (LaunchState::Failed(why.clone()), Vec::new()),
                };
                take_at(&mut self.notes, path, name);
                take_at(&mut self.found_pids, path, name);
                take_at(&mut self.local_pids, path, name);
                // A Java run's classpath jar, kept for starting it here when it is restarted.
                if let Some(jar) = classpath_jar(&pids) {
                    put_at(&mut self.classpath_jars, path, name, jar);
                }
                if matches!(state, LaunchState::Running { run_id: None }) && !pids.is_empty() {
                    put_at(&mut self.local_pids, path, name, pids);
                }
                put_at(&mut self.launched, path, name, state);
                true
            }
            News::Exited { path, name, run_id: ended } => {
                if !self.folders.contains(path) {
                    return false;
                }
                let Some(state) = self.state_of(path, name).cloned() else { return false };
                let current = match &state {
                    LaunchState::Running { run_id } | LaunchState::Stopping { run_id, .. } => run_id,
                    // A new launch is on its way: this is the old program ending
                    // after its restart was asked for, not the new one.
                    LaunchState::Starting => return false,
                    _ => {
                        take_at(&mut self.notes, path, name);
                        take_at(&mut self.found_pids, path, name);
                        take_at(&mut self.local_pids, path, name);
                        put_at(&mut self.launched, path, name, LaunchState::Finished);
                        return true;
                    }
                };
                // An old run's end is not the one now on show.
                if current.is_some() && current != ended {
                    return false;
                }
                take_at(&mut self.notes, path, name);
                match state {
                    LaunchState::Stopping { restart: true, .. } => {
                        take_at(&mut self.found_pids, path, name);
                        take_at(&mut self.local_pids, path, name);
                        self.relaunch(path, name);
                    }
                    _ => {
                        take_at(&mut self.found_pids, path, name);
                        take_at(&mut self.local_pids, path, name);
                        put_at(&mut self.launched, path, name, LaunchState::Finished);
                    }
                }
                true
            }
            News::Stopped { path, name, result } => {
                if !self.folders.contains(path) {
                    return false;
                }
                // An answer for a stop that has since been overtaken by the
                // program's end (which already restarted or finished it).
                let Some(LaunchState::Stopping { run_id, restart }) = self.state_of(path, name).cloned() else { return false };
                match result {
                    // Still on its way out: the sync icon stays until Exited.
                    Ok(true) => {}
                    Ok(false) => {
                        take_at(&mut self.notes, path, name);
                        if restart {
                            take_at(&mut self.found_pids, path, name);
                            take_at(&mut self.local_pids, path, name);
                            self.relaunch(path, name);
                        } else {
                            take_at(&mut self.found_pids, path, name);
                            take_at(&mut self.local_pids, path, name);
                            put_at(&mut self.launched, path, name, LaunchState::Finished);
                        }
                    }
                    Err(why) => {
                        put_at(&mut self.launched, path, name, LaunchState::Running { run_id });
                        put_at(&mut self.notes, path, name, why.clone());
                    }
                }
                true
            }
        }
    }

    /// Starts a program again (after a restart), through OpenIDEA like its
    /// first start so that OpenIDEA follows the run too.
    fn relaunch(&mut self, path: &str, name: &str) {
        put_at(&mut self.launched, path, name, LaunchState::Starting);
        launch(self.tx.clone(), path.to_string(), name.to_string());
    }

    fn draw_header(&self, p: &mut Painter, area: RectF, hits: &mut Vec<HitRegion>) {
        let theme = p.theme.clone();
        let (t, dim, accent) = (theme.text, theme.subtext, theme.accent);
        let title = TextStyle { size: 11.5, weight: 700, color: dim, ..TextStyle::default() };
        p.text("OpenIDEA", RectF { x: area.x + 2.0, y: area.y, w: area.w - 100.0, h: HEADER_H }, &title);
        // Two icon buttons on the right: ask again, and keep running programs fixed.
        let y = area.y + 3.0;
        let pin_btn = RectF { x: area.x + area.w - TOP_BTN_W, y, w: TOP_BTN_W, h: 24.0 };
        let refresh_btn = RectF { x: pin_btn.x - 4.0 - TOP_BTN_W, y, w: TOP_BTN_W, h: 24.0 };
        let hot = |btn: RectF| self.hover.is_some_and(|(x, y)| btn.contains(x, y));
        // Refresh: the ring arrow, quiet while it is already asking.
        let hot_refresh = hot(refresh_btn);
        if hot_refresh && !self.loading {
            p.chosen(refresh_btn);
        } else {
            p.button(refresh_btn);
        }
        p.icon(GLYPH_REFRESH, refresh_btn, 11.5, if self.loading { dim } else { t });
        hits.push(HitRegion { rect: refresh_btn, action: Action::Run(RunAction::Refresh), drag: false });
        // Pin: filled and in the accent colour while running programs are fixed.
        let hot_pin = hot(pin_btn);
        if hot_pin {
            p.chosen(pin_btn);
        } else {
            p.button(pin_btn);
        }
        p.icon(if self.pinned { GLYPH_PINNED } else { GLYPH_PIN }, pin_btn, 11.5, if self.pinned { accent } else { t });
        hits.push(HitRegion { rect: pin_btn, action: Action::Run(RunAction::Pin), drag: false });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_program(&self, p: &mut Painter, list: RectF, row: RectF, pi: usize, ci: usize, config: &RunConfig, project: &str, active: bool, hits: &mut Vec<HitRegion>) {
        let theme = p.theme.clone();
        let t = theme.text;
        let dim = theme.subtext;
        let accent = theme.accent;
        let state = self.state_of(project, &config.name);
        let hot = self.hover.is_some_and(|(x, y)| row.contains(x, y));
        let fill = if hot { rgba(t, 0x17) } else { rgba(t, 0x0C) };
        p.round_rect(row, 8.0, fill);
        p.round_rect_stroke(row, 8.0, 1.0, rgba(t, if hot { 0x24 } else { 0x12 }));
        // Running is a filled circle in green; starting and stopping turn.
        let (glyph, colour) = match state {
            Some(LaunchState::Running { .. }) => (GLYPH_RUNNING, RUNNING_GREEN),
            Some(LaunchState::Starting | LaunchState::Stopping { .. }) => (GLYPH_SYNC, accent),
            _ => (GLYPH_PLAY, accent),
        };
        p.icon(glyph, RectF { x: row.x + 6.0, w: 26.0, ..row }, if glyph == GLYPH_PLAY { 11.5 } else { 12.0 }, colour);
        // Only the part on show can be clicked, and active programs only stop.
        // The buttons come after the row, so their hits win over its own.
        if !active {
            push_hit(hits, list, row, Action::Run(RunAction::Launch(pi, ci)));
        }
        let star_rect = RectF { x: row.x + row.w - 8.0 - STAR_W, y: row.y + (ROW_H - 24.0) / 2.0, w: STAR_W, h: 24.0 };
        let can_stop = self.can_stop(project, &config.name, state);
        let stop_rect = can_stop.then(|| RectF { x: star_rect.x - 4.0 - STOP_W, y: row.y + 6.0, w: STOP_W, h: ROW_H - 12.0 });
        let restart_rect = stop_rect.map(|r| RectF { x: r.x - 4.0 - RESTART_W, y: r.y, w: RESTART_W, h: r.h });
        let text_right = restart_rect.or(stop_rect).map_or(star_rect.x - 2.0, |r| r.x - 6.0);
        // A running program says so with its green circle and its two buttons;
        // the others say their state in words.
        let said: Option<(&str, crate::config::Rgba)> = match state {
            Some(LaunchState::Starting) => Some((tr("Starting…"), accent)),
            Some(LaunchState::Stopping { restart: true, .. }) => Some((tr("Restarting…"), accent)),
            Some(LaunchState::Stopping { .. }) => Some((tr("Stopping…"), accent)),
            Some(LaunchState::Finished) => Some((tr("Finished"), dim)),
            _ => None,
        };
        let state_rect = said.map(|_| RectF { x: text_right - STATE_W, y: row.y, w: STATE_W, h: ROW_H });
        let words_w = (state_rect.map_or(text_right, |r| r.x) - 6.0 - (row.x + 36.0)).max(20.0);
        p.text(&config.name, RectF { x: row.x + 36.0, y: row.y + 5.0, w: words_w, h: 16.0 }, &TextStyle { size: 12.5, weight: 600, color: t, ..TextStyle::default() });
        let plain = if config.description.is_empty() { config.command.clone() } else { format!("{}  ·  {}", config.description, config.command) };
        let (detail, detail_colour) = match state {
            Some(LaunchState::Failed(why)) => (why.as_str(), DANGER),
            _ => match self.note_of(project, &config.name) {
                Some(why) => (why.as_str(), DANGER),
                None => (plain.as_str(), dim),
            },
        };
        p.text(detail, RectF { x: row.x + 36.0, y: row.y + 20.0, w: words_w, h: 14.0 }, &TextStyle { size: 10.5, color: detail_colour, ..TextStyle::default() });
        if let (Some((said, colour)), Some(rect)) = (said, state_rect) {
            let st = TextStyle { size: 11.0, weight: 600, color: colour, align: Align::Right, ..TextStyle::default() };
            p.text(said, rect, &st);
        }
        if let Some(btn) = restart_rect {
            let hot_restart = self.hover.is_some_and(|(x, y)| btn.contains(x, y));
            if hot_restart {
                p.chosen(btn);
            } else {
                p.button(btn);
            }
            p.icon(GLYPH_RESTART, btn, 11.5, t);
            push_hit(hits, list, btn, Action::Run(RunAction::Restart(pi, ci)));
        }
        if let Some(btn) = stop_rect {
            let hot_stop = self.hover.is_some_and(|(x, y)| btn.contains(x, y));
            if hot_stop {
                p.chosen(btn);
            } else {
                p.button(btn);
            }
            p.icon(GLYPH_STOP, btn, 9.0, DANGER);
            push_hit(hits, list, btn, Action::Run(RunAction::Stop(pi, ci)));
        }
        // The star: gold when filled, a quiet outline until hovered.
        let favorite = self.is_favorite(project, &config.name);
        let hot_star = self.hover.is_some_and(|(x, y)| star_rect.contains(x, y));
        let (star_glyph, star_colour) = if favorite {
            (GLYPH_STAR_FULL, FAVORITE_GOLD)
        } else if hot_star {
            (GLYPH_STAR, t)
        } else {
            (GLYPH_STAR, dim)
        };
        p.icon(star_glyph, star_rect, 12.0, star_colour);
        push_hit(hits, list, star_rect, Action::Run(RunAction::Favorite(pi, ci)));
    }

    fn draw_list(&mut self, p: &mut Painter, list: RectF, hits: &mut Vec<HitRegion>) {
        let theme = p.theme.clone();
        let dim = theme.subtext;
        if self.folders.is_empty() {
            p.sign(list, GLYPH_PLAY, dim, tr("No project folders"), tr("Add OpenIDEA projects in Settings > Run."));
            return;
        }
        if self.projects.is_empty() {
            if self.loading {
                p.sign(list, GLYPH_PLAY, theme.accent, tr("Reading run configurations…"), "");
            }
            return;
        }
        let active = active_programs(&self.projects, &self.launched);
        let favorites = favorite_programs(&self.projects, &self.favorites, &self.launched);
        // Lay out the rows first, to know how far they scroll.
        enum Item<'a> {
            Group { glyph: char, colour: crate::config::Rgba, title: &'a str, count: usize },
            Project(&'a str),
            Program { pi: usize, ci: usize, active: bool },
            Note { text: &'a str, bad: bool },
        }
        let mut rows: Vec<(f32, f32, Item)> = Vec::new();
        let mut y = 0.0f32;
        // The running group first, then the favorites (which leave out
        // whatever is up there already).
        let groups: [(&[(usize, usize)], bool, char, crate::config::Rgba, &str); 2] = [
            (&active, true, GLYPH_RUNNING, RUNNING_GREEN, tr("Running")),
            (&favorites, false, GLYPH_STAR_FULL, FAVORITE_GOLD, tr("Favorites")),
        ];
        for (items, running, glyph, colour, title) in groups {
            if items.is_empty() {
                continue;
            }
            rows.push((y, PROJECT_H, Item::Group { glyph, colour, title, count: items.len() }));
            y += PROJECT_H;
            for &(pi, ci) in items {
                rows.push((y, ROW_H, Item::Program { pi, ci, active: running }));
                y += ROW_H + ROW_GAP;
            }
            y += AFTER_GROUP;
        }
        for (pi, project) in self.projects.iter().enumerate() {
            rows.push((y, PROJECT_H, Item::Project(&project.path)));
            y += PROJECT_H;
            if let Some(error) = &project.error {
                let st = TextStyle { size: 11.5, color: DANGER, ..TextStyle::default() };
                let h = p.lines_height(error, list.w - 24.0, &st).map_or(18.0, |(h, _)| h + 2.0);
                rows.push((y, h, Item::Note { text: error, bad: true }));
                y += h;
            } else if project.configs.is_empty() {
                let h = 22.0;
                rows.push((y, h, Item::Note { text: tr("Nothing to run in this folder."), bad: false }));
                y += h;
            } else {
                // Programs in the top group are not shown again here.
                let here: Vec<usize> = (0..project.configs.len())
                    .filter(|&ci| !self.state_of(&project.path, &project.configs[ci].name).is_some_and(LaunchState::is_active))
                    .collect();
                if here.is_empty() {
                    let h = 22.0;
                    rows.push((y, h, Item::Note { text: tr("All programs in this folder are running."), bad: false }));
                    y += h;
                } else {
                    for ci in here {
                        rows.push((y, ROW_H, Item::Program { pi, ci, active: false }));
                        y += ROW_H + ROW_GAP;
                    }
                    y -= ROW_GAP;
                }
            }
            y += AFTER_PROJECT;
        }
        let total = (y - AFTER_PROJECT).max(0.0);
        self.scroll = self.scroll.clamp(0.0, (total - list.h).max(0.0));
        p.push_clip(list);
        for (top, h, item) in rows {
            let at = list.y + top - self.scroll;
            if at + h <= list.y || at >= list.y + list.h {
                continue;
            }
            match item {
                Item::Group { glyph, colour, title, count } => {
                    let row = RectF { x: list.x, y: at, w: list.w, h: PROJECT_H };
                    p.icon(glyph, RectF { x: row.x, w: 20.0, ..row }, if glyph == GLYPH_STAR_FULL { 11.5 } else { 9.5 }, colour);
                    p.text(title, RectF { x: row.x + 22.0, w: row.w - 52.0, ..row }, &TextStyle { size: 11.5, weight: 600, color: dim, ..TextStyle::default() });
                    let count = count.to_string();
                    p.text(&count, RectF { x: row.x + row.w - 30.0, w: 30.0, ..row }, &TextStyle { size: 11.0, weight: 600, color: dim, align: Align::Right, ..TextStyle::default() });
                }
                Item::Project(path) => {
                    let row = RectF { x: list.x, y: at, w: list.w, h: PROJECT_H };
                    p.icon(GLYPH_FOLDER, RectF { x: row.x, w: 20.0, ..row }, 10.5, dim);
                    p.text(path, RectF { x: row.x + 22.0, w: row.w - 22.0, ..row }, &TextStyle { size: 11.5, weight: 600, color: dim, ..TextStyle::default() });
                }
                Item::Program { pi, ci, active } => {
                    let Some(project) = self.projects.get(pi) else { continue };
                    let Some(config) = project.configs.get(ci) else { continue };
                    let row = RectF { x: list.x, y: at, w: list.w, h };
                    self.draw_program(p, list, row, pi, ci, config, &project.path, active, hits);
                }
                Item::Note { text, bad } => {
                    let row = RectF { x: list.x + 4.0, y: at, w: list.w - 8.0, h };
                    if bad {
                        let st = TextStyle { size: 11.5, color: DANGER, ..TextStyle::default() };
                        if let Some(layout) = p.lines(text, row.w - 4.0, &st) {
                            p.draw_lines(&layout, row.x + 2.0, row.y + 1.0, DANGER);
                        }
                    } else {
                        p.text(text, row, &TextStyle { size: 11.5, color: dim, ..TextStyle::default() });
                    }
                }
            }
        }
        p.pop_clip();
    }
}

fn rgba(c: crate::config::Rgba, a: u8) -> crate::config::Rgba {
    crate::config::Rgba(c.0, c.1, c.2, a)
}

/// Adds a hit for the part of `rect` that shows inside `list`.
fn push_hit(hits: &mut Vec<HitRegion>, list: RectF, rect: RectF, action: Action) {
    let top = rect.y.max(list.y);
    let bottom = (rect.y + rect.h).min(list.y + list.h);
    if bottom > top {
        hits.push(HitRegion { rect: RectF { y: top, h: bottom - top, ..rect }, action, drag: false });
    }
}

/// Whether `list` answers for exactly the folders now in the config (not one
/// asked for before they changed).
fn answers_folders(folders: &[String], list: &[ProjectRuns]) -> bool {
    list.iter().map(|p| p.path.as_str()).eq(folders.iter().map(String::as_str))
}

impl Panel for RunPanel {
    fn id(&self) -> PanelId {
        PanelId::Run
    }

    fn on_open(&mut self, ctx: &mut Ctx) {
        let folders = ctx.cfg.run.folders.clone();
        self.sync(&folders);
        let favorites = ctx.cfg.run.favorites.clone();
        self.sync_favorites(&favorites);
        self.pinned = ctx.cfg.run.pinned;
        let stale = self.last.is_none_or(|t| t.elapsed() >= FRESH);
        if !self.loading && !self.folders.is_empty() && (stale || self.projects.len() != self.folders.len()) {
            self.start_refresh();
        }
    }

    fn on_close(&mut self, _ctx: &mut Ctx) {
        self.over_list = false;
        self.hover = None;
    }

    fn draw(&mut self, p: &mut Painter, area: RectF, hits: &mut Vec<HitRegion>) {
        self.draw_header(p, area, hits);
        let list = RectF { y: area.y + HEADER_H + 2.0, h: (area.h - HEADER_H - 2.0).max(0.0), ..area };
        self.list = list;
        self.draw_list(p, list, hits);
    }

    fn on_action(&mut self, a: &Action, ctx: &mut Ctx) -> bool {
        let Action::Run(a) = a else { return false };
        match a {
            RunAction::Refresh => self.start_refresh(),
            RunAction::Launch(pi, ci) => {
                let Some(project) = self.projects.get(*pi) else { return true };
                let Some(config) = project.configs.get(*ci) else { return true };
                if self.state_of(&project.path, &config.name).is_some_and(LaunchState::is_active) {
                    return true;
                }
                let (path, name) = (project.path.clone(), config.name.clone());
                // Programs all start through OpenIDEA, so its own run list
                // follows them too (Java's classpath and npm alike).
                take_at(&mut self.notes, &path, &name);
                put_at(&mut self.launched, &path, &name, LaunchState::Starting);
                launch(ctx.tx.clone(), path, name);
            }
            RunAction::Stop(pi, ci) | RunAction::Restart(pi, ci) => {
                let Some(project) = self.projects.get(*pi) else { return true };
                let Some(config) = project.configs.get(*ci) else { return true };
                let (path, name) = (project.path.clone(), config.name.clone());
                let Some(LaunchState::Running { run_id }) = self.state_of(&path, &name).cloned() else { return true };
                let pids = self.pids_of(&path, &name);
                if run_id.is_none() && pids.is_empty() {
                    return true;
                }
                let restart = matches!(a, RunAction::Restart(..));
                // Remember a Java run's classpath jar before it stops, so its
                // restart can run here.
                if restart && get_at(&self.classpath_jars, &path, &name).is_none()
                    && let Some(jar) = classpath_jar(&pids)
                {
                    put_at(&mut self.classpath_jars, &path, &name, jar);
                }
                take_at(&mut self.notes, &path, &name);
                put_at(&mut self.launched, &path, &name, LaunchState::Stopping { run_id, restart });
                match run_id {
                    Some(run_id) => stop(ctx.tx.clone(), path, name, run_id),
                    // Found running or started here, no run id: end its processes.
                    None => stop_local(ctx.tx.clone(), path, name, pids),
                }
            }
            RunAction::Favorite(pi, ci) => {
                let Some(project) = self.projects.get(*pi) else { return true };
                let Some(config) = project.configs.get(*ci) else { return true };
                let (path, name) = (project.path.clone(), config.name.clone());
                self.toggle_favorite(&path, &name);
            }
            RunAction::Pin => self.toggle_pin(),
        }
        true
    }

    fn on_event(&mut self, e: &AppEvent, ctx: &mut Ctx) -> bool {
        match e {
            AppEvent::ConfigChanged => {
                let folders = ctx.cfg.run.folders.clone();
                let favorites = ctx.cfg.run.favorites.clone();
                let folders_changed = self.sync(&folders);
                let favorites_changed = self.sync_favorites(&favorites);
                let pinned_changed = self.pinned != ctx.cfg.run.pinned;
                if pinned_changed {
                    self.pinned = ctx.cfg.run.pinned;
                }
                if folders_changed {
                    self.start_refresh();
                }
                folders_changed || favorites_changed || pinned_changed
            }
            AppEvent::Launcher(news) => self.handle_news(news),
            _ => false,
        }
    }

    /// Pinned: the island stays open on this tab while the pointer is elsewhere.
    fn holds_open(&self) -> bool {
        self.pinned
    }

    /// While programs are starting, running or stopping, the closed island
    /// shows each of them in turn as a capsule, like it does a playing song.
    /// A running one offers Restart and Stop while the pointer rests on it.
    fn capsules(&self) -> Vec<Capsule> {
        let active = active_programs(&self.projects, &self.launched);
        let mut out = Vec::with_capacity(active.len());
        for &(pi, ci) in &active {
            let Some(project) = self.projects.get(pi) else { continue };
            let Some(config) = project.configs.get(ci) else { continue };
            let Some(state) = self.state_of(&project.path, &config.name) else { continue };
            let (busy, detail) = match state {
                LaunchState::Starting => (true, tr("Starting…")),
                LaunchState::Running { .. } => (false, tr("Running")),
                LaunchState::Stopping { restart: true, .. } => (true, tr("Restarting…")),
                LaunchState::Stopping { .. } => (true, tr("Stopping…")),
                _ => continue,
            };
            let can_stop = self.can_stop(&project.path, &config.name, Some(state));
            out.push(Capsule {
                glyph: if busy { GLYPH_SYNC } else { GLYPH_RUNNING },
                busy,
                title: config.name.clone(),
                detail: detail.to_string(),
                others: active.len() - 1,
                restart: can_stop.then(|| Action::Run(RunAction::Restart(pi, ci))),
                stop: can_stop.then(|| Action::Run(RunAction::Stop(pi, ci))),
            });
        }
        out
    }

    fn on_hover(&mut self, x: f32, y: f32) {
        self.hover = Some((x, y));
        self.over_list = self.list.contains(x, y);
    }

    fn on_wheel(&mut self, delta: i32) -> bool {
        if !self.over_list {
            return false;
        }
        self.scroll -= delta as f32 / 120.0 * WHEEL_STEP;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(name: &str, command: &str, description: &str) -> RunConfig {
        RunConfig { name: name.into(), command: command.into(), description: description.into(), working_directory: None }
    }

    fn sample() -> RunPanel {
        let (tx, _rx) = EventSender::new(Default::default());
        let mut panel = RunPanel::new(tx);
        panel.folders = vec![r"E:\供应商\code".into()];
        panel.projects = vec![
            ProjectRuns {
                path: r"E:\供应商\code".into(),
                configs: vec![
                    config("frontcode: pnpm run dev", "pnpm run dev", "npm"),
                    config("FfzhApplication", "java -cp '${classpath}' com.ffzh.FfzhApplication", "spring-boot"),
                    config("service: mvn spring-boot:run", "mvnw.cmd spring-boot:run", "maven"),
                    config("frontcode: pnpm run lint", "pnpm run lint", "npm"),
                    config("MonitorAdminApplication", "java -cp '${classpath}' com.ffzh.monitor.admin.MonitorAdminApplication", "spring-boot"),
                ],
                error: None,
                running: Vec::new(),
            },
            ProjectRuns { path: r"E:\临时\wyspa".into(), configs: Vec::new(), error: Some("this folder isn't open in OpenIDEA".into()), running: Vec::new() },
        ];
        let path = r"E:\供应商\code";
        put_at(&mut panel.launched, path, "frontcode: pnpm run dev", LaunchState::Running { run_id: Some(15) });
        put_at(&mut panel.launched, path, "service: mvn spring-boot:run", LaunchState::Starting);
        put_at(&mut panel.launched, path, "FfzhApplication", LaunchState::Finished);
        put_at(&mut panel.launched, path, "frontcode: pnpm run lint", LaunchState::Failed("OpenIDEA refused.".into()));
        panel.favorites = vec![
            RunFavorite { path: path.into(), name: "FfzhApplication".into() },
            RunFavorite { path: path.into(), name: "MonitorAdminApplication".into() },
        ];
        panel.pinned = true;
        panel
    }

    #[test]
    fn active_programs_are_gathered_in_order_and_left_out_of_their_folders() {
        let panel = sample();
        let active = active_programs(&panel.projects, &panel.launched);
        assert_eq!(active, vec![(0, 0), (0, 2)]);
        assert!(matches!(panel.state_of(r"E:\供应商\code", "frontcode: pnpm run dev"), Some(LaunchState::Running { run_id: Some(15) })));
        // Finished and failed programs stay in their folder.
        assert!(!LaunchState::Finished.is_active());
        assert!(!LaunchState::Failed("x".into()).is_active());
        assert!(LaunchState::Starting.is_active());
        assert!(LaunchState::Running { run_id: None }.is_active());
        assert!(LaunchState::Stopping { run_id: Some(1), restart: false }.is_active());
    }

    #[test]
    fn favorites_keep_their_order_and_leave_running_ones_to_the_group_above() {
        let mut panel = sample();
        assert!(panel.is_favorite(r"E:\供应商\code", "FfzhApplication"));
        assert!(!panel.is_favorite(r"E:\供应商\code", "frontcode: pnpm run dev"));
        assert_eq!(favorite_programs(&panel.projects, &panel.favorites, &panel.launched), vec![(0, 1), (0, 4)]);
        // The order they were starred in decides.
        panel.favorites.reverse();
        assert_eq!(favorite_programs(&panel.projects, &panel.favorites, &panel.launched), vec![(0, 4), (0, 1)]);
        // Favorites the lists no longer hold are skipped, not dropped.
        panel.favorites.push(RunFavorite { path: r"E:\gone".into(), name: "x".into() });
        panel.favorites.push(RunFavorite { path: r"E:\供应商\code".into(), name: "gone too".into() });
        assert_eq!(favorite_programs(&panel.projects, &panel.favorites, &panel.launched), vec![(0, 4), (0, 1)]);
        // A favorite that is running is in the running group only.
        put_at(&mut panel.launched, r"E:\供应商\code", "FfzhApplication", LaunchState::Running { run_id: Some(1) });
        assert_eq!(favorite_programs(&panel.projects, &panel.favorites, &panel.launched), vec![(0, 4)]);
        assert_eq!(panel.favorites.len(), 4);
    }

    #[test]
    fn starring_puts_a_program_last_and_starring_it_again_takes_it_out() {
        let one = RunFavorite { path: r"E:\a".into(), name: "one".into() };
        let two = RunFavorite { path: r"E:\a".into(), name: "two".into() };
        let other = RunFavorite { path: r"E:\b".into(), name: "one".into() };
        let mut list = toggled(&[], r"E:\a", "one");
        assert_eq!(list, [one.clone()]);
        assert!(toggled(&[], r"E:\a", "one").contains(&one));
        list = toggled(&list, r"E:\a", "two");
        list = toggled(&list, r"E:\b", "one");
        assert_eq!(list, [one.clone(), two.clone(), other.clone()]);
        // The same name in another folder is another program.
        list = toggled(&list, r"E:\a", "one");
        assert_eq!(list, [two.clone(), other.clone()]);
        list = toggled(&list, r"E:\b", "one");
        assert_eq!(list, [two]);
    }

    #[test]
    fn favorites_are_written_as_the_config_reads_them() {
        let favorites = vec![
            RunFavorite { path: r"E:\供应商\code".into(), name: "frontcode: pnpm run dev".into() },
            RunFavorite { path: r#"D:\a "b""#.into(), name: "x".into() },
        ];
        let text = "[run]\nfolders = [\"E:\\\\a\"]\n\n[island]\nshape = \"hanging\"\n";
        let new = crate::settings::edit::set_value(text, "run", "favorites", &favorites_toml(&favorites));
        let cfg = crate::config::parse(&new).unwrap();
        assert_eq!(cfg.run.favorites, favorites);
        assert_eq!(cfg.run.folders, ["E:\\a"]);
        let none = crate::settings::edit::set_value(&new, "run", "favorites", &favorites_toml(&[]));
        let cfg = crate::config::parse(&none).unwrap();
        assert!(cfg.run.favorites.is_empty());
        assert_eq!(cfg.run.folders, ["E:\\a"]);
    }

    #[test]
    fn notes_go_when_their_program_goes() {
        let mut map: ByProgram<String> = HashMap::new();
        put_at(&mut map, r"E:\a", "one", "why".into());
        assert_eq!(get_at(&map, r"E:\a", "one").map(String::as_str), Some("why"));
        assert_eq!(get_at(&map, r"E:\a", "two"), None);
        assert_eq!(get_at(&map, r"E:\b", "one"), None);
        take_at(&mut map, r"E:\a", "one");
        assert!(map.is_empty());
    }

    #[test]
    fn syncing_folders_forgets_the_old_list() {
        let mut panel = sample();
        assert!(panel.sync(&[r"E:\other".into()]));
        assert!(panel.projects.is_empty() && panel.launched.is_empty() && panel.notes.is_empty());
        assert!(!panel.sync(&[r"E:\other".into()]));
        assert!(!panel.sync(&[r"E:\other".into()]));
    }

    #[test]
    fn a_list_asked_for_before_the_folders_changed_does_not_hold_them_up() {
        let mut panel = sample();
        panel.loading = true;
        assert!(panel.sync(&[r"E:\other".into()]));
        // The answer for the old folders is let go, and the new folders can be asked for.
        let old = vec![ProjectRuns { path: r"E:\供应商\code".into(), configs: Vec::new(), error: None, running: Vec::new() }];
        assert!(!panel.handle_news(&News::Configs(old)));
        assert!(!panel.loading);
        let new = vec![ProjectRuns { path: r"E:\other".into(), configs: Vec::new(), error: None, running: Vec::new() }];
        panel.loading = true;
        assert!(panel.handle_news(&News::Configs(new)));
        assert!(!panel.loading);
        assert!(panel.last.is_some());
    }

    #[test]
    fn news_moves_a_program_from_starting_to_running_to_finished() {
        use crate::run::LaunchInfo;
        let mut panel = sample();
        let path = r"E:\供应商\code".to_string();
        let name = "frontcode: pnpm run dev".to_string();
        let info = |run_id: Option<i64>, exit_code: Option<i64>| LaunchInfo { run_id, pids: vec![1, 2], watched: true, exit_code };
        assert!(panel.handle_news(&News::Launched { path: path.clone(), name: name.clone(), result: Ok(info(Some(21), None)) }));
        assert_eq!(panel.state_of(&path, &name), Some(&LaunchState::Running { run_id: Some(21) }));
        assert!(panel.handle_news(&News::Launched { path: path.clone(), name: "x".into(), result: Err("no".into()) }));
        assert_eq!(panel.state_of(&path, "x"), Some(&LaunchState::Failed("no".into())));
        // One that ended before the answer came is finished straight away.
        assert!(panel.handle_news(&News::Launched { path: path.clone(), name: "quick".into(), result: Ok(info(None, Some(0))) }));
        assert_eq!(panel.state_of(&path, "quick"), Some(&LaunchState::Finished));
        // Stopping: still on its way out keeps the sync icon until it exits.
        put_at(&mut panel.launched, &path, &name, LaunchState::Stopping { run_id: Some(21), restart: false });
        assert!(panel.handle_news(&News::Stopped { path: path.clone(), name: name.clone(), result: Ok(true) }));
        assert_eq!(panel.state_of(&path, &name), Some(&LaunchState::Stopping { run_id: Some(21), restart: false }));
        // A stop that didn't go through: the program runs again and says why.
        assert!(panel.handle_news(&News::Stopped { path: path.clone(), name: name.clone(), result: Err("off".into()) }));
        assert_eq!(panel.state_of(&path, &name), Some(&LaunchState::Running { run_id: Some(21) }));
        assert_eq!(panel.note_of(&path, &name).map(String::as_str), Some("off"));
        // An end that names another run is not this one's.
        assert!(!panel.handle_news(&News::Exited { path: path.clone(), name: name.clone(), run_id: Some(20) }));
        assert_eq!(panel.state_of(&path, &name), Some(&LaunchState::Running { run_id: Some(21) }));
        // Its own end: finished, and the note is gone.
        assert!(panel.handle_news(&News::Exited { path: path.clone(), name: name.clone(), run_id: Some(21) }));
        assert_eq!(panel.state_of(&path, &name), Some(&LaunchState::Finished));
        assert!(panel.note_of(&path, &name).is_none());
        // A stop answered as done finishes a stopping program too.
        put_at(&mut panel.launched, &path, &name, LaunchState::Stopping { run_id: Some(22), restart: false });
        assert!(panel.handle_news(&News::Stopped { path: path.clone(), name: name.clone(), result: Ok(false) }));
        assert_eq!(panel.state_of(&path, &name), Some(&LaunchState::Finished));
        // A stop answered after the program had already ended is let go.
        assert!(!panel.handle_news(&News::Stopped { path: path.clone(), name: name.clone(), result: Ok(false) }));
        // News for a folder no longer followed is let go.
        assert!(!panel.handle_news(&News::Exited { path: r"E:\gone".into(), name: name.clone(), run_id: None }));
        assert!(!panel.handle_news(&News::Launched { path: r"E:\gone".into(), name: name.clone(), result: Ok(info(None, Some(0))) }));
        assert!(!panel.handle_news(&News::Stopped { path: r"E:\gone".into(), name, result: Ok(false) }));
        assert!(panel.state_of(r"E:\gone", "frontcode: pnpm run dev").is_none());
    }

    #[test]
    fn a_restart_stops_the_program_then_starts_it_again() {
        use crate::run::LaunchInfo;
        let (tx, _rx) = EventSender::new(Default::default());
        let mut panel = RunPanel::new(tx);
        // A folder OpenIDEA does not know, so the restart's launch goes nowhere.
        let (path, name) = (r"E:\no-such-project".to_string(), "no such program".to_string());
        panel.folders = vec![path.clone()];
        panel.projects = vec![ProjectRuns { path: path.clone(), configs: vec![config("no such program", "true", "")], error: None, running: Vec::new() }];
        let info = |run_id: Option<i64>| LaunchInfo { run_id, pids: vec![1, 2], watched: true, exit_code: None };
        assert!(panel.handle_news(&News::Launched { path: path.clone(), name: name.clone(), result: Ok(info(Some(40))) }));
        put_at(&mut panel.launched, &path, &name, LaunchState::Stopping { run_id: Some(40), restart: true });
        assert!(LaunchState::Stopping { run_id: Some(40), restart: true }.is_active());
        // The stop answered as done: the program is starting again straight away.
        assert!(panel.handle_news(&News::Stopped { path: path.clone(), name: name.clone(), result: Ok(false) }));
        assert_eq!(panel.state_of(&path, &name), Some(&LaunchState::Starting));
        // The old run's end, seen after the new start began, is let go.
        assert!(!panel.handle_news(&News::Exited { path: path.clone(), name: name.clone(), run_id: Some(40) }));
        assert_eq!(panel.state_of(&path, &name), Some(&LaunchState::Starting));
        // The new launch takes over; the old run's end is still not its own.
        assert!(panel.handle_news(&News::Launched { path: path.clone(), name: name.clone(), result: Ok(info(Some(41))) }));
        assert_eq!(panel.state_of(&path, &name), Some(&LaunchState::Running { run_id: Some(41) }));
        assert!(!panel.handle_news(&News::Exited { path: path.clone(), name: name.clone(), run_id: Some(40) }));
        assert_eq!(panel.state_of(&path, &name), Some(&LaunchState::Running { run_id: Some(41) }));
        // A slow stop answer arriving now is overtaken and ignored.
        assert!(!panel.handle_news(&News::Stopped { path: path.clone(), name: name.clone(), result: Ok(false) }));
        assert_eq!(panel.state_of(&path, &name), Some(&LaunchState::Running { run_id: Some(41) }));
        // The old run ending first (before the stop answer) starts it again.
        put_at(&mut panel.launched, &path, &name, LaunchState::Stopping { run_id: Some(41), restart: true });
        assert!(panel.handle_news(&News::Exited { path: path.clone(), name: name.clone(), run_id: Some(41) }));
        assert_eq!(panel.state_of(&path, &name), Some(&LaunchState::Starting));
        // A stop that says it is still stopping waits for the end.
        put_at(&mut panel.launched, &path, &name, LaunchState::Stopping { run_id: Some(42), restart: true });
        assert!(panel.handle_news(&News::Stopped { path: path.clone(), name: name.clone(), result: Ok(true) }));
        assert_eq!(panel.state_of(&path, &name), Some(&LaunchState::Stopping { run_id: Some(42), restart: true }));
        // A restart whose stop fails goes back to running, with the reason.
        assert!(panel.handle_news(&News::Stopped { path: path.clone(), name: name.clone(), result: Err("off".into()) }));
        assert_eq!(panel.state_of(&path, &name), Some(&LaunchState::Running { run_id: Some(42) }));
        assert_eq!(panel.note_of(&path, &name).map(String::as_str), Some("off"));
    }

    #[test]
    fn the_pin_is_kept_in_the_config() {
        assert!(crate::config::parse("[run]\npinned = true\n").unwrap().run.pinned);
        assert!(!crate::config::parse("").unwrap().run.pinned);
        let new = crate::settings::edit::set_value("[run]\nfolders = [\"E:\\\\a\"]\n", "run", "pinned", "true");
        let cfg = crate::config::parse(&new).unwrap();
        assert!(cfg.run.pinned);
        assert_eq!(cfg.run.folders, ["E:\\a"]);
        let old = crate::settings::edit::set_value(&new, "run", "pinned", "false");
        assert!(!crate::config::parse(&old).unwrap().run.pinned);
    }

    #[test]
    fn a_pinned_panel_holds_the_island_open() {
        let mut panel = sample();
        assert!(panel.pinned);
        assert!(panel.holds_open());
        panel.pinned = false;
        assert!(!panel.holds_open());
        // Pinning holds the island open with nothing running just the same.
        put_at(&mut panel.launched, r"E:\供应商\code", "frontcode: pnpm run dev", LaunchState::Finished);
        put_at(&mut panel.launched, r"E:\供应商\code", "service: mvn spring-boot:run", LaunchState::Finished);
        assert!(active_programs(&panel.projects, &panel.launched).is_empty());
        assert!(!panel.holds_open());
        panel.pinned = true;
        assert!(panel.holds_open());
    }

    #[test]
    fn a_running_program_shows_itself_as_the_closed_capsule() {
        let mut panel = sample();
        let caps = panel.capsules();
        assert_eq!(caps.len(), 2, "the running one and the starting one, in order");
        let cap = &caps[0];
        assert_eq!(cap.title, "frontcode: pnpm run dev");
        assert!(!cap.busy);
        assert_eq!(cap.detail, "Running");
        assert_eq!(cap.others, 1, "the starting service counts too");
        assert_eq!(cap.restart, Some(Action::Run(RunAction::Restart(0, 0))));
        assert_eq!(cap.stop, Some(Action::Run(RunAction::Stop(0, 0))));
        // Starting is busy, in the accent colour, and has no buttons yet.
        assert!(caps[1].busy);
        assert_eq!(caps[1].title, "service: mvn spring-boot:run");
        assert_eq!(caps[1].detail, "Starting…");
        assert_eq!((caps[1].restart.clone(), caps[1].stop.clone()), (None, None));
        // The running one ends: only the starting one is left, with no "others".
        put_at(&mut panel.launched, r"E:\供应商\code", "frontcode: pnpm run dev", LaunchState::Finished);
        let caps = panel.capsules();
        assert_eq!(caps.len(), 1);
        assert_eq!(caps[0].title, "service: mvn spring-boot:run");
        assert_eq!(caps[0].others, 0);
        // If that launch fails too, there is no capsule at all.
        put_at(&mut panel.launched, r"E:\供应商\code", "service: mvn spring-boot:run", LaunchState::Failed("off".into()));
        assert!(panel.capsules().is_empty());
    }

    #[test]
    fn a_refresh_takes_in_programs_openidea_already_runs() {
        let (tx, _rx) = EventSender::new(Default::default());
        let mut panel = RunPanel::new(tx);
        let path = r"E:\供应商\code".to_string();
        panel.folders = vec![path.clone()];
        let configs = vec![config("frontcode: pnpm run dev", "pnpm run dev", "npm"), config("FfzhApplication", "java -cp '${classpath}' com.ffzh.FfzhApplication", "spring-boot")];
        let mut list = vec![ProjectRuns { path: path.clone(), configs, error: None, running: Vec::new() }];
        list[0].running = vec![crate::run::FoundRun { name: "FfzhApplication".into(), pids: vec![999_999] }];
        assert!(panel.handle_news(&News::Configs(list)));
        // The program nobody here started shows as running, and can be stopped or restarted.
        assert_eq!(panel.state_of(&path, "FfzhApplication"), Some(&LaunchState::Running { run_id: None }));
        assert!(panel.can_stop(&path, "FfzhApplication", panel.state_of(&path, "FfzhApplication")));
        let caps = panel.capsules();
        assert_eq!(caps.len(), 1);
        assert_eq!(caps[0].title, "FfzhApplication");
        assert!(caps[0].restart.is_some() && caps[0].stop.is_some(), "found runs get the buttons too");
        // Its processes are kept up to date by a later refresh.
        let mut again = panel.projects.clone();
        again[0].running = vec![crate::run::FoundRun { name: "FfzhApplication".into(), pids: vec![999_998, 999_999] }];
        assert!(panel.handle_news(&News::Configs(again)));
        assert_eq!(get_at(&panel.found_pids, &path, "FfzhApplication"), Some(&vec![999_998, 999_999]));
        // No longer found running: it has ended and is forgotten.
        let mut gone = panel.projects.clone();
        gone[0].running.clear();
        assert!(panel.handle_news(&News::Configs(gone)));
        assert_eq!(panel.state_of(&path, "FfzhApplication"), Some(&LaunchState::Finished));
        assert!(!panel.can_stop(&path, "FfzhApplication", panel.state_of(&path, "FfzhApplication")));
        assert!(panel.capsules().is_empty());
        // A run this island started itself keeps its run id, not taken for a found one.
        put_at(&mut panel.launched, &path, "frontcode: pnpm run dev", LaunchState::Running { run_id: Some(15) });
        let mut with_found = panel.projects.clone();
        with_found[0].running = vec![crate::run::FoundRun { name: "frontcode: pnpm run dev".into(), pids: vec![999_997] }];
        assert!(panel.handle_news(&News::Configs(with_found)));
        assert_eq!(panel.state_of(&path, "frontcode: pnpm run dev"), Some(&LaunchState::Running { run_id: Some(15) }));
    }

    #[test]
    fn a_result_for_other_folders_is_let_go() {
        let now = vec![r"E:\another".to_string()];
        let stale = vec![ProjectRuns { path: r"E:\供应商\code".into(), configs: Vec::new(), error: None, running: Vec::new() }];
        assert!(!answers_folders(&now, &stale));
        let same = vec![ProjectRuns { path: r"E:\another".into(), configs: Vec::new(), error: None, running: Vec::new() }];
        assert!(answers_folders(&now, &same));
        assert!(!answers_folders(&[], &same));
    }

    #[test]
    #[ignore = "pictures to look at"]
    fn look_run_panel() {
        let panel_ref = sample();
        // The panel is drawn on its own, with the real tab row above it.
        crate::ui::painter::shot::tab_as("tab-run", PanelId::Run, |p, area, hits| {
            let mut panel = RunPanel {
                tx: panel_ref.tx.clone(),
                folders: panel_ref.folders.clone(),
                projects: panel_ref.projects.clone(),
                loading: false,
                last: None,
                launched: panel_ref.launched.clone(),
                notes: panel_ref.notes.clone(),
                favorites: panel_ref.favorites.clone(),
                found_pids: panel_ref.found_pids.clone(),
                local_pids: panel_ref.local_pids.clone(),
                classpath_jars: panel_ref.classpath_jars.clone(),
                pinned: panel_ref.pinned,
                scroll: 0.0,
                list: RectF::default(),
                over_list: false,
                hover: None,
            };
            panel.draw(p, area, hits);
        });
    }
}
