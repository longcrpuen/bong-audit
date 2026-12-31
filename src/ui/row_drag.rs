//! Dragging a track row to a new position in its list, or carrying it into another list
//! (such as the queue). Off-screen rows are virtualized and not built every frame, so active
//! drag state lives here rather than in per-row widget memory, and drop gaps are computed from
//! pointer coordinates and fixed row stride.

use std::cell::Cell;

use bong::models::Track;
use egui::{
    Color32, CornerRadius, CursorIcon, FontId, Id, Pos2, Rangef, Rect, Sense, Stroke, StrokeKind, Ui,
    pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::widgets::{handoff_vertical_scroll_drag, paint_artwork_thumb_at};
use crate::ui::color::unorm_ink;
use crate::ui::m3e::layers::M3eLayer;

/// Distance from the list's top or bottom edge where auto-scrolling engages.
const SCROLL_EDGE: f32 = 56.0;
/// Maximum auto-scroll speed at or past the edge, in points per second.
const SCROLL_SPEED: f32 = 900.0;
/// Horizontal tolerance outside the list bounds where a within-list drop still counts.
const SIDE_MARGIN: f32 = 40.0;
/// Horizontal distance outside a queue panel's bounds where releasing removes the dragged track.
pub const REMOVE_OUTSIDE_MARGIN: f32 = 24.0;

/// Returns `true` when `pointer_x` is more than `REMOVE_OUTSIDE_MARGIN` beyond `panel_rect`.
pub fn is_outside_panel_bounds(pointer_x: f32, panel_rect: Rect) -> bool {
    pointer_x < panel_rect.left() - REMOVE_OUTSIDE_MARGIN
        || pointer_x > panel_rect.right() + REMOVE_OUTSIDE_MARGIN
}

/// Active row drag tracked across frames while rows may scroll off-screen.
pub struct RowDrag {
    list: Id,
    from: usize,
    track: Track,
    seen: u64,
}

/// Completed within-list reorder drop: `gap` is the target slot in the pre-move indexing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dropped {
    pub from: usize,
    pub gap: usize,
    pub track_id: u64,
}

/// Outcome of a queue drag gesture: either reordered inside the list or dragged outside to remove.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueDragOutcome {
    Reordered(Dropped),
    RemoveOutside { index: usize, track_id: u64 },
}

/// Geometry and bounds of a virtualized track list for drop-gap hit testing and line placement.
#[derive(Clone, Copy)]
pub struct Rows {
    pub top: f32,
    pub first: usize,
    pub lowest: usize,
    pub end: usize,
    pub row_stride: f32,
    pub item_spacing_y: f32,
    pub accent: Color32,
    /// Optional vertical gap inserted after row `.0` (e.g. under a pinned current-track header).
    pub spaced: Option<(usize, f32)>,
}

impl Rows {
    /// Returns the nearest drop gap index for pointer coordinate `y`, clamped to `lowest..=end`.
    pub fn gap_at(&self, y: f32) -> usize {
        if self.row_stride <= 0.0 {
            return self.lowest.min(self.end);
        }
        let adjusted_y = match self.spaced {
            Some((after, px)) => {
                let edge =
                    self.top + (after + 1).saturating_sub(self.first) as f32 * self.row_stride;
                if y > edge + px {
                    y - px
                } else {
                    y.min(edge)
                }
            }
            None => y,
        };
        self.first
            + gap_at_rel(
                adjusted_y,
                self.top,
                self.row_stride,
                self.lowest.saturating_sub(self.first),
                self.end.saturating_sub(self.first),
            )
    }

    /// Returns the screen Y coordinate where the horizontal indicator for gap `g` should be drawn.
    pub fn gap_y(&self, g: usize) -> f32 {
        let extra = self
            .spaced
            .filter(|&(after, _)| g > after)
            .map_or(0.0, |(_, px)| px);
        self.top + (g as isize - self.first as isize) as f32 * self.row_stride + extra
            - self.item_spacing_y * 0.5
    }
}

/// Returns `true` while a row drag is active.
pub fn is_dragging(drag: &Option<RowDrag>) -> bool {
    drag.is_some()
}

/// Cancels an active drag before a drop or a keyboard shortcut can handle the same input.
pub fn cancel_if_requested(ctx: &egui::Context, drag: &mut Option<RowDrag>) {
    if drag.is_some()
        && ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                || !i.focused
                || i.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::WindowFocused(false) | egui::Event::PointerGone
                    )
                })
        })
    {
        *drag = None;
        ctx.stop_dragging();
    }
}

thread_local! {
    /// Per-frame `(cumulative_pass_nr, is_finger)` cache so `grip_rect` avoids locking `ctx.data`
    /// on every visible row/card.
    static CACHED_FINGER: Cell<(u64, bool)> = const { Cell::new((u64::MAX, false)) };
}

fn finger_id() -> Id {
    Id::new("row-drag-finger")
}

/// Refreshes the per-frame cached touch/mouse pointer mode once per frame.
pub fn begin_frame(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    let is_finger = ctx.data(|d| d.get_temp::<bool>(finger_id())).unwrap_or(false);
    CACHED_FINGER.with(|c| c.set((pass, is_finger)));
}

fn finger(ui: &Ui) -> bool {
    let pass = ui.ctx().cumulative_pass_nr();
    CACHED_FINGER.with(|c| {
        let (cached_pass, val) = c.get();
        if cached_pass == pass {
            val
        } else {
            let fresh = ui.data(|d| d.get_temp::<bool>(finger_id())).unwrap_or(false);
            c.set((pass, fresh));
            fresh
        }
    })
}

/// Records from raw frame events whether the active pointer is touch (`true`) or mouse (`false`),
/// so row grips step aside before a touch swipe starts scrolling.
pub fn note_pointer(ctx: &egui::Context, events: &[egui::Event]) {
    use egui::Event;
    CACHED_FINGER.with(|c| c.set((u64::MAX, false)));
    let touched = events.iter().any(|e| matches!(e, Event::Touch { .. }));
    let pointed = events
        .iter()
        .any(|e| matches!(e, Event::PointerMoved(_) | Event::PointerButton { .. }));
    if touched || pointed {
        ctx.data_mut(|d| d.insert_temp(finger_id(), touched));
    }
}

/// Registers a drag handle underneath row `i` of `list` without stealing clicks or touch swipes.
/// Call immediately before rendering the row.
pub fn grip(
    ui: &mut Ui,
    drag: &mut Option<RowDrag>,
    list: Id,
    i: usize,
    track: &Track,
    row_h: f32,
) {
    let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width().max(1.0), row_h));
    grip_rect(ui, drag, list, i, track, rect);
}

/// Registers a drag handle over an exact `rect` (for grid tiles and shelf cards) without stealing
/// clicks or touch swipes. Call immediately before rendering the item and restore `ui.opacity()`
/// afterward.
pub fn grip_rect(
    ui: &mut Ui,
    drag: &mut Option<RowDrag>,
    list: Id,
    i: usize,
    track: &Track,
    rect: Rect,
) {
    let id = list.with(("grip", i));
    let is_finger = finger(ui);

    if is_finger && ui.ctx().is_being_dragged(id) {
        let resp = ui.interact(rect, id, Sense::drag());
        let dt = crate::ui::m3e::motion::frame_animation_dt(ui.ctx());
        if dt > 0.0 {
            handoff_vertical_scroll_drag(ui.ctx(), resp.drag_delta().y, dt);
        }
    } else if !is_finger {
        let grip_resp = ui.interact(rect, id, Sense::drag());
        let held = drag.as_ref().is_some_and(|d| d.list == list && d.from == i);
        if grip_resp.dragged_by(egui::PointerButton::Primary)
            && !held
            && ui.input(|inp| inp.focused && inp.pointer.is_decidedly_dragging())
        {
            *drag = Some(RowDrag {
                list,
                from: i,
                track: track.clone(),
                seen: ui.ctx().cumulative_pass_nr(),
            });
        }
    }

    if drag.as_ref().is_some_and(|d| d.list == list && d.from == i) {
        ui.multiply_opacity(0.35);
    }
}

/// Renders within-list drop feedback, auto-scrolls near edges, and completes a reorder on release.
/// Call after the rows inside their vertical scroll container.
pub fn feedback(
    ui: &mut Ui,
    drag: &mut Option<RowDrag>,
    list: Id,
    rows: Rows,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
) -> Option<Dropped> {
    match feedback_inner(ui, drag, list, rows, None, theme, artwork) {
        Some(QueueDragOutcome::Reordered(dropped)) => Some(dropped),
        _ => None,
    }
}

/// Renders queue drag feedback with drag-outside-panel-to-remove support.
#[allow(clippy::too_many_arguments)]
pub fn feedback_with_remove(
    ui: &mut Ui,
    drag: &mut Option<RowDrag>,
    list: Id,
    rows: Rows,
    panel_rect: Rect,
    remove_label: &str,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
) -> Option<QueueDragOutcome> {
    feedback_inner(
        ui,
        drag,
        list,
        rows,
        Some((panel_rect, remove_label)),
        theme,
        artwork,
    )
}

fn feedback_inner(
    ui: &mut Ui,
    drag: &mut Option<RowDrag>,
    list: Id,
    rows: Rows,
    remove: Option<(Rect, &str)>,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
) -> Option<QueueDragOutcome> {
    let (from, track_id) = keep(ui, drag, list)?;
    let (pos, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
    let dt = crate::ui::m3e::motion::frame_animation_dt(ui.ctx());
    let clip = ui.clip_rect();
    let width = ui.max_rect().x_range();
    let outside_remove = remove
        .zip(pos)
        .is_some_and(|((panel_rect, _), p)| is_outside_panel_bounds(p.x, panel_rect));
    let over = (!outside_remove)
        .then_some(pos)
        .flatten()
        .filter(|p| p.x >= width.min - SIDE_MARGIN && p.x <= width.max + SIDE_MARGIN);
    let gap = over.map(|p| rows.gap_at(p.y));
    let moves = gap.filter(|&g| g != from && g != from + 1);

    if !down {
        drag.take();
        if outside_remove {
            return Some(QueueDragOutcome::RemoveOutside {
                index: from,
                track_id,
            });
        }
        return moves.map(|gap| {
            QueueDragOutcome::Reordered(Dropped {
                from,
                gap,
                track_id,
            })
        });
    }

    if !outside_remove {
        if let Some(g) = moves {
            line(ui, rows.gap_y(g), width, rows.accent);
        }
        if let Some(p) = over {
            let speed = edge_speed(p.y, clip.top(), clip.bottom());
            if speed != 0.0 && dt > 0.0 {
                ui.scroll_with_delta(vec2(0.0, speed * dt));
            }
        }
    }
    let cue = outside_remove.then(|| remove.map(|(_, lbl)| lbl)).flatten();
    follow_with_cue(ui, drag, pos, width.span(), cue, theme, artwork);
    None
}

/// Accepts a row dragged from another list into `list`, drawing its drop indicator and scrolling
/// near edges. Evaluate before the source list's `feedback` or `carry` so releases land here first.
pub fn receive(ui: &Ui, drag: &mut Option<RowDrag>, list: Id, rows: Rows) -> Option<(usize, Track)> {
    cancel_if_requested(ui.ctx(), drag);
    if !live(ui, drag) || drag.as_ref().is_some_and(|d| d.list == list) {
        return None;
    }
    let (pos, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
    let dt = crate::ui::m3e::motion::frame_animation_dt(ui.ctx());
    let clip = ui.clip_rect();
    let p = pos.filter(|p| clip.contains(*p))?;
    let gap = rows.gap_at(p.y);
    if !down {
        return drag.take().map(|d| (gap, d.track));
    }
    line(ui, rows.gap_y(gap), ui.max_rect().x_range(), rows.accent);
    let speed = edge_speed(p.y, clip.top(), clip.bottom());
    if speed != 0.0 && dt > 0.0 {
        ui.scroll_with_delta(vec2(0.0, speed * dt));
    }
    None
}

/// Maintains a drag originating from a non-reorderable list so its row can be dropped elsewhere,
/// clearing the drag if released outside any `receive` target.
pub fn carry(
    ui: &Ui,
    drag: &mut Option<RowDrag>,
    list: Id,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
) {
    if keep(ui, drag, list).is_none() {
        return;
    }
    let (pos, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
    if !down {
        *drag = None;
        return;
    }
    follow_with_cue(ui, drag, pos, ui.max_rect().width(), None, theme, artwork);
}

fn line(ui: &Ui, y: f32, width: Rangef, accent: Color32) {
    if ui.clip_rect().y_range().contains(y) {
        let painter = M3eLayer::DragOverlay.painter(ui.ctx());
        painter.hline(width, y, Stroke::new(2.0_f32, accent));
        painter.circle_filled(pos2(width.min + 3.0, y), 4.0, accent);
    }
}

fn live(ui: &Ui, drag: &Option<RowDrag>) -> bool {
    drag.as_ref()
        .is_some_and(|d| d.seen + 1 >= ui.ctx().cumulative_pass_nr())
}

fn keep(ui: &Ui, drag: &mut Option<RowDrag>, list: Id) -> Option<(usize, u64)> {
    cancel_if_requested(ui.ctx(), drag);
    let pass = ui.ctx().cumulative_pass_nr();
    let d = drag.as_mut().filter(|d| d.list == list)?;
    if d.seen + 1 < pass {
        *drag = None;
        return None;
    }
    d.seen = pass;
    Some((d.from, d.track.id))
}

fn follow_with_cue(
    ui: &Ui,
    drag: &Option<RowDrag>,
    pos: Option<Pos2>,
    width: f32,
    remove_cue: Option<&str>,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
) {
    if let (Some(p), Some(d)) = (pos, drag) {
        ghost_with_cue(ui, d, p, width.min(320.0), remove_cue, theme, artwork);
    }
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    ui.ctx().request_repaint();
}

fn paint_singleline(
    ui: &Ui,
    pos: Pos2,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping {
        max_width,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(pos, galley, color);
}

fn ghost_with_cue(
    ui: &Ui,
    d: &RowDrag,
    pointer: Pos2,
    width: f32,
    remove_cue: Option<&str>,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
) {
    let w = width.min(320.0);
    let h = if remove_cue.is_some() { 72.0 } else { 56.0 };
    M3eLayer::DragOverlay
        .area()
        .interactable(false)
        .fade_in(false)
        .fixed_pos(pointer + vec2(-28.0, -28.0))
        .show(ui.ctx(), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            let rounding = CornerRadius::same(theme.classic.panel_radius.min(12));
            let (fill, border) = if remove_cue.is_some() {
                (theme.error_container, Stroke::new(1.5_f32, theme.error))
            } else {
                (
                    theme.menu_fill(),
                    Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.12)),
                )
            };
            ui.painter()
                .rect(rect, rounding, fill, border, StrokeKind::Inside);
            let img = Rect::from_min_size(rect.min + vec2(8.0, 8.0), egui::Vec2::splat(40.0));
            paint_artwork_thumb_at(
                ui,
                artwork,
                d.track.artwork_url.as_deref(),
                d.track.title.chars().next(),
                img,
                CornerRadius::same(theme.classic.thumb_radius),
                theme,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            );
            let x = img.right() + 10.0;
            let max_w = (rect.right() - x - 10.0).max(16.0);
            paint_singleline(
                ui,
                pos2(x, rect.top() + if remove_cue.is_some() { 9.0 } else { 10.0 }),
                &d.track.title,
                theme.semibold(13.5),
                theme.on_surface,
                max_w,
            );
            paint_singleline(
                ui,
                pos2(x, rect.top() + if remove_cue.is_some() { 27.0 } else { 30.0 }),
                &d.track.artist,
                theme.body_font(12.0),
                theme.on_surface_variant,
                max_w,
            );
            if let Some(label) = remove_cue {
                paint_singleline(
                    ui,
                    pos2(rect.left() + 10.0, rect.top() + 50.0),
                    label,
                    theme.semibold(12.0),
                    theme.error,
                    (rect.width() - 20.0).max(16.0),
                );
            }
        });
}

fn gap_at_rel(y: f32, top: f32, row: f32, lowest: usize, end: usize) -> usize {
    (((y - top) / row + 0.5).floor().max(0.0) as usize).clamp(lowest.min(end), end)
}

/// Returns vertical scroll speed in points/sec: positive scrolls up near `top`, negative scrolls
/// down near `bottom`, scaling linearly up to `SCROLL_SPEED` at and beyond the edge.
pub fn edge_speed(y: f32, top: f32, bottom: f32) -> f32 {
    let near = |dist: f32| ((SCROLL_EDGE - dist) / SCROLL_EDGE).clamp(0.0, 1.0);
    SCROLL_SPEED * (near(y - top) - near(bottom - y))
}

#[cfg(test)]
mod tests {
    use super::{
        Dropped, QueueDragOutcome, REMOVE_OUTSIDE_MARGIN, RowDrag, Rows, SCROLL_EDGE,
        SCROLL_SPEED, cancel_if_requested, carry, edge_speed, feedback, feedback_with_remove,
        grip, is_dragging, is_outside_panel_bounds, line, note_pointer, receive,
    };
    use crate::ui::artwork::ArtworkCache;
    use crate::ui::classic::theme::{BongTheme, ThemePreset};
    use crate::ui::classic::widgets::{
        TRACK_ROW_GAP, render_clickable_track_row, show_vertical_scroll, visible_rows_range,
    };
    use crate::ui::fonts::configure_vietnamese_fonts;
    use crate::ui::m3e::layers::M3eLayer;
    use crate::ui::m3e::shell::{M3eDestination, M3eShellState};
    use bong::models::Track;
    use egui::{Color32, Event, Frame, Id, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};

    const WIDTH: f32 = 800.0;
    const HEIGHT: f32 = 600.0;

    fn song(i: usize) -> Track {
        Track {
            id: (i as u64) + 100,
            title: format!("Song {i}"),
            artist: format!("Artist {i}"),
            duration_ms: 185_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/test/song-{i}"),
            transcodings: Vec::new(),
        }
    }

    fn assert_drag_cancels(focused: bool, event: Event) {
        let mut list = List::new(2);
        let source = Id::new("drag-cancel-source");
        let target = Id::new("drag-cancel-target");
        let pos = pos2(120.0, 120.0);
        let raw = RawInput {
            focused,
            events: vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
                event,
            ],
            ..Default::default()
        };
        enum Handler {
            Reorder,
            Receive,
            Carry,
        }

        for handler in [Handler::Reorder, Handler::Receive, Handler::Carry] {
            let _ = list.ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let rows = Rows {
                        top: ui.cursor().top(),
                        first: 0,
                        lowest: 0,
                        end: 2,
                        row_stride: list.stride,
                        item_spacing_y: TRACK_ROW_GAP,
                        accent: Color32::RED,
                        spaced: None,
                    };
                    let mut drag = Some(RowDrag {
                        list: source,
                        from: 0,
                        track: song(0),
                        seen: ctx.cumulative_pass_nr(),
                    });
                    match handler {
                        Handler::Reorder => assert_eq!(
                            feedback_with_remove(
                                ui,
                                &mut drag,
                                source,
                                rows,
                                Rect::from_min_max(pos2(280.0, 0.0), pos2(500.0, HEIGHT)),
                                "Drop to remove",
                                &list.theme,
                                &mut list.artwork,
                            ),
                            None,
                        ),
                        Handler::Receive => assert!(receive(ui, &mut drag, target, rows).is_none()),
                        Handler::Carry => {
                            carry(ui, &mut drag, source, &list.theme, &mut list.artwork);
                        }
                    }
                    assert!(drag.is_none());
                });
            });
        }
    }

    #[test]
    fn escape_cancels_drag_before_drop() {
        assert_drag_cancels(
            true,
            Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
        );
    }

    #[test]
    fn focus_loss_cancels_drag_before_drop() {
        assert_drag_cancels(false, Event::WindowFocused(false));
    }

    #[test]
    fn escape_cancels_row_drag_before_closing_queue() {
        let ctx = egui::Context::default();
        let mut shell = M3eShellState::default();
        let mut account = crate::ui::state::AccountUiState::default();
        let mut toggle_fullscreen = false;
        shell.jump_to_destination(M3eDestination::Explore);
        shell.toggle_queue_drawer();
        assert!(shell.is_queue_open());
        let mut drag = Some(RowDrag {
            list: Id::new("queue"),
            from: 0,
            track: song(0),
            seen: 0,
        });
        let escape = || RawInput {
            events: vec![Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        };

        for queue_should_stay_open in [true, false] {
            let _ = ctx.run(escape(), |ctx| {
                cancel_if_requested(ctx, &mut drag);
                assert!(drag.is_none());
                assert_eq!(
                    shell.handle_escape(ctx, &mut account, false, &mut toggle_fullscreen),
                    !queue_should_stay_open
                );
                assert_eq!(shell.is_queue_open(), queue_should_stay_open);
            });
        }
    }

    #[test]
    fn pointer_gone_cancels_held_row_drag_without_restart_on_movement() {
        let mut list = List::new(10);
        list.pick_up(1, 300.0);
        list.glide_to(list.on_row(3, 300.0));
        assert!(is_dragging(&list.drag));
        assert!(list.ctx.input(|i| i.pointer.primary_down()));

        list.frame(vec![
            Event::PointerGone,
            Event::WindowFocused(true),
            Event::PointerMoved(list.on_row(4, 300.0)),
        ]);
        assert!(list.ctx.input(|i| i.focused));
        assert!(!is_dragging(&list.drag));

        list.move_to(list.on_row(5, 300.0));
        assert!(!is_dragging(&list.drag));
        assert!(list.dropped.is_empty());
    }

    #[test]
    fn focus_loss_and_return_in_one_frame_cancels_held_row_drag() {
        let mut list = List::new(10);
        list.pick_up(1, 300.0);
        list.glide_to(list.on_row(3, 300.0));
        assert!(is_dragging(&list.drag));

        list.frame(vec![Event::WindowFocused(false), Event::WindowFocused(true)]);
        assert!(list.ctx.input(|i| i.focused));
        assert!(!is_dragging(&list.drag));
        assert!(list.dropped.is_empty());
    }

    #[test]
    fn drop_indicator_paints_on_the_drag_overlay() {
        let ctx = egui::Context::default();
        let _ = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                line(ui, 24.0, ui.max_rect().x_range(), Color32::RED);
                let overlay = M3eLayer::DragOverlay.layer_id();
                assert_eq!(overlay.order, egui::Order::Tooltip);
                assert!(ctx.graphics(|g| g.get(overlay).is_some_and(|list| !list.is_empty())));
            });
        });
    }

    struct List {
        _rt: tokio::runtime::Runtime,
        ctx: egui::Context,
        theme: BongTheme,
        artwork: ArtworkCache,
        songs: Vec<Track>,
        drag: Option<RowDrag>,
        lowest: usize,
        shown: bool,
        time: f64,
        at: Pos2,
        top: f32,
        row_h: f32,
        stride: f32,
        offset: f32,
        clicked: Vec<usize>,
        dropped: Vec<Dropped>,
        reorder: bool,
        inbox: Option<(Rect, Id)>,
        received: Vec<(usize, u64)>,
    }

    impl List {
        fn new(n: usize) -> Self {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio rt");
            let artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
            let theme = BongTheme::from_preset(ThemePreset::BongWarm);
            let row_h = theme.classic.row_look.height;
            let stride = row_h + TRACK_ROW_GAP;
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let mut list = Self {
                _rt: rt,
                ctx,
                theme,
                artwork,
                songs: (0..n).map(song).collect(),
                drag: None,
                lowest: 0,
                shown: true,
                time: 0.0,
                at: Pos2::ZERO,
                top: 0.0,
                row_h,
                stride,
                offset: 0.0,
                clicked: Vec::new(),
                dropped: Vec::new(),
                reorder: true,
                inbox: None,
                received: Vec::new(),
            };
            list.frame(Vec::new());
            list.frame(Vec::new());
            list
        }

        fn frame(&mut self, events: Vec<Event>) {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(WIDTH, HEIGHT))),
                time: Some(self.time),
                predicted_dt: 1.0 / 60.0,
                events,
                ..Default::default()
            };
            self.time += 1.0 / 60.0;
            let ctx = self.ctx.clone();
            note_pointer(&ctx, &raw.events);
            let id = Id::new("test-list");
            let mut output = ctx.run(raw, |ctx| {
                cancel_if_requested(ctx, &mut self.drag);
                crate::ui::classic::shelf::begin_frame(ctx);
                egui::CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ctx, |ui| {
                        if let Some((rect, inbox_id)) = self.inbox {
                            let rows = Rows {
                                top: rect.top(),
                                first: 0,
                                lowest: 0,
                                end: 5,
                                row_stride: self.stride,
                                item_spacing_y: TRACK_ROW_GAP,
                                accent: Color32::RED,
                                spaced: None,
                            };
                            let (drag, received) = (&mut self.drag, &mut self.received);
                            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                                ui.set_clip_rect(rect);
                                if let Some((g, t)) = receive(ui, drag, inbox_id, rows) {
                                    received.push((g, t.id));
                                }
                            });
                        }
                        if !self.shown {
                            return;
                        }
                        let mut frame_dropped = None;
                        let area = show_vertical_scroll(ui, "test-scroll", false, |ui| {
                            ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
                            let origin_y = ui.cursor().top();
                            self.top = origin_y;
                            let row_h = self.theme.classic.row_look.height;
                            let stride = row_h + TRACK_ROW_GAP;
                            self.row_h = row_h;
                            self.stride = stride;
                            let (first, last) = visible_rows_range(
                                self.songs.len(),
                                origin_y,
                                stride,
                                ui.clip_rect(),
                            );
                            if first > 0 {
                                let top_h = (first as f32 * stride - TRACK_ROW_GAP).max(0.0);
                                ui.allocate_space(vec2(ui.available_width().max(1.0), top_h));
                            }
                            for i in first..last {
                                grip(ui, &mut self.drag, id, i, &self.songs[i], row_h);
                                let out = render_clickable_track_row(
                                    ui,
                                    &self.theme,
                                    &mut self.artwork,
                                    ("test-row", i, self.songs[i].id),
                                    &self.songs[i].title,
                                    &self.songs[i].artist,
                                    self.songs[i].duration_ms,
                                    self.songs[i].artwork_url.as_deref(),
                                    false,
                                    false,
                                    false,
                                );
                                if out.row_clicked {
                                    self.clicked.push(i);
                                }
                            }
                            if last < self.songs.len() {
                                let rem = self.songs.len() - last;
                                let bot_h = (rem as f32 * stride - TRACK_ROW_GAP).max(0.0);
                                ui.allocate_space(vec2(ui.available_width().max(1.0), bot_h));
                            }
                            if !self.reorder {
                                carry(ui, &mut self.drag, id, &self.theme, &mut self.artwork);
                                return;
                            }
                            let rows = Rows {
                                top: origin_y,
                                first: 0,
                                lowest: self.lowest,
                                end: self.songs.len(),
                                row_stride: stride,
                                item_spacing_y: TRACK_ROW_GAP,
                                accent: Color32::RED,
                                spaced: None,
                            };
                            frame_dropped = feedback(
                                ui,
                                &mut self.drag,
                                id,
                                rows,
                                &self.theme,
                                &mut self.artwork,
                            );
                        });
                        self.offset = area.state.offset.y;
                        if let Some(d) = frame_dropped {
                            self.dropped.push(d);
                        }
                    });
            });
            output.textures_delta.clear();
        }

        fn on_row(&self, i: usize, x: f32) -> Pos2 {
            pos2(x, self.top + i as f32 * self.stride + self.row_h * 0.5)
        }

        fn move_to(&mut self, p: Pos2) {
            self.at = p;
            self.frame(vec![Event::PointerMoved(p)]);
        }

        fn button(&mut self, pressed: bool) {
            self.frame(vec![Event::PointerButton {
                pos: self.at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }

        fn glide_to(&mut self, p: Pos2) {
            let from = self.at;
            for i in 1..=8 {
                self.move_to(from + (p - from) * (i as f32 / 8.0));
            }
        }

        fn pick_up(&mut self, i: usize, x: f32) {
            let p = self.on_row(i, x);
            self.move_to(p);
            self.button(true);
        }

        fn touch(&mut self, phase: egui::TouchPhase, p: Pos2) {
            let touch = Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: egui::TouchId(1),
                phase,
                pos: p,
                force: None,
            };
            let press = |pressed| Event::PointerButton {
                pos: p,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(match phase {
                egui::TouchPhase::Start => vec![touch, Event::PointerMoved(p), press(true)],
                egui::TouchPhase::Move => vec![touch, Event::PointerMoved(p)],
                _ => vec![touch, press(false), Event::PointerGone],
            });
        }

        fn swipe_up(&mut self, i: usize, dy: f32) {
            let far = pos2(WIDTH - 20.0, HEIGHT - 10.0);
            self.touch(egui::TouchPhase::Start, far);
            self.touch(egui::TouchPhase::End, far);
            self.clicked.clear();
            self.swipe_up_now(i, dy);
        }

        fn swipe_up_now(&mut self, i: usize, dy: f32) {
            let p = self.on_row(i, 300.0);
            self.touch(egui::TouchPhase::Start, p);
            for s in 1..=10 {
                self.touch(egui::TouchPhase::Move, p - vec2(0.0, dy * s as f32 / 10.0));
            }
            self.touch(egui::TouchPhase::End, p - vec2(0.0, dy));
        }
    }

    #[test]
    fn gap_at_and_gap_y_with_and_without_spaced() {
        let plain = Rows {
            top: 0.0,
            first: 0,
            lowest: 0,
            end: 5,
            row_stride: 100.0,
            item_spacing_y: 0.0,
            accent: Color32::RED,
            spaced: None,
        };
        assert_eq!(plain.gap_at(160.0), 2);
        assert_eq!(plain.gap_at(240.0), 2);
        assert_eq!(plain.gap_at(260.0), 3);

        let clamped = Rows {
            lowest: 1,
            ..plain
        };
        assert_eq!(clamped.gap_at(-500.0), 1);
        assert_eq!(clamped.gap_at(40.0), 1);
        assert_eq!(clamped.gap_at(9000.0), 5);
        assert_eq!(
            Rows {
                end: 0,
                ..clamped
            }
            .gap_at(40.0),
            0
        );

        let spaced = Rows {
            top: 100.0,
            first: 0,
            lowest: 0,
            end: 10,
            row_stride: 50.0,
            item_spacing_y: 0.0,
            accent: Color32::RED,
            spaced: Some((2, 30.0)),
        };
        assert_eq!(spaced.gap_at(100.0 + 1.6 * 50.0), 2);
        assert_eq!(spaced.gap_at(100.0 + 3.0 * 50.0 + 15.0), 3);
        assert_eq!(spaced.gap_at(100.0 + 4.4 * 50.0 + 30.0), 4);
        assert_eq!(spaced.gap_at(100.0 + 4.6 * 50.0 + 30.0), 5);
        assert_eq!(spaced.gap_y(2), 200.0);
        assert_eq!(spaced.gap_y(4), 330.0);

        let offset_spaced = Rows {
            top: 100.0,
            first: 2,
            lowest: 2,
            end: 10,
            row_stride: 56.0,
            item_spacing_y: 6.0,
            accent: Color32::RED,
            spaced: Some((3, 24.0)),
        };
        assert_eq!(offset_spaced.gap_y(2), 97.0);
        assert_eq!(offset_spaced.gap_y(3), 153.0);
        assert_eq!(offset_spaced.gap_y(4), 233.0);
    }

    #[test]
    fn edge_speed_near_top_bottom_middle_and_outside() {
        assert_eq!(edge_speed(500.0, 0.0, 1000.0), 0.0);
        assert!(edge_speed(SCROLL_EDGE / 2.0, 0.0, 1000.0) > 0.0);
        assert!(edge_speed(1000.0 - SCROLL_EDGE / 2.0, 0.0, 1000.0) < 0.0);
        assert_eq!(edge_speed(-300.0, 0.0, 1000.0), SCROLL_SPEED);
        assert_eq!(edge_speed(1300.0, 0.0, 1000.0), -SCROLL_SPEED);
    }

    #[test]
    fn clean_and_shaky_clicks_do_not_start_drag() {
        let mut l = List::new(40);
        l.pick_up(3, 300.0);
        l.button(false);
        l.frame(Vec::new());
        assert_eq!(l.clicked, [3]);
        assert!(!is_dragging(&l.drag));
        assert!(l.dropped.is_empty());

        let mut l2 = List::new(40);
        l2.pick_up(3, 300.0);
        l2.frame(Vec::new());
        l2.move_to(l2.at + vec2(2.0, 2.0));
        assert!(!is_dragging(&l2.drag));
        l2.button(false);
        l2.frame(Vec::new());
        assert_eq!(l2.clicked, [3]);
        assert!(l2.dropped.is_empty());
    }

    #[test]
    fn right_mouse_button_does_not_drag() {
        let mut l = List::new(40);
        let p = l.on_row(1, 300.0);
        l.move_to(p);
        l.frame(vec![Event::PointerButton {
            pos: p,
            button: PointerButton::Secondary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }]);
        l.glide_to(l.on_row(5, 300.0));
        l.frame(vec![Event::PointerButton {
            pos: l.at,
            button: PointerButton::Secondary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }]);
        assert!(l.dropped.is_empty());
        assert!(!is_dragging(&l.drag));
    }

    #[test]
    fn stale_drag_from_another_list_does_not_block_new_drag() {
        let mut l = List::new(40);
        l.drag = Some(RowDrag {
            list: Id::new("gone"),
            from: 0,
            track: song(0),
            seen: 0,
        });
        l.pick_up(1, 300.0);
        l.glide_to(l.on_row(5, 300.0));
        l.button(false);
        l.frame(Vec::new());
        assert_eq!(l.dropped.len(), 1);
    }

    #[test]
    fn within_list_reorder_drop_returns_dropped_without_click() {
        let mut l = List::new(40);
        l.pick_up(1, 300.0);
        let to = l.on_row(4, 300.0) + vec2(0.0, 6.0);
        l.glide_to(to);
        assert!(is_dragging(&l.drag));
        l.button(false);
        l.frame(Vec::new());
        assert!(l.clicked.is_empty());
        assert!(!is_dragging(&l.drag));
        let [d] = l.dropped.as_slice() else {
            panic!("expected 1 drop, got {}", l.dropped.len());
        };
        assert_eq!(
            *d,
            Dropped {
                from: 1,
                gap: 5,
                track_id: 101,
            }
        );
    }

    #[test]
    fn drag_starting_over_right_side_buttons_works() {
        let mut l = List::new(40);
        l.pick_up(1, WIDTH - 24.0);
        l.glide_to(l.on_row(5, WIDTH - 24.0));
        l.button(false);
        l.frame(Vec::new());
        assert_eq!(l.dropped.len(), 1);
    }

    #[test]
    fn dragging_away_from_edges_does_not_scroll() {
        let mut l = List::new(40);
        l.pick_up(2, 300.0);
        l.glide_to(l.on_row(5, 300.0));
        assert_eq!(l.offset, 0.0);
        l.button(false);
    }

    #[test]
    fn dropping_back_where_it_started_is_noop() {
        let mut l = List::new(40);
        l.pick_up(2, 300.0);
        let (away, back) = (l.on_row(5, 300.0), l.on_row(2, 300.0));
        l.glide_to(away);
        l.glide_to(back);
        l.button(false);
        l.frame(Vec::new());
        assert!(l.dropped.is_empty());
        assert!(l.clicked.is_empty());
        assert!(!is_dragging(&l.drag));
    }

    #[test]
    fn edge_auto_scroll_down_and_up_survives_source_row_offscreen() {
        let mut l = List::new(200);
        l.pick_up(1, 300.0);
        let bottom = pos2(300.0, HEIGHT - 4.0);
        l.glide_to(bottom);
        for _ in 0..120 {
            l.move_to(bottom);
        }
        assert!(l.offset > 3.0 * l.stride, "scrolled only {}", l.offset);
        assert!(
            is_dragging(&l.drag),
            "drag ended when source row scrolled off screen"
        );
        let far = l.offset;
        let top = pos2(300.0, 4.0);
        l.glide_to(top);
        for _ in 0..60 {
            l.move_to(top);
        }
        assert!(l.offset < far, "still at {} from {far}", l.offset);

        l.glide_to(bottom);
        for _ in 0..60 {
            l.move_to(bottom);
        }
        l.button(false);
        l.frame(Vec::new());
        let [d] = l.dropped.as_slice() else {
            panic!("expected 1 drop, got {}", l.dropped.len());
        };
        assert_eq!(d.from, 1);
        assert!(
            d.gap as f32 > l.offset / l.stride,
            "gap {} offset {}",
            d.gap,
            l.offset
        );
        assert!(l.clicked.is_empty());
    }

    #[test]
    fn dropping_beside_list_cancels() {
        let mut l = List::new(40);
        l.pick_up(2, 300.0);
        l.glide_to(pos2(WIDTH + 200.0, 200.0));
        l.button(false);
        l.frame(Vec::new());
        assert!(l.dropped.is_empty());
        assert!(!is_dragging(&l.drag));
    }

    #[test]
    fn lowest_gap_clamp_prevents_dropping_above_lowest_gap() {
        let mut l = List::new(40);
        l.lowest = 2;
        l.frame(Vec::new());
        l.pick_up(5, 300.0);
        l.glide_to(pos2(300.0, l.top));
        l.button(false);
        l.frame(Vec::new());
        let [d] = l.dropped.as_slice() else {
            panic!("expected 1 drop, got {}", l.dropped.len());
        };
        assert_eq!((d.from, d.gap), (5, 2));
    }

    #[test]
    fn disappearing_list_cancels_drag_cleanly() {
        let mut l = List::new(40);
        l.pick_up(2, 300.0);
        l.glide_to(l.on_row(5, 300.0));
        l.shown = false;
        l.frame(Vec::new());
        l.button(false);
        l.frame(Vec::new());
        l.shown = true;
        l.frame(Vec::new());
        l.frame(Vec::new());
        assert!(l.dropped.is_empty());
        assert!(!is_dragging(&l.drag));
    }

    #[test]
    fn cross_list_carry_receive_and_non_reorder_release() {
        let inbox_rect = Rect::from_min_max(pos2(600.0, 0.0), pos2(WIDTH, HEIGHT));

        // Carry into another list's receive gap.
        let mut l = List::new(40);
        l.reorder = false;
        l.inbox = Some((inbox_rect, Id::new("test-inbox")));
        l.pick_up(2, 300.0);
        l.glide_to(l.on_row(6, 300.0));
        l.glide_to(pos2(700.0, 3.0 * l.stride + 5.0));
        l.button(false);
        l.frame(Vec::new());
        assert_eq!(l.received, [(3, 102)]);
        assert!(l.dropped.is_empty());
        assert!(!is_dragging(&l.drag));

        // List ignores its own rows even when pointer drops over receive rect with same list Id.
        let mut own = List::new(40);
        own.inbox = Some((inbox_rect, Id::new("test-list")));
        own.pick_up(1, 300.0);
        own.glide_to(pos2(700.0, 3.0 * own.stride + 5.0));
        own.button(false);
        own.frame(Vec::new());
        assert!(own.received.is_empty());

        // Releasing inside a non-reorder list outside receive clears drag cleanly.
        let mut cancel = List::new(40);
        cancel.reorder = false;
        cancel.inbox = Some((inbox_rect, Id::new("test-inbox")));
        cancel.pick_up(2, 300.0);
        cancel.glide_to(cancel.on_row(6, 300.0));
        cancel.button(false);
        cancel.frame(Vec::new());
        assert!(cancel.dropped.is_empty());
        assert!(cancel.received.is_empty());
        assert!(cancel.clicked.is_empty());
        assert!(!is_dragging(&cancel.drag));
    }

    #[test]
    fn note_pointer_touch_vs_mouse_guard() {
        // Touch drag leaves rows alone and scrolls the list.
        let mut l = List::new(40);
        l.swipe_up(5, 190.0);
        assert!(l.offset >= 189.0, "scrolled {}", l.offset);
        assert!(!is_dragging(&l.drag));
        assert!(l.clicked.is_empty());

        // First swipe after mouse hover hands off cleanly and scrolls.
        let mut after_mouse = List::new(40);
        let far = pos2(WIDTH - 20.0, HEIGHT - 10.0);
        after_mouse.touch(egui::TouchPhase::Start, far);
        after_mouse.touch(egui::TouchPhase::End, far);
        after_mouse.clicked.clear();
        after_mouse.move_to(after_mouse.on_row(8, 300.0));
        after_mouse.frame(Vec::new());
        after_mouse.swipe_up_now(5, 190.0);
        assert!(after_mouse.offset >= 189.0, "scrolled {}", after_mouse.offset);
        assert!(!is_dragging(&after_mouse.drag));
        assert!(after_mouse.clicked.is_empty());

        // Mouse picks rows up again after a finger swipe.
        let row = ((l.offset + 10.0) / l.stride) as usize + 1;
        l.pick_up(row, 300.0);
        l.glide_to(l.on_row(row + 3, 300.0));
        assert!(is_dragging(&l.drag));
    }

    #[test]
    fn is_outside_panel_bounds_respects_margin_threshold() {
        let panel = Rect::from_min_max(pos2(100.0, 0.0), pos2(400.0, 500.0));
        assert!(!is_outside_panel_bounds(250.0, panel));
        assert!(!is_outside_panel_bounds(100.0, panel));
        assert!(!is_outside_panel_bounds(400.0, panel));
        assert!(!is_outside_panel_bounds(100.0 - REMOVE_OUTSIDE_MARGIN, panel));
        assert!(!is_outside_panel_bounds(400.0 + REMOVE_OUTSIDE_MARGIN, panel));
        assert!(is_outside_panel_bounds(
            100.0 - REMOVE_OUTSIDE_MARGIN - 0.1,
            panel
        ));
        assert!(is_outside_panel_bounds(
            400.0 + REMOVE_OUTSIDE_MARGIN + 0.1,
            panel
        ));
    }

    #[test]
    fn feedback_with_remove_removes_outside_and_reorders_inside() {
        let panel_rect = Rect::from_min_max(pos2(200.0, 0.0), pos2(550.0, HEIGHT));
        let run_drag = |release_pos: Pos2| -> Option<QueueDragOutcome> {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio rt");
            let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
            let theme = BongTheme::from_preset(ThemePreset::BongWarm);
            let row_h = theme.classic.row_look.height;
            let stride = row_h + TRACK_ROW_GAP;
            let songs: Vec<Track> = (0..10).map(song).collect();
            let mut drag: Option<RowDrag> = None;
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let id = Id::new("queue-remove-list");
            let mut time = 0.0;
            let mut last_outcome = None;

            let mut step = |events: Vec<Event>| -> f32 {
                let raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(WIDTH, HEIGHT))),
                    time: Some(time),
                    predicted_dt: 1.0 / 60.0,
                    events,
                    ..Default::default()
                };
                time += 1.0 / 60.0;
                note_pointer(&ctx, &raw.events);
                let mut frame_top = 0.0;
                let mut out = ctx.run(raw, |ctx| {
                    crate::ui::classic::shelf::begin_frame(ctx);
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ctx, |ui| {
                            ui.scope_builder(egui::UiBuilder::new().max_rect(panel_rect), |ui| {
                                ui.set_clip_rect(panel_rect);
                                ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
                                let origin_y = ui.cursor().top();
                                frame_top = origin_y;
                                for (i, t) in songs.iter().enumerate() {
                                    grip(ui, &mut drag, id, i, t, row_h);
                                    let _ = render_clickable_track_row(
                                        ui,
                                        &theme,
                                        &mut artwork,
                                        ("qr", i, t.id),
                                        &t.title,
                                        &t.artist,
                                        t.duration_ms,
                                        t.artwork_url.as_deref(),
                                        false,
                                        false,
                                        false,
                                    );
                                }
                                let rows = Rows {
                                    top: origin_y,
                                    first: 0,
                                    lowest: 0,
                                    end: songs.len(),
                                    row_stride: stride,
                                    item_spacing_y: TRACK_ROW_GAP,
                                    accent: Color32::RED,
                                    spaced: None,
                                };
                                if let Some(outcome) = feedback_with_remove(
                                    ui,
                                    &mut drag,
                                    id,
                                    rows,
                                    panel_rect,
                                    "Drop to remove",
                                    &theme,
                                    &mut artwork,
                                ) {
                                    last_outcome = Some(outcome);
                                }
                            });
                        });
                });
                out.textures_delta.clear();
                frame_top
            };

            let _ = step(Vec::new());
            let top = step(Vec::new());
            let start = pos2(300.0, top + 1.0 * stride + row_h * 0.5);
            step(vec![Event::PointerMoved(start)]);
            step(vec![Event::PointerButton {
                pos: start,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }]);
            for s in 1..=8 {
                let p = start + (release_pos - start) * (s as f32 / 8.0);
                step(vec![Event::PointerMoved(p)]);
            }
            step(vec![Event::PointerButton {
                pos: release_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }]);
            step(Vec::new());
            last_outcome
        };

        // Dragging outside left panel bound - margin triggers removal.
        let outside = run_drag(pos2(200.0 - REMOVE_OUTSIDE_MARGIN - 20.0, 120.0));
        assert_eq!(
            outside,
            Some(QueueDragOutcome::RemoveOutside {
                index: 1,
                track_id: 101,
            })
        );

        // Dragging inside panel reorders instead of removing.
        let stride = BongTheme::from_preset(ThemePreset::BongWarm).classic.row_look.height + TRACK_ROW_GAP;
        let row4_y = 24.0 + 4.6 * stride;
        let inside = run_drag(pos2(300.0, row4_y));
        assert_eq!(
            inside,
            Some(QueueDragOutcome::Reordered(Dropped {
                from: 1,
                gap: 5,
                track_id: 101,
            }))
        );
    }
}
