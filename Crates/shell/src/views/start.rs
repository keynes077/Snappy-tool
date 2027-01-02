//! Start and search are one panel: typing turns the first into the second.
use crate::state::*;
use crate::ui::*;
use smooth_core::config::{Config, IconSize};
use smooth_core::clutter;
use smooth_core::i18n::tr;
use smooth_core::{rect, Rect};

const PAD: f32 = 18.0;
const COLS: usize = 6;
const COL_W: f32 = 96.0;
const HEAD: f32 = 36.0;
/// The tallest the panel gets; the rest scrolls.
const MAX_H: f32 = 620.0;
const LETTER: f32 = 30.0;

/// The picture, and the whole tile with two lines of name under it.
fn icon_px(st: &State) -> f32 {
    match st.cfg.bar.start_icons {
        IconSize::Small => 24.0,
        IconSize::Medium => 32.0,
        IconSize::Large => 44.0,
    }
}
fn tile_h(st: &State) -> f32 {
    icon_px(st) + 56.0
}

/// The heading an app goes under.
fn letter(name: &str) -> char {
    name.chars().next().filter(|c| c.is_alphabetic()).map_or('#', |c| c.to_uppercase().next().unwrap_or(c))
}
/// All apps by name, in groups of the same first letter.
fn groups(st: &State) -> Vec<(char, Vec<&smooth_platform::apps::App>)> {
    let mut apps: Vec<_> = listed(st).iter().filter(|a| !clutter::is(&a.name, &a.target)).collect();
    apps.sort_by_cached_key(|a| (letter(&a.name), a.name.to_lowercase()));
    // A game can be listed twice: by its shortcut and by Steam.
    apps.dedup_by_key(|a| a.name.to_lowercase());
    let mut out: Vec<(char, Vec<_>)> = vec![];
    for a in apps {
        match out.last_mut() {
            Some((l, v)) if *l == letter(&a.name) => v.push(a),
            _ => out.push((letter(&a.name), vec![a])),
        }
    }
    out
}
/// How tall the part that scrolls is.
fn height(st: &State) -> f32 {
    let t = tile_h(st);
    let recent = if recent(st) > 0 { 34.0 + recent(st).div_ceil(2) as f32 * 48.0 } else { 0.0 };
    let all: f32 = groups(st).iter().map(|g| LETTER + g.1.len().div_ceil(COLS) as f32 * t).sum();
    HEAD + pinned(st).len().div_ceil(COLS).max(1) as f32 * t + recent + if all > 0.0 { HEAD + all } else { 0.0 }
}
pub const ROWS: usize = 7;
const ROW: f32 = 50.0;
/// The card next to the results: its picture, names and button, and a line for everything else that can be done.
const CARD: f32 = 198.0;
const LINE: f32 = 34.0;

/// What is pinned in Start: the user's choice, or else the taskbar's pins.
pub fn pinned(st: &State) -> Vec<String> {
    match &st.cfg.bar.start_pins {
        Some(p) => p.clone(),
        None => st.pins().to_vec(),
    }
}
/// The apps listed below the pins.
fn listed(st: &State) -> &[smooth_platform::apps::App] {
    if st.cfg.search.all_apps {
        &st.apps
    } else {
        &[]
    }
}
fn searching(st: &State) -> bool {
    !st.draft(Field::Search).trim().is_empty()
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    if searching(st) {
        let list = (st.results.len().min(ROWS) as f32 * ROW).max(CARD + 3.0 * LINE);
        // Enough for any of them, so that it stays as it is while going through the list.
        let list = st.results.iter().take(ROWS).map(|h| CARD + h.more.len() as f32 * LINE).fold(list, f32::max);
        return (800.0f32.min(ctx.w - 24.0), PAD + 48.0 + 12.0 + list + 12.0 + 20.0 + PAD);
    }
    let w = COLS as f32 * COL_W + 2.0 * PAD;
    (w.min(ctx.w - 24.0), (PAD + 48.0 + 12.0 + height(st) + 10.0 + 40.0 + PAD).min(MAX_H).min(ctx.h - 24.0))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    let top = a.cut_top(48.0);
    ui.field(top, Field::Search, tr("Search apps, files and the web"), Some(g::SEARCH), 15.0);
    a.cut_top(12.0);
    if searching(st) {
        return results(ui, a);
    }
    let mut foot = a.cut_bottom(40.0);
    a.cut_bottom(10.0);
    let list = height(st);
    ui.out.body = Some((a, list));

    let me = foot.cut_left(260.0);
    let pic = rect(me.x, me.cy() - 15.0, 30.0, 30.0);
    ui.p.fill(pic, 15.0, c.accent);
    let name = if st.user.is_empty() { &st.cfg.general.name } else { &st.user };
    let initial: String = name.chars().next().unwrap_or('S').to_uppercase().collect();
    ui.center(&initial, pic, 13.5, 600, c.on_accent);
    ui.text(name, rect(pic.right() + 10.0, me.y, me.w - 40.0, me.h), 13.0, 600, c.text);
    ui.spot(me.inset(-4.0, 1.0), tr("Account settings"), 16.0, Act::Url("ms-settings:yourinfo".into()));
    for (gl, l, act) in [
        // Behind a menu, so that no single click turns the computer off.
        (g::POWER, tr("Power"), Act::Open(What::Menu(Menu::Power))),
        (g::LOCK, tr("Lock"), Act::Session(Session::Lock)),
        (g::SETTINGS, tr("Windows settings"), Act::Url("ms-settings:".into())),
    ] {
        let b = foot.cut_right(40.0);
        ui.icon_button(b.center(36.0, 36.0), gl, l, act).tip = Some(l.into());
    }
}
fn recent(st: &State) -> usize {
    if st.cfg.search.recent {
        st.recent.len().min(6)
    } else {
        0
    }
}

/// A name too wide for one line breaks at a space.
fn two_lines<'a>(ui: &mut Ui, name: &'a str, w: f32) -> (&'a str, &'a str) {
    if ui.p.measure(name, 12.0, 400) <= w {
        return (name, "");
    }
    let mut cut = None;
    for (i, _) in name.match_indices(' ') {
        if ui.p.measure(&name[..i], 12.0, 400) <= w {
            cut = Some(i);
        }
    }
    cut.map_or((name, ""), |i| (&name[..i], &name[i + 1..]))
}

fn tile(ui: &mut Ui, r: Rect, id: &str) {
    let name = ui.st.app_name(id);
    let px = icon_px(ui.st);
    let q = r.inset(3.0, 3.0);
    ui.spot(q, &name, 10.0, Act::Launch(id.into())).alt = Act::Open(What::Menu(Menu::StartApp(id.into())));
    let key = ui.st.cfg.bar.icons.get(id).map_or(id, |s| s.as_str());
    ui.picture(&IconRef::App(key.into()), rect(q.cx() - px / 2.0, q.y + 9.0, px, px));
    let (first, second) = two_lines(ui, &name, q.w - 8.0);
    for (i, line) in [first, second].into_iter().enumerate() {
        ui.center(line, rect(q.x + 4.0, q.y + px + 14.0 + i as f32 * 16.0, q.w - 8.0, 16.0), 12.0, 400, ui.c.text);
    }
}

/// Rows of six, from the left, as Windows lays them.
fn grid(ui: &mut Ui, a: &mut Rect, ids: &[&str]) {
    let t = tile_h(ui.st);
    for row in ids.chunks(COLS) {
        for (id, r) in row.iter().zip(a.cut_top(t).columns(COLS, 0.0)) {
            tile(ui, r, id);
        }
    }
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    ui.text(tr("Pinned"), a.cut_top(HEAD).inset(12.0, 0.0), 14.0, 600, c.text);
    let pins = pinned(st);
    if pins.is_empty() {
        ui.text(tr("Right-click an app to pin it here"), a.cut_top(tile_h(st)).inset(12.0, 0.0), 13.0, 400, c.faint);
    }
    grid(ui, &mut a, &pins.iter().map(String::as_str).collect::<Vec<_>>());
    if recent(st) > 0 {
        ui.text(tr("Recent"), a.cut_top(34.0).inset(12.0, 0.0), 14.0, 600, c.text);
        for row in st.recent[..recent(st)].chunks(2) {
            for ((name, path), mut r) in row.iter().zip(a.cut_top(48.0).columns(2, 6.0)) {
                r = r.inset(2.0, 2.0);
                ui.spot(r, name, 12.0, Act::Url(path.clone())).alt = Act::Open(What::Menu(Menu::File(path.clone())));
                r.cut_left(8.0);
                ui.picture(&IconRef::File(path.clone()), r.cut_left(28.0).center(26.0, 26.0));
                r.cut_left(10.0);
                ui.text(name, r, 12.5, 400, c.text);
            }
        }
    }
    // The list takes a moment after the start.
    let all = groups(st);
    if all.is_empty() {
        return;
    }
    let mut head = a.cut_top(HEAD);
    // One button that goes round the three sizes.
    let (label, next) = match st.cfg.bar.start_icons {
        IconSize::Small => (tr("Icons: Small"), IconSize::Medium),
        IconSize::Medium => (tr("Icons: Medium"), IconSize::Large),
        IconSize::Large => (tr("Icons: Large"), IconSize::Small),
    };
    let change = Act::Set(std::rc::Rc::new(move |c: &mut Config| c.bar.start_icons = next));
    ui.button(head.cut_right(130.0).inset(0.0, 4.0), None, label, Kind::Quiet, change);
    ui.text(tr("All"), head.inset(12.0, 0.0), 14.0, 600, c.text);
    for (l, apps) in all {
        ui.text(&l.to_string(), a.cut_top(LETTER).inset(16.0, 0.0), 13.0, 600, c.dim);
        grid(ui, &mut a, &apps.iter().map(|x| x.id.as_str()).collect::<Vec<_>>());
    }
}

fn results(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let mut foot = a.cut_bottom(20.0);
    for (key, what) in [("Enter", tr("Open")), ("Ctrl + Enter", tr("As administrator")), ("↑ ↓", tr("Choose")), ("Esc", tr("Close"))] {
        let w = ui.p.measure(key, 11.0, 600) + 12.0;
        let k = foot.cut_left(w);
        ui.p.fill(k, 6.0, c.track);
        ui.center(key, k, 11.0, 600, c.dim);
        foot.cut_left(7.0);
        let w = ui.p.measure(what, 11.5, 400) + 18.0;
        ui.text(what, foot.cut_left(w), 11.5, 400, c.faint);
    }
    a.cut_bottom(12.0);
    let mut side = a.cut_right(a.w * 0.4);
    a.cut_right(14.0);
    if st.results.is_empty() {
        ui.empty(a, g::SEARCH, tr("Nothing found"), st.draft(Field::Search));
        return;
    }
    for (i, h) in st.results.iter().take(ROWS).enumerate() {
        let r = a.cut_top(ROW);
        let q = r.inset(0.0, 1.5);
        if i == st.selected {
            ui.out.ring = Some((q, 13.0));
        }
        let s = ui.spot(q, &format!("{}. {}", h.title, h.kind), 13.0, Act::Result(i));
        s.role = Role::Radio(i == st.selected);
        s.alt = match (&h.act, &h.icon) {
            (Act::Launch(id), _) => Act::Open(What::Menu(Menu::StartApp(id.clone()))),
            (_, IconRef::File(p)) => Act::Open(What::Menu(Menu::File(p.clone()))),
            _ => Act::None,
        };
        let mut r = q.inset(10.0, 0.0);
        ui.picture(&h.icon, r.cut_left(30.0).center(28.0, 28.0));
        r.cut_left(12.0);
        let w = ui.p.measure(h.kind, 11.5, 400) + 4.0;
        ui.right(h.kind, r.cut_right(w), 11.5, 400, c.faint);
        r.cut_right(8.0);
        if h.sub.is_empty() {
            ui.text(&h.title, r, 13.5, 600, c.text);
        } else {
            ui.text(&h.title, rect(r.x, r.y + 5.0, r.w, 20.0), 13.5, 600, c.text);
            ui.text(&h.sub, rect(r.x, r.y + 24.0, r.w, 17.0), 11.5, 400, c.dim);
        }
    }
    let Some(h) = st.results.get(st.selected) else { return };
    ui.card(side);
    side = side.inset(14.0, 16.0);
    let file = matches!(h.icon, IconRef::File(_));
    let pic = side.cut_top(if file { 76.0 } else { 62.0 });
    match &h.icon {
        IconRef::File(p) => ui.picture(&IconRef::File(format!("preview:{p}")), pic.center(110.0, 72.0)),
        i => ui.picture(i, pic.center(58.0, 58.0)),
    }
    side.cut_top(10.0);
    ui.center(&h.title, side.cut_top(24.0), 16.0, 600, c.text);
    ui.center(if h.sub.is_empty() { h.kind } else { &h.sub }, side.cut_top(20.0), 12.0, 400, c.dim);
    side.cut_top(12.0);
    ui.button(side.cut_top(36.0), None, tr("Open"), Kind::Primary, Act::Result(st.selected));
    for (gl, l, act) in &h.more {
        if side.h < LINE {
            break;
        }
        side.cut_top(2.0);
        let mut r = side.cut_top(32.0);
        let bad = *gl == g::DELETE;
        ui.spot(r, l, 10.0, act.clone());
        r.cut_left(10.0);
        ui.p.icon(*gl, r.cut_left(18.0), 14.0, if bad { c.bad } else { c.dim });
        r.cut_left(10.0);
        ui.text(l, r, 13.0, 400, if bad { c.bad } else { c.text });
    }
}
