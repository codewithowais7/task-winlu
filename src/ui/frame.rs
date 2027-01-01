//! What stands around every page: the pages on the left, and above the page what can be done there.

use super::icons::{self, Icon};
use super::theme::{BODY, EDGE, INSET, Palette, ROUND, strong};
use super::{Dialog, Page, State, export, format as f, inspector, lists, motion, performance, procs, theme, widgets};
use eframe::egui::{self, Align, Align2, CornerRadius, FontId, Layout, Margin, Mesh, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

pub const PAGES: [(Page, &str, Icon); 7] = [
    (Page::Processes, "Processes", Icon::Processes),
    (Page::Performance, "Performance", Icon::Performance),
    (Page::Startup, "Startup apps", Icon::Startup),
    (Page::Services, "Services", Icon::Services),
    (Page::Users, "Users", Icon::Users),
    (Page::Details, "Details", Icon::Details),
    (Page::Settings, "Settings", Icon::Settings),
];

const OPEN: f32 = 204.0;
const CLOSED: f32 = 48.0;
/// Below this width of the window, the names of the pages make room for the page itself.
const NARROW: f32 = 860.0;
const BAR: f32 = 48.0;

/// The ground that everything stands on, or the part of it in `cut`.
pub fn ground(painter: &egui::Painter, p: &Palette, cut: Rect) {
    let all = painter.ctx().content_rect();
    let mut m = Mesh::default();
    for (at, color) in [(all.left_top(), p.bg), (all.right_top(), p.bg), (all.left_bottom(), p.foot), (all.right_bottom(), p.foot)] {
        m.colored_vertex(at, color);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 2, 3);
    painter.with_clip_rect(cut).add(Shape::mesh(m));
}

/// Whether the names of the pages are shown. A narrow window has its own answer, which is not kept.
fn is_open(st: &State, narrow: bool) -> bool {
    if narrow { st.peek } else { st.cfg.names }
}

/// Goes to the search field, wherever it is.
fn search_now(st: &mut State, narrow: bool) {
    if narrow { st.peek = true } else { st.cfg.names = true }
    st.focus_search = true;
}

pub fn pages(ui: &mut Ui, p: &Palette, st: &mut State) {
    // The properties of a process need room as well.
    let need = NARROW + if st.inspector.is_open() { inspector::WIDTH } else { 0.0 };
    let narrow = ui.ctx().content_rect().width() < need;
    if std::mem::take(&mut st.want_search) {
        search_now(st, narrow);
    }
    let open = is_open(st, narrow);
    let t = motion::blend(ui.ctx(), egui::Id::unique("pages open"), open);
    let width = egui::lerp(CLOSED..=OPEN, t).round();
    let above = narrow && (open || t > 0.0);
    let taken = if narrow { CLOSED } else { width };
    let panel = egui::Panel::left("pages").resizable(false).show_separator_line(false).exact_size(taken).frame(egui::Frame::NONE);
    let r = panel.show(ui, |ui| {
        if !above {
            column(ui, p, st, ui.max_rect(), narrow, t);
        }
    });
    if !above {
        return;
    }
    // Without room beside the page, the names open above it until the user is done with them.
    let rect = Rect::from_min_size(r.response.rect.min, vec2(width, r.response.rect.height()));
    egui::Area::new(egui::Id::unique("pages above")).order(egui::Order::Middle).fixed_pos(rect.min).constrain(false).show(ui.ctx(), |ui| {
        ui.set_clip_rect(ui.ctx().content_rect());
        ui.painter().add(p.shadow(10).as_shape(rect, 0.0));
        ground(ui.painter(), p, rect);
        ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, p.border));
        ui.set_clip_rect(rect);
        // Nothing below it may react to the pointer.
        ui.allocate_rect(rect, Sense::click_and_drag());
        column(ui, p, st, rect, narrow, t);
    });
    if ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !rect.contains(at))) {
        st.peek = false;
    }
}

/// What stands on the left, within `rect`.
fn column(ui: &mut Ui, p: &Palette, st: &mut State, rect: Rect, narrow: bool, t: f32) {
    let open = is_open(st, narrow);
    let room = rect.shrink2(vec2(4.0, 0.0));
    let line = |y: f32| Rect::from_min_size(pos2(room.left(), y), vec2(room.width(), 36.0));

    let menu = Rect::from_min_size(line(room.top() + 6.0).min, vec2(40.0, 36.0));
    if widgets::icon_at(ui, p, menu, Icon::Menu, if open { "Hide the names" } else { "Show the names" }).clicked() {
        if narrow { st.peek = !open } else { st.cfg.names = !open }
    }
    let mut y = menu.bottom() + 4.0;
    if open {
        let field = Rect::from_min_max(pos2(menu.right() + 4.0, menu.top() + 3.0), pos2(room.right(), menu.bottom() - 3.0));
        // While the names are still coming, there is no room for it.
        if field.width() > 60.0 {
            search(ui, p, st, field);
        }
    } else {
        let at = Rect::from_min_size(pos2(room.left(), y), vec2(40.0, 36.0));
        if widgets::icon_at(ui, p, at, Icon::Search, "Search (Ctrl+F)").clicked() {
            search_now(st, narrow);
        }
        // The lists are shorter than they could be, and the reason is out of sight.
        if !st.query.is_empty() {
            ui.painter().circle_filled(at.center() + vec2(8.0, -8.0), 3.5, p.accent);
        }
        y = at.bottom() + 4.0;
    }

    // The settings stand apart, at the foot.
    let foot = room.bottom() - 42.0;
    let place = |(i, x): (usize, &(Page, &str, Icon))| {
        let next = y + 40.0 * i as f32;
        line(if x.0 == Page::Settings { foot.max(next) } else { next })
    };
    let places: Vec<Rect> = PAGES.iter().enumerate().map(place).collect();
    for (i, (page, name, icon)) in PAGES.into_iter().enumerate() {
        if entry(ui, p, places[i], icon, name, st.page == page, t) {
            st.page = page;
            st.peek = false;
        }
    }
    // The mark travels to the page that is open.
    let on = PAGES.iter().position(|x| x.0 == st.page).unwrap_or(0);
    let goal = places[on].center().y;
    let [top, bottom] = motion::glide(ui.ctx(), egui::Id::unique("page mark"), on, [goal - 8.0, goal + 8.0]);
    ui.painter().rect_filled(Rect::from_min_max(pos2(room.left(), top), pos2(room.left() + 3.0, bottom)), 1.5, p.accent);
}

/// One page on the left. `names` is how far the names have come into view.
fn entry(ui: &mut Ui, p: &Palette, rect: Rect, icon: Icon, name: &str, on: bool, names: f32) -> bool {
    let r = ui.interact(rect, egui::Id::unique(("page", name)), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, name));
    let (hot, down) = widgets::touch(ui, &r);
    let lit = motion::blend(ui.ctx(), r.id.with("lit"), on);
    let fill = p.raised.gamma_multiply((hot * 0.8).max(lit));
    ui.painter().rect_filled(rect, ROUND, fill);
    let color = p.text.gamma_multiply(1.0 - 0.25 * down);
    icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(18.0, 18.0)), icon, color);
    if names > 0.0 {
        // Uncovered from the left, instead of cut short on the way.
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.text(pos2(rect.left() + 44.0, rect.center().y), Align2::LEFT_CENTER, name, FontId::proportional(BODY), color.gamma_multiply(names));
    }
    widgets::focus_ring(ui, p, &r, rect, ROUND);
    // Where the name is in view there is nothing to explain.
    if names > 0.0 { r } else { r.on_hover_text(name) }.clicked()
}

fn search(ui: &mut Ui, p: &Palette, st: &mut State, rect: Rect) {
    let id = egui::Id::unique("search");
    let focus = motion::blend(ui.ctx(), id.with("line"), ui.memory(|m| m.has_focus(id)));
    ui.painter().rect_filled(rect, ROUND, p.raised);
    let inside = rect.shrink2(vec2(8.0, 0.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(inside).layout(Layout::left_to_right(Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (at, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        icons::paint(ui.painter(), at, Icon::Search, p.muted);
        let clear = if st.query.is_empty() { 0.0 } else { 26.0 };
        let edit = egui::TextEdit::singleline(&mut st.query)
            .id(id)
            .hint_text("Search")
            .frame(egui::Frame::NONE)
            .align(Align2::LEFT_CENTER)
            .min_size(vec2(0.0, rect.height()))
            .desired_width(ui.available_width() - clear);
        let r = ui.add(edit).on_hover_text("Name, user, PID or command line (Ctrl+F)\nAlso cpu>5, mem>500 (MB), gpu>5, priority>8, user:name, status:suspended");
        if std::mem::take(&mut st.focus_search) {
            r.request_focus();
        }
        // These two pages have nothing to search in.
        if r.changed() && matches!(st.page, Page::Performance | Page::Settings) {
            st.page = Page::Processes;
        }
        if !st.query.is_empty() {
            let at = Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), vec2(22.0, 22.0));
            if widgets::icon_at(ui, p, at, Icon::Close, "Clear").clicked() {
                st.query.clear();
            }
        }
    });
    // Only the foot of the field lights up while someone writes in it.
    let painter = ui.painter().with_clip_rect(rect.with_min_y(rect.bottom() - 2.0));
    painter.rect_stroke(rect, ROUND, Stroke::new(2.0, p.accent.gamma_multiply(focus)), StrokeKind::Inside);
}

/// The sheet that a page lies on. Its one free corner is round.
pub fn sheet(ui: &Ui, p: &Palette) {
    let round = CornerRadius { nw: 8, ..CornerRadius::ZERO };
    let rect = Rect::from_min_max(ui.max_rect().min, ui.ctx().content_rect().max + vec2(4.0, 4.0));
    ui.painter().rect(rect, round, p.panel, Stroke::new(1.0, p.border), StrokeKind::Inside);
}

/// The line above a page: its name, what of it is shown, and on the right what can be done.
pub fn bar(ui: &mut Ui, p: &Palette, st: &mut State) {
    let frame = egui::Frame::new().inner_margin(Margin { left: EDGE as i8, right: INSET as i8, top: 0, bottom: 0 });
    let r = egui::Panel::top("bar").resizable(false).show_separator_line(false).exact_size(BAR).frame(frame).show(ui, |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let name = PAGES.iter().find(|x| x.0 == st.page).map_or("", |x| x.1);
            ui.label(RichText::new(name).font(strong(14.5)).color(p.text));
            let table = procs::table_index(st.page);
            let count = match st.page {
                Page::Startup => lists::startup_count(st),
                _ => table.map(|_| f::count(st.snap.procs.len() as u64)),
            };
            if let Some(n) = count {
                ui.add_space(INSET);
                ui.label(RichText::new(n).font(FontId::proportional(BODY)).color(p.muted));
            }
            ui.add_space(EDGE);
            match st.page {
                Page::Processes => procs::views(ui, p, st),
                Page::Users => procs::sessions(ui, p, st),
                Page::Services => lists::service_filter(ui, p, st),
                _ => {}
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                more(ui, p, st);
                let (icon, tip) = if st.paused { (Icon::Play, "Go on (Space)") } else { (Icon::Pause, "Pause (Space)") };
                if widgets::icon_button(ui, p, icon, tip).clicked() {
                    st.paused = !st.paused;
                }
                if st.paused {
                    paused(ui, p);
                }
                if table.is_some() || st.page == Page::Services {
                    ui.add_space(6.0);
                    let (at, _) = ui.allocate_exact_size(vec2(1.0, 20.0), Sense::hover());
                    ui.painter().rect_filled(at, 0.0, p.border);
                    ui.add_space(6.0);
                }
                match table {
                    Some(t) => procs::actions(ui, p, st, t),
                    None if st.page == Page::Services => lists::service_actions(ui, p, st),
                    None => {}
                }
            });
        });
    });
    let rect = r.response.rect;
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.border));
}

/// Says that the numbers stand still.
fn paused(ui: &mut Ui, p: &Palette) {
    let font = strong(12.0);
    let width = widgets::text_width(ui, "Paused", font.clone()) + 18.0;
    ui.add_space(4.0);
    let (rect, r) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
    ui.painter().rect_filled(rect, 11.0, p.accent);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, "Paused", font, p.on_accent);
    r.on_hover_text("The view is frozen. History is still being recorded.");
}

/// What is needed now and then.
fn more(ui: &mut Ui, p: &Palette, st: &mut State) {
    let r = widgets::icon_button(ui, p, Icon::More, "More");
    egui::Popup::menu(&r).align(egui::RectAlign::BOTTOM_END).gap(4.0).style(theme::menu).show(|ui| {
        ui.set_min_width(180.0);
        let title = |ui: &mut Ui, text: &str| {
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.label(RichText::new(text).small().color(p.muted));
            });
        };
        title(ui, "Update speed");
        for ms in [500, 1000, 2000] {
            if ui.selectable_label(st.cfg.interval_ms == ms, format!("Every {} s", ms as f32 / 1000.0)).clicked() {
                st.cfg.interval_ms = ms;
                st.engine.set_interval(ms);
            }
        }
        if let Some(t) = procs::table_index(st.page) {
            ui.separator();
            ui.menu_button("Sort by", |ui| procs::sort_menu(ui, st, t));
            if st.page == Page::Details && ui.button("Choose columns\u{2026}").clicked() {
                st.dialog = Some(Dialog::Columns);
            }
        }
        if matches!(st.page, Page::Details | Page::Performance) {
            ui.separator();
            title(ui, "What this page shows");
            for (label, csv) in [("Save as CSV", true), ("Save as JSON", false)] {
                if ui.button(label).clicked() {
                    if st.page == Page::Performance {
                        performance::save(st, csv);
                    } else {
                        let saved = export::processes(&st.snap, csv);
                        export::report(st, saved);
                    }
                }
            }
        }
    });
}
