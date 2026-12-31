use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;
use std::time::Duration;

use bong::models::{CrossfadeStyle, Track};
use egui::epaint::{PathShape, PathStroke};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Pos2, Rect, RichText,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::ui::artwork::{ArtworkCache, is_default_avatar_url};
use crate::ui::classic::arrive;
use crate::ui::classic::chrome;
use crate::ui::classic::icons::{self, HeartAction};
use crate::ui::classic::preset::{CardPlayStyle, PresetId, RowLook};
pub use crate::ui::classic::shelf::{
    SmoothShelf, render_shelf_header, render_shelf_steppers, shelf_is_overflowing,
};
#[cfg(test)]
pub use crate::ui::classic::shelf::shelf_scroll_offset_and_id;
use crate::ui::classic::theme::{BongTheme, TEXT_LIGHT};
use crate::ui::color::{anim_bool_timed, ease_out_cubic, unorm_black, unorm_ink, unorm_white};
use crate::ui::row_drag::{self, RowDrag};
use crate::ui::color::unorm_tint;
use crate::ui::state::{DownloadMenuAction, TrackDownloadStatus, ViewsActions, format_duration_ms};

const ROW_MENU_MEMORY_KEY: &str = "bong_track_row_menu";
const FRAME_DOWNLOAD_STATUS_KEY: &str = "bong_frame_download_status";
const SKELETON_REPAINT_INTERVAL: Duration = Duration::from_millis(66);

pub(crate) const TRACK_ROW_GAP: f32 = 6.0;
pub(crate) const HOME_GRID_COL_GAP: f32 = 20.0;
pub(crate) const TRACK_THUMB_PX: f32 = 40.0;
pub const SQUARE_CARD_ART: f32 = 144.0;
pub const SQUARE_CARD_GAP: f32 = 12.0;
pub const SQUARE_CARD_BOX_PAD: f32 = 6.0;
pub const SQUARE_CARD_TITLE_GAP: f32 = 10.0;
pub const SQUARE_CARD_ARTIST_GAP: f32 = 4.0;
pub const SQUARE_CARD_TITLE_FONT_PX: f32 = 13.0;
pub const SQUARE_CARD_ARTIST_FONT_PX: f32 = 11.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SquareCardMetrics {
    pub pad_x: f32,
    pub pad_top: f32,
    pub pad_bottom: f32,
    pub img_size: f32,
    pub title_gap: f32,
    pub title_line_h: f32,
    pub artist_gap: f32,
    pub artist_line_h: f32,
    pub card_w: f32,
    pub card_h: f32,
}

pub fn square_card_metrics(ctx: &egui::Context, theme: &BongTheme) -> SquareCardMetrics {
    let has_outer_box = theme.classic.card_fill > 0.0 || theme.classic.card_stroke > 0.0;
    let card_pad = if has_outer_box { SQUARE_CARD_BOX_PAD } else { 0.0 };
    let pad_top = card_pad;
    // Extra 2px on boxed presets clears the 1px inside stroke + descenders symmetrically with top pad.
    let pad_bottom = if has_outer_box { card_pad + 2.0 } else { 6.0 };
    let (title_line_h, artist_line_h) = ctx.fonts(|f| {
        let th = f.row_height(&theme.semibold(SQUARE_CARD_TITLE_FONT_PX)).ceil();
        let ah = f
            .row_height(&theme.body_font(SQUARE_CARD_ARTIST_FONT_PX))
            .max(SQUARE_CARD_ARTIST_FONT_PX + 2.0)
            .ceil();
        (th, ah)
    });
    let img_size = SQUARE_CARD_ART;
    let title_gap = SQUARE_CARD_TITLE_GAP;
    let artist_gap = SQUARE_CARD_ARTIST_GAP;
    let card_w = img_size + card_pad * 2.0;
    let card_h = pad_top
        + img_size
        + title_gap
        + 2.0 * title_line_h
        + artist_gap
        + artist_line_h
        + pad_bottom;
    SquareCardMetrics {
        pad_x: card_pad,
        pad_top,
        pad_bottom,
        img_size,
        title_gap,
        title_line_h,
        artist_gap,
        artist_line_h,
        card_w,
        card_h,
    }
}

#[inline]
pub fn square_card_size(ctx: &egui::Context, theme: &BongTheme) -> Vec2 {
    let m = square_card_metrics(ctx, theme);
    vec2(m.card_w, m.card_h)
}

pub(crate) fn collapse_line_breaks(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.contains(['\r', '\n']) {
        return std::borrow::Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    for part in s.split(['\r', '\n']).map(str::trim).filter(|p| !p.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(part);
    }
    std::borrow::Cow::Owned(out)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TrackRowOutcome {
    pub row_clicked: bool,
    pub artist_clicked: bool,
    pub play_next_clicked: bool,
    pub enqueue_clicked: bool,
    pub copy_url_clicked: bool,
    pub like_clicked: bool,
    pub download_action: Option<DownloadMenuAction>,
}

/// Publishes the current frame's O(1) track download status map into `ctx` temp memory
/// so all track rows, cards, queue rows, and context menus stay clean and consistent.
pub fn set_frame_download_status(
    ctx: &egui::Context,
    map: Arc<HashMap<u64, TrackDownloadStatus>>,
) {
    ctx.data_mut(|d| d.insert_temp(Id::new(FRAME_DOWNLOAD_STATUS_KEY), map));
}

pub fn frame_download_status(ctx: &egui::Context, track_id: u64) -> TrackDownloadStatus {
    ctx.data(|d| {
        d.get_temp::<Arc<HashMap<u64, TrackDownloadStatus>>>(Id::new(FRAME_DOWNLOAD_STATUS_KEY))
            .and_then(|map| map.get(&track_id).copied())
    })
    .unwrap_or(TrackDownloadStatus::NotDownloaded)
}

pub(crate) fn reveal_menu_label(lang: crate::ui::i18n::AppLanguage) -> &'static str {
    crate::ui::i18n::tr(lang, "Hiển thị trong Explorer", "Show in Explorer")
}

pub(crate) fn download_menu_item(
    status: TrackDownloadStatus,
    lang: crate::ui::i18n::AppLanguage,
) -> (&'static str, DownloadMenuAction) {
    match status {
        TrackDownloadStatus::NotDownloaded => (
            crate::ui::i18n::tr(lang, "Tải xuống", "Download"),
            DownloadMenuAction::Download,
        ),
        TrackDownloadStatus::Queued | TrackDownloadStatus::Downloading { .. } => (
            crate::ui::i18n::tr(lang, "Đang tải... (Hủy)", "Downloading... (Cancel)"),
            DownloadMenuAction::Cancel,
        ),
        TrackDownloadStatus::Downloaded => (
            crate::ui::i18n::tr(lang, "Xóa bản tải", "Remove download"),
            DownloadMenuAction::Remove,
        ),
    }
}

/// Compact `42%` pill with a thin fill bar along its bottom edge.
pub(crate) fn paint_progress_pill(painter: &egui::Painter, rect: Rect, pct: u32, theme: &BongTheme) {
    let r = CornerRadius::same(6);
    painter.rect_filled(rect, r, unorm_tint(theme.primary, 0.16));
    let bar_h = 2.0;
    let fill_w = rect.width() * (pct.min(100) as f32 / 100.0);
    painter.rect_filled(
        Rect::from_min_size(
            pos2(rect.left(), rect.bottom() - bar_h),
            vec2(fill_w, bar_h),
        ),
        CornerRadius::same(1),
        theme.primary,
    );
    painter.text(
        pos2(rect.center().x, rect.center().y - 1.0),
        egui::Align2::CENTER_CENTER,
        format!("{pct}%"),
        theme.medium(10.0),
        theme.on_surface,
    );
}

pub(crate) fn paint_download_status_badge(
    ui: &mut Ui,
    status: TrackDownloadStatus,
    theme: &BongTheme,
) {
    match status {
        TrackDownloadStatus::NotDownloaded => {}
        TrackDownloadStatus::Downloaded => {
            let (rect, resp) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::paint_downloaded_badge_icon(ui.painter(), rect.center(), 13.5, theme.primary);
            resp.on_hover_text(theme.tr(
                "Đã tải xuống (phát ngoại tuyến)",
                "Downloaded (offline playback)",
            ));
        }
        TrackDownloadStatus::Queued | TrackDownloadStatus::Downloading { .. } => {
            let progress = match status {
                TrackDownloadStatus::Downloading { progress } => progress,
                _ => 0.0,
            };
            let pct = (progress * 100.0).round() as u32;
            let (rect, resp) = ui.allocate_exact_size(vec2(40.0, 16.0), Sense::hover());
            paint_progress_pill(ui.painter(), rect, pct, theme);
            let tip = if matches!(status, TrackDownloadStatus::Queued) {
                theme.tr("Đang chờ tải xuống...", "Queued for download...").to_string()
            } else {
                match theme.lang {
                    crate::ui::i18n::AppLanguage::Vi => format!("Đang tải xuống ({pct}%)"),
                    crate::ui::i18n::AppLanguage::En => format!("Downloading ({pct}%)"),
                }
            };
            resp.on_hover_text(tip);
        }
    }
}

#[inline]
pub(crate) fn is_pointer_dragging(ui: &Ui) -> bool {
    ui.ctx().dragged_id().is_some() && ui.input(|i| i.pointer.is_decidedly_dragging())
}

fn run_in_vertical_scroll_scope(
    ui: &mut Ui,
    scroll_id: Id,
    offset_y: f32,
    add_contents: &mut dyn FnMut(&mut Ui),
) {
    let prev_off_key = scroll_id.with("bong_prev_off_y");
    let last_hov_key = scroll_id.with("bong_last_hov");
    let moving_key = Id::new("bong_vscroll_moving");
    let cur_hov_key = Id::new("bong_vscroll_cur_hov");

    let (scroll_moving, prev_hov, outer_moving, outer_cur_hov) = ui.ctx().data_mut(|d| {
        let prev_y = d.get_temp::<f32>(prev_off_key);
        d.insert_temp(prev_off_key, offset_y);
        let moving = prev_y.is_some_and(|py| (offset_y - py).abs() > 0.05);
        let prev_hov = d.get_temp::<Id>(last_hov_key);
        let outer_m = d.get_temp::<bool>(moving_key).unwrap_or(false);
        let outer_h = d.get_temp::<Option<Id>>(cur_hov_key).unwrap_or(None);
        d.insert_temp(moving_key, moving);
        d.insert_temp(cur_hov_key, None::<Id>);
        (moving, prev_hov, outer_m, outer_h)
    });

    add_contents(ui);

    let clear_old_hov = ui.ctx().data_mut(|d| {
        let cur_hov = d.get_temp::<Option<Id>>(cur_hov_key).unwrap_or(None);
        if let Some(id) = cur_hov {
            d.insert_temp(last_hov_key, id);
        } else {
            d.remove::<Id>(last_hov_key);
        }
        d.insert_temp(moving_key, outer_moving);
        d.insert_temp(cur_hov_key, outer_cur_hov);
        if scroll_moving && prev_hov != cur_hov {
            prev_hov
        } else {
            None
        }
    });
    if let Some(old_id) = clear_old_hov {
        ui.ctx().animate_bool_with_time(old_id, false, 0.0);
    }
}

pub(crate) fn row_hover_t(ui: &Ui, hov_id: Id, active: bool, secs: f32) -> f32 {
    let moving = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(Id::new("bong_vscroll_moving")))
        .unwrap_or(false);
    if active {
        ui.ctx()
            .data_mut(|d| d.insert_temp(Id::new("bong_vscroll_cur_hov"), Some(hov_id)));
    }
    if moving {
        ui.ctx().animate_bool_with_time(hov_id, active, 0.0)
    } else {
        let raw = ui.ctx().animate_bool_with_time(hov_id, active, secs);
        if active {
            ease_out_cubic(raw)
        } else {
            raw * raw
        }
    }
}

#[derive(Clone, Copy, Default)]
struct VScrollDragState {
    active_drag: bool,
    accum_dy: f32,
    vel_y: f32,
    ema_vel_y: f32,
    last_move_time: f64,
    handoff_dy: f32,
    bar_grab_offset: Option<f32>,
    last_max_y: f32,
    last_content_h: f32,
    last_inner_h: f32,
}

/// Transfers vertical drag capture from an inner horizontal `SmoothShelf` to the enclosing
/// vertical scroll area so vertical click-drag works seamlessly even when starting on a shelf.
pub(crate) fn handoff_vertical_scroll_drag(ctx: &egui::Context, accum_pointer_dy: f32, dt: f32) -> bool {
    let enclosing_key = Id::new("bong_enclosing_vscroll_id");
    let Some(scroll_id) = ctx.data(|d| d.get_temp::<Option<Id>>(enclosing_key)).flatten() else {
        return false;
    };
    let now = ctx.input(|i| i.time);
    let scroll_dy = -accum_pointer_dy;
    let state_key = scroll_id.with("bong_vscroll_state");
    let handed_off = ctx.data_mut(|d| {
        let mut vst = d.get_temp::<VScrollDragState>(state_key).unwrap_or_default();
        if vst.last_inner_h > 0.0 && vst.last_max_y <= 0.5 {
            return false;
        }
        vst.active_drag = true;
        vst.accum_dy = accum_pointer_dy;
        vst.vel_y = 0.0;
        vst.handoff_dy += scroll_dy;
        if scroll_dy.abs() > 0.01 {
            vst.ema_vel_y = (scroll_dy / dt.clamp(0.001, 0.1)).clamp(-3800.0, 3800.0);
            vst.last_move_time = now;
        }
        d.insert_temp(state_key, vst);
        true
    });
    if !handed_off {
        return false;
    }
    ctx.set_dragged_id(scroll_id.with("bong_vscroll_drag"));
    ctx.set_cursor_icon(CursorIcon::Grabbing);
    true
}

/// Unified vertical `ScrollArea` wrapper guaranteeing Frame-1 content click-drag, Frame-1
/// full-lane scrollbar thumb drag, `SmoothShelf` vertical drag handoff, and zero hover ghosting.
#[inline]
pub fn show_vertical_scroll(
    ui: &mut Ui,
    id_salt: impl Hash,
    reset_scroll: bool,
    add_contents: impl FnOnce(&mut Ui),
) -> egui::scroll_area::ScrollAreaOutput<()> {
    let mut add_contents = Some(add_contents);
    show_vertical_scroll_dyn(ui, Id::new(id_salt), reset_scroll, &mut |ui| {
        if let Some(f) = add_contents.take() {
            f(ui);
        }
    })
}

fn show_vertical_scroll_dyn(
    ui: &mut Ui,
    id_salt: Id,
    reset_scroll: bool,
    add_contents: &mut dyn FnMut(&mut Ui),
) -> egui::scroll_area::ScrollAreaOutput<()> {
    const VSCROLL_DRAG_THRESHOLD: f32 = 6.0;
    const VSCROLL_COAST_FRICTION: f32 = 4.7;
    const VSCROLL_MAX_VEL: f32 = 3800.0;
    const VSCROLL_STOP_VEL: f32 = 8.0;

    let scroll_id = ui.make_persistent_id(Id::new(id_salt));
    let drag_id = scroll_id.with("bong_vscroll_drag");
    let bar_id = scroll_id.with("bong_vscroll_bar");
    let state_key = scroll_id.with("bong_vscroll_state");
    let enclosing_key = Id::new("bong_enclosing_vscroll_id");

    let mut vst = ui
        .ctx()
        .data(|d| d.get_temp::<VScrollDragState>(state_key))
        .unwrap_or_default();

    if reset_scroll {
        if let Some(mut st) = egui::scroll_area::State::load(ui.ctx(), scroll_id) {
            if st.velocity() == Vec2::ZERO {
                st.offset = Vec2::ZERO;
                st.store(ui.ctx(), scroll_id);
            } else {
                egui::scroll_area::State::default().store(ui.ctx(), scroll_id);
            }
        }
        vst.active_drag = false;
        vst.accum_dy = 0.0;
        vst.vel_y = 0.0;
        vst.ema_vel_y = 0.0;
        vst.handoff_dy = 0.0;
        vst.bar_grab_offset = None;
        ui.ctx().input_mut(|i| {
            i.smooth_scroll_delta = Vec2::ZERO;
            i.raw_scroll_delta = Vec2::ZERO;
        });
    }

    let avail = ui.available_rect_before_wrap();
    let bar_rect = scrollbar_rect_below_notch(ui);
    let scroll_style = ui.spacing().scroll;
    let bar_right = (avail.right() - scroll_style.bar_outer_margin).max(avail.left());
    let bar_left = (bar_right - scroll_style.bar_width).max(avail.left());
    let full_bar_rect = Rect::from_min_max(
        pos2(bar_left, bar_rect.top()),
        pos2(bar_right, bar_rect.bottom()),
    );
    let content_drag_rect = Rect::from_min_max(
        avail.min,
        pos2((bar_left - 2.0).max(avail.left()), avail.bottom()),
    );

    // Pre-register content drag & full-width scrollbar lane BEFORE `ScrollArea` (even on
    // `reset_scroll` Pass 0) so Frame-1 drag hit-tests immediately with zero warmup frames.
    let drag_resp = ui.interact(content_drag_rect, drag_id, Sense::drag());
    let bar_resp = ui.interact(full_bar_rect, bar_id, Sense::click_and_drag());

    let mut override_y = reset_scroll.then_some(0.0);
    let mut pace_scroll_now = false;
    let mut coast_animating = false;

    if !reset_scroll && (vst.last_inner_h <= 0.0 || vst.last_max_y > 0.5) {
        let (now, dt, primary_down, decidedly_dragging, press_origin, latest_pos, wheel_active) =
            ui.input(|i| {
                (
                    i.time,
                    i.stable_dt.clamp(0.001, 0.05),
                    i.pointer.primary_down(),
                    i.pointer.is_decidedly_dragging(),
                    i.pointer.press_origin(),
                    i.pointer.latest_pos(),
                    i.raw_scroll_delta.y.abs() > 0.01 || i.smooth_scroll_delta.y.abs() > 0.01,
                )
            });

        if wheel_active {
            vst.vel_y = 0.0;
        }

        let cur_y = egui::scroll_area::State::load(ui.ctx(), scroll_id).map_or(0.0, |s| s.offset.y);

        if let Some(ptr_pos) = bar_resp.interact_pointer_pos().filter(|_| vst.last_max_y > 0.5) {
            vst.vel_y = 0.0;
            vst.active_drag = false;
            vst.accum_dy = 0.0;
            let content_h = vst.last_content_h.max(1.0);
            let inner_h = vst.last_inner_h.max(1.0);
            let track_h = bar_rect.height().max(1.0);
            let raw_top = bar_rect.top() + (cur_y / content_h).clamp(0.0, 1.0) * track_h;
            let raw_bot =
                bar_rect.top() + ((cur_y + inner_h) / content_h).clamp(0.0, 1.0) * track_h;
            let raw_h = (raw_bot - raw_top).max(1.0);
            let vis_h = raw_h.max(scroll_style.handle_min_length).min(track_h);
            let vis_mid = (raw_top + raw_bot) * 0.5;
            let vis_rect = Rect::from_x_y_ranges(
                full_bar_rect.x_range(),
                (vis_mid - vis_h * 0.5)..=(vis_mid + vis_h * 0.5),
            );
            let origin_pt = press_origin.unwrap_or(ptr_pos);
            let grab = *vst.bar_grab_offset.get_or_insert_with(|| {
                if vis_rect.contains(origin_pt) {
                    origin_pt.y - raw_top
                } else {
                    let max_top = (bar_rect.bottom() - raw_h).max(bar_rect.top());
                    let centered_top = (origin_pt.y - raw_h * 0.5).clamp(bar_rect.top(), max_top);
                    origin_pt.y - centered_top
                }
            });
            let next_y = egui::emath::remap(
                ptr_pos.y - grab,
                bar_rect.top()..=bar_rect.bottom(),
                0.0..=content_h,
            )
            .clamp(0.0, vst.last_max_y);
            override_y = Some(next_y);
            pace_scroll_now = (next_y - cur_y).abs() > 0.01;
            ui.ctx()
                .animate_bool_with_time(scroll_id.with((1usize, "bar_hover")), true, 0.0);
            ui.ctx().animate_bool_with_time(
                scroll_id.with((1usize, "is_hovering_outer_rect")),
                true,
                0.0,
            );
        } else {
            vst.bar_grab_offset = None;
            let mut drag_scroll_dy = 0.0_f32;
            if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                vst.vel_y = 0.0;
                vst.ema_vel_y = 0.0;
                vst.accum_dy = 0.0;
                vst.active_drag = false;
                let dy = latest_pos
                    .zip(press_origin)
                    .map_or_else(|| drag_resp.drag_delta().y, |(p, o)| p.y - o.y);
                vst.accum_dy += dy;
                if decidedly_dragging || vst.accum_dy.abs() >= VSCROLL_DRAG_THRESHOLD {
                    vst.active_drag = true;
                    drag_scroll_dy = -vst.accum_dy;
                }
            } else if drag_resp.dragged_by(egui::PointerButton::Primary) {
                let dy = drag_resp.drag_delta().y;
                if !vst.active_drag {
                    vst.accum_dy += dy;
                    if decidedly_dragging || vst.accum_dy.abs() >= VSCROLL_DRAG_THRESHOLD {
                        vst.active_drag = true;
                        drag_scroll_dy = -vst.accum_dy;
                    }
                } else {
                    drag_scroll_dy = -dy;
                }
            }

            if vst.active_drag {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                if drag_scroll_dy.abs() > 0.01 {
                    let inst = (drag_scroll_dy / dt).clamp(-VSCROLL_MAX_VEL, VSCROLL_MAX_VEL);
                    vst.ema_vel_y = if vst.ema_vel_y == 0.0 {
                        inst
                    } else {
                        vst.ema_vel_y * 0.55 + inst * 0.45
                    };
                    vst.last_move_time = now;
                }
            }

            if drag_resp.drag_stopped() {
                if vst.active_drag
                    && drag_resp.drag_stopped_by(egui::PointerButton::Primary)
                    && now - vst.last_move_time <= 0.075
                    && vst.ema_vel_y.abs() > VSCROLL_STOP_VEL * 3.0
                {
                    vst.vel_y = vst.ema_vel_y;
                }
                vst.active_drag = false;
                vst.accum_dy = 0.0;
                vst.ema_vel_y = 0.0;
            } else if vst.active_drag && !primary_down {
                vst.active_drag = false;
                vst.accum_dy = 0.0;
                vst.ema_vel_y = 0.0;
            }

            if !vst.active_drag && !primary_down && vst.vel_y.abs() > VSCROLL_STOP_VEL {
                let decay = (-dt * VSCROLL_COAST_FRICTION).exp();
                drag_scroll_dy += vst.vel_y * (1.0 - decay) / VSCROLL_COAST_FRICTION;
                vst.vel_y *= decay;
                if vst.vel_y.abs() <= VSCROLL_STOP_VEL {
                    vst.vel_y = 0.0;
                } else {
                    coast_animating = true;
                }
            } else if !vst.active_drag {
                vst.vel_y = 0.0;
            }

            if drag_scroll_dy.abs() > 0.001 {
                let next_y = if vst.last_max_y > 0.0 {
                    let unclamped = cur_y + drag_scroll_dy;
                    let clamped = unclamped.clamp(0.0, vst.last_max_y);
                    if (clamped - unclamped).abs() > 1e-3 {
                        vst.vel_y = 0.0;
                        coast_animating = false;
                    }
                    clamped
                } else {
                    (cur_y + drag_scroll_dy).max(0.0)
                };
                pace_scroll_now = (next_y - cur_y).abs() > 0.01;
                override_y = Some(next_y);
            }
        }
    } else if !reset_scroll {
        vst.active_drag = false;
        vst.accum_dy = 0.0;
        vst.vel_y = 0.0;
        vst.ema_vel_y = 0.0;
        vst.bar_grab_offset = None;
    }

    let outer_enclosing = ui.ctx().data_mut(|d| {
        let prev = d.get_temp::<Option<Id>>(enclosing_key).unwrap_or(None);
        d.insert_temp(enclosing_key, Some(scroll_id));
        vst.handoff_dy = 0.0;
        d.insert_temp(state_key, vst);
        prev
    });

    let mut scroll = egui::ScrollArea::vertical()
        .scroll_bar_rect(bar_rect)
        .id_salt(id_salt)
        .drag_to_scroll(false)
        .auto_shrink([false, false]);
    if let Some(y) = override_y {
        scroll = scroll.vertical_scroll_offset(y);
    }

    let mut scroll_out = scroll.show_viewport(ui, |ui, viewport| {
        run_in_vertical_scroll_scope(ui, scroll_id, viewport.min.y, add_contents);
    });
    debug_assert_eq!(scroll_id, scroll_out.id);

    let max_y = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
    if max_y > 0.5 {
        // Snap scrollbar show-factor to 1.0 immediately so Pass 1+ never shrinks into the 4px resize border.
        ui.ctx()
            .animate_bool_with_time(scroll_out.id.with("v"), true, 0.0);
    }
    let native_bar_dragged = ui.ctx().dragged_id() == Some(scroll_out.id.with(1usize));
    if native_bar_dragged {
        pace_scroll_now = true;
    }

    ui.ctx().data_mut(|d| {
        d.insert_temp(enclosing_key, outer_enclosing);
        let mut post_vst = d.get_temp::<VScrollDragState>(state_key).unwrap_or(vst);
        post_vst.last_max_y = max_y;
        post_vst.last_content_h = scroll_out.content_size.y;
        post_vst.last_inner_h = scroll_out.inner_rect.height();
        if native_bar_dragged {
            post_vst.vel_y = 0.0;
        }
        if post_vst.handoff_dy.abs() > 0.001 {
            let next_y = (scroll_out.state.offset.y + post_vst.handoff_dy).clamp(0.0, max_y);
            post_vst.handoff_dy = 0.0;
            if (next_y - scroll_out.state.offset.y).abs() > 0.001 {
                scroll_out.state.offset.y = next_y;
                pace_scroll_now = true;
            }
        } else if let Some(y) = override_y {
            let clamped = y.clamp(0.0, max_y);
            if (clamped - scroll_out.state.offset.y).abs() > 0.001 {
                scroll_out.state.offset.y = clamped;
            }
        }
        d.insert_temp(state_key, post_vst);
    });

    // Persist any handoff/override offset adjustment back into egui's ScrollArea State.
    if pace_scroll_now || override_y.is_some() {
        scroll_out.state.store(ui.ctx(), scroll_out.id);
    }
    if pace_scroll_now || coast_animating {
        crate::ui::classic::shelf::mark_active(ui.ctx());
    }
    if coast_animating {
        ui.ctx().request_repaint();
    }

    scroll_out
}

/// Preload margin for lazy artwork fetching (~1 card width horizontally, modest vertical margin).
pub const ARTWORK_PRELOAD_MARGIN_X: f32 = 180.0;
pub const ARTWORK_PRELOAD_MARGIN_Y: f32 = 120.0;

/// Returns `true` when `rect` is within the visible clip rect plus the small preload margin.
/// Guards against inverted/empty clip rects (e.g. horizontal shelves below the vertical fold).
pub fn is_artwork_rect_visible(ui: &Ui, rect: Rect) -> bool {
    let clip = ui.clip_rect();
    if !clip.is_positive() {
        return false;
    }
    clip.expand2(vec2(ARTWORK_PRELOAD_MARGIN_X, ARTWORK_PRELOAD_MARGIN_Y))
        .intersects(rect)
}

/// Renders rounded artwork with custom UV crop (or a tonal monogram / vector music note placeholder).
#[allow(clippy::too_many_arguments)]
pub fn paint_artwork_thumb_uv(
    ui: &mut Ui,
    cache: &mut ArtworkCache,
    url: Option<&str>,
    fallback_char: Option<char>,
    size: Vec2,
    rounding: CornerRadius,
    theme: &BongTheme,
    uv: Rect,
) -> Rect {
    let (rect, _) = ui.allocate_exact_size(size, Sense::empty());
    paint_artwork_thumb_at(ui, cache, url, fallback_char, rect, rounding, theme, uv);
    rect
}

/// Paints rounded artwork directly into a pre-computed `rect` with custom UV crop.
#[allow(clippy::too_many_arguments)]
pub fn paint_artwork_thumb_at(
    ui: &mut Ui,
    cache: &mut ArtworkCache,
    url: Option<&str>,
    fallback_char: Option<char>,
    rect: Rect,
    rounding: CornerRadius,
    theme: &BongTheme,
    uv: Rect,
) {
    let can_fetch = is_artwork_rect_visible(ui, rect);
    let tex_id = url.and_then(|u| {
        if can_fetch {
            cache.get_or_request(ui.ctx(), u)
        } else {
            cache.get_cached_peek(u)
        }
    });
    if let Some(id) = tex_id {
        egui::Image::from_texture(egui::load::SizedTexture::new(id, rect.size()))
            .uv(uv)
            .corner_radius(rounding)
            .paint_at(ui, rect);
    } else {
        ui.painter()
            .rect_filled(rect, rounding, theme.surface_container_high);
        if let Some(ch) = fallback_char.filter(|c| !c.is_whitespace()) {
            let glyph: String = ch.to_uppercase().collect();
            let font_sz = (rect.height() * 0.40).clamp(13.0, 26.0);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                glyph,
                theme.display(font_sz),
                theme.on_surface_variant,
            );
        } else {
            icons::paint_music_note_icon(
                ui.painter(),
                rect.center(),
                rect.height() * 0.44,
                theme.on_surface_variant,
            );
        }
    }
}

/// Renders rounded artwork (or a tonal monogram / vector music note placeholder while loading).
pub fn paint_artwork_thumb(
    ui: &mut Ui,
    cache: &mut ArtworkCache,
    url: Option<&str>,
    fallback_char: Option<char>,
    size: Vec2,
    rounding: CornerRadius,
    theme: &BongTheme,
) -> Rect {
    paint_artwork_thumb_uv(
        ui,
        cache,
        url,
        fallback_char,
        size,
        rounding,
        theme,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
    )
}

/// Renders a circular artist avatar, falling back to a dark tonal circle and vector silhouette.
pub fn paint_avatar(
    ui: &mut Ui,
    cache: &mut ArtworkCache,
    url: Option<&str>,
    size: f32,
    theme: &BongTheme,
) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::empty());
    let real_url = url
        .map(str::trim)
        .filter(|u| !u.is_empty() && !is_default_avatar_url(u));
    let can_fetch = is_artwork_rect_visible(ui, rect);
    if let Some(u) = real_url {
        let tex_id = if can_fetch {
            cache.get_or_request(ui.ctx(), u)
        } else {
            cache.get_cached_peek(u)
        };
        if let Some(id) = tex_id {
            egui::Image::from_texture(egui::load::SizedTexture::new(id, vec2(size, size)))
                .corner_radius(CornerRadius::same((size * 0.5).round() as u8))
                .paint_at(ui, rect);
            return rect;
        }
    }
    ui.painter()
        .circle_filled(rect.center(), size * 0.5, theme.surface_container_high);
    icons::paint_user_silhouette_icon(ui.painter(), rect.center(), size, theme.on_surface_variant);
    rect
}

pub fn clickable_artist_label_colored(
    ui: &mut Ui,
    theme: &BongTheme,
    artist: &str,
    font_size: f32,
    rest_color: Color32,
) -> egui::Response {
    let max_w = ui.available_width().max(24.0);
    let clean_artist = collapse_line_breaks(artist);
    let font_id = theme.body_font(font_size);
    let line_h = ui
        .fonts(|f| f.row_height(&font_id))
        .max(font_size + 2.0)
        .ceil();
    if clean_artist.trim().is_empty() {
        return ui.allocate_exact_size(vec2(0.0, line_h), Sense::empty()).1;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(
        clean_artist.into_owned(),
        font_id,
        rest_color,
    );
    job.wrap = egui::text::TextWrapping {
        max_width: max_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = ui.painter().layout_job(job);
    let size = vec2(galley.size().x.min(max_w), line_h);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let color = if hovered {
        theme.on_surface
    } else {
        rest_color
    };
    ui.painter().galley(
        pos2(rect.left(), rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
    if hovered {
        let y = (rect.bottom() - 1.0).min(rect.center().y + font_size * 0.55);
        ui.painter().line_segment(
            [pos2(rect.left(), y), pos2(rect.right(), y)],
            Stroke::new(1.0_f32, theme.on_surface.gamma_multiply(0.75)),
        );
    }
    resp
}

pub fn clickable_artist_label(
    ui: &mut Ui,
    theme: &BongTheme,
    artist: &str,
    font_size: f32,
) -> egui::Response {
    clickable_artist_label_colored(ui, theme, artist, font_size, theme.on_surface_variant)
}

pub fn format_compact_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub fn empty_box(ui: &mut Ui, theme: &BongTheme, msg: &str) {
    Frame::new()
        .fill(theme.panel_fill(theme.surface_container_low))
        .corner_radius(CornerRadius::same(16))
        .stroke(Stroke::NONE)
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(msg)
                        .font(theme.body_font(13.5))
                        .color(theme.on_surface_variant),
                );
            });
        });
}

pub fn render_error_banner(
    ui: &mut Ui,
    theme: &BongTheme,
    error_msg: Option<&str>,
    has_dismissable_error: bool,
    actions: &mut ViewsActions,
) {
    if let Some(err) = error_msg {
        ui.add_space(6.0);
        Frame::new()
            .fill(theme.error_container)
            .corner_radius(CornerRadius::same(12))
            .stroke(Stroke::NONE)
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{}: {err}", theme.tr("Lỗi", "Error")))
                                .font(theme.body_font(13.0))
                                .color(theme.error),
                        );
                        if has_dismissable_error
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(theme.tr("Đóng", "Dismiss"))
                                            .font(theme.medium(12.0))
                                            .color(theme.error),
                                    )
                                    .fill(theme.surface_container_high)
                                    .stroke(egui::Stroke::NONE)
                                    .corner_radius(egui::CornerRadius::same(10)),
                                )
                                .clicked()
                        {
                            actions.clear_error = true;
                        }
                    });
                });
            });
    }
}

fn active_row_menu_id(ctx: &egui::Context) -> Option<Id> {
    ctx.memory(|m| m.data.get_temp::<Option<Id>>(Id::new(ROW_MENU_MEMORY_KEY)).flatten())
}

pub(crate) fn close_active_row_menu(ctx: &egui::Context) {
    set_active_row_menu_id(ctx, None);
}

pub(crate) fn is_row_menu_open(ctx: &egui::Context, id: Id) -> bool {
    active_row_menu_id(ctx) == Some(id)
}

fn set_active_row_menu_id(ctx: &egui::Context, id: Option<Id>) {
    ctx.memory_mut(|m| m.data.insert_temp(Id::new(ROW_MENU_MEMORY_KEY), id));
}

#[cfg(test)]
#[allow(clippy::too_many_arguments, dead_code)]
pub fn render_track_context_menu_button(
    ui: &mut Ui,
    theme: &BongTheme,
    menu_id: Id,
    visible: bool,
    button_size: Vec2,
    icon_size: f32,
) -> (bool, bool, bool, bool, bool) {
    let (pn, enq, copy, open, interacted, _) = render_track_context_menu_button_tinted_with_download(
        ui,
        theme,
        menu_id,
        visible,
        button_size,
        icon_size,
        None,
        TrackDownloadStatus::NotDownloaded,
    );
    (pn, enq, copy, open, interacted)
}

#[allow(clippy::too_many_arguments)]
pub fn render_track_context_menu_button_with_download(
    ui: &mut Ui,
    theme: &BongTheme,
    menu_id: Id,
    visible: bool,
    button_size: Vec2,
    icon_size: f32,
    download_status: TrackDownloadStatus,
) -> (bool, bool, bool, bool, bool, Option<DownloadMenuAction>) {
    render_track_context_menu_button_tinted_with_download(
        ui,
        theme,
        menu_id,
        visible,
        button_size,
        icon_size,
        None,
        download_status,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments, dead_code)]
pub fn render_track_context_menu_button_tinted(
    ui: &mut Ui,
    theme: &BongTheme,
    menu_id: Id,
    visible: bool,
    button_size: Vec2,
    icon_size: f32,
    fg_override: Option<Color32>,
) -> (bool, bool, bool, bool, bool) {
    let (pn, enq, copy, open, interacted, _) = render_track_context_menu_button_tinted_with_download(
        ui,
        theme,
        menu_id,
        visible,
        button_size,
        icon_size,
        fg_override,
        TrackDownloadStatus::NotDownloaded,
    );
    (pn, enq, copy, open, interacted)
}

#[allow(clippy::too_many_arguments)]
pub fn render_track_context_menu_button_tinted_with_download(
    ui: &mut Ui,
    theme: &BongTheme,
    menu_id: Id,
    visible: bool,
    button_size: Vec2,
    icon_size: f32,
    fg_override: Option<Color32>,
    download_status: TrackDownloadStatus,
) -> (bool, bool, bool, bool, bool, Option<DownloadMenuAction>) {
    let mut play_next_clicked = false;
    let mut enqueue_clicked = false;
    let mut copy_url_clicked = false;
    let mut download_action = None;

    let menu_open = active_row_menu_id(ui.ctx()) == Some(menu_id);
    let show_btn = visible || menu_open;

    let (more_rect, more_resp) = ui.allocate_exact_size(
        button_size,
        if show_btn {
            Sense::click()
        } else {
            Sense::empty()
        },
    );

    let mut btn_interacted = false;
    if show_btn {
        let hovered = more_resp.hovered();
        if hovered {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if hovered || menu_open {
            ui.painter().rect_filled(
                more_rect,
                CornerRadius::same((button_size.y * 0.5).round() as u8),
                theme.surface_container_high,
            );
        }
        let fg = if let Some(col) = fg_override {
            col
        } else if hovered || menu_open {
            theme.on_surface
        } else {
            theme.on_surface_variant
        };
        icons::paint_more_vert_icon(ui.painter(), more_rect.center(), icon_size, fg);

        if more_resp.clicked() {
            set_active_row_menu_id(ui.ctx(), if menu_open { None } else { Some(menu_id) });
        }
        if more_resp.clicked() || more_resp.is_pointer_button_down_on() || hovered {
            btn_interacted = true;
        }
    }

    let is_open_now = active_row_menu_id(ui.ctx()) == Some(menu_id);
    if is_open_now {
        btn_interacted = true;
        let menu_w = 196.0_f32;
        let downloaded = matches!(download_status, TrackDownloadStatus::Downloaded);
        let approx_h = if downloaded { 182.0_f32 } else { 148.0_f32 };
        let screen = ui.ctx().screen_rect();
        let x = (more_rect.right() - menu_w)
            .clamp(screen.left() + 8.0, (screen.right() - menu_w - 8.0).max(screen.left() + 8.0));
        let y = if more_rect.bottom() + 4.0 + approx_h > screen.bottom() - 8.0 {
            (more_rect.top() - 4.0 - approx_h).max(screen.top() + 8.0)
        } else {
            more_rect.bottom() + 4.0
        };

        let mut close_menu = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let area_resp = egui::Area::new(menu_id.with("popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(x, y))
            .show(ui.ctx(), |ui| {
        Frame::new()
            .fill(theme.menu_fill())
            .corner_radius(CornerRadius::same(theme.classic.menu_radius))
            .stroke(theme.menu_stroke())
                    .shadow(if theme.is_light {
                        egui::epaint::Shadow {
                            offset: [0, 6],
                            blur: 18,
                            spread: 0,
                            color: unorm_black(0.14),
                        }
                    } else {
                        egui::epaint::Shadow::NONE
                    })
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width(menu_w - 12.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let (dl_label, dl_action) = download_menu_item(download_status, theme.lang);
                        let mut items = vec![
                            theme.tr("Phát tiếp theo", "Play next"),
                            theme.tr("Thêm vào hàng đợi", "Add to queue"),
                            theme.tr("Sao chép liên kết", "Copy link"),
                            dl_label,
                        ];
                        if downloaded {
                            items.push(reveal_menu_label(theme.lang));
                        }
                        for (idx, label) in items.iter().enumerate() {
                            let item_w = ui.available_width();
                            let (item_rect, item_resp) =
                                ui.allocate_exact_size(vec2(item_w, 32.0), Sense::click());
                            let item_hov = item_resp.hovered();
                            if item_hov {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let mh = anim_bool_timed(
                                ui.ctx(),
                                item_resp.id.with("mh"),
                                item_hov,
                                theme.scaled_anim_secs(0.12),
                            );
                            if mh > 0.004 {
                                ui.painter().rect_filled(
                                    item_rect,
                                    CornerRadius::same(8),
                                    unorm_ink(theme.is_light, theme.classic.menu_look.hover_alpha * mh),
                                );
                            }
                            let slide = theme.classic.menu_look.item_slide * mh;
                            let fg = if idx == 3 && matches!(dl_action, DownloadMenuAction::Remove) {
                                theme.error
                            } else {
                                theme.on_surface
                            };
                            ui.painter().text(
                                pos2(item_rect.left() + 10.0 + slide, item_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                *label,
                                theme.medium(13.0),
                                fg,
                            );
                            if item_resp.clicked() {
                                match idx {
                                    0 => play_next_clicked = true,
                                    1 => enqueue_clicked = true,
                                    2 => copy_url_clicked = true,
                                    4 => download_action = Some(DownloadMenuAction::Reveal),
                                    _ => download_action = Some(dl_action),
                                }
                                close_menu = true;
                            }
                        }
                    });
            });

        let popup_rect = area_resp.response.rect;
        if !close_menu {
            let outside_press = ui.input(|i| {
                let pressed = i.pointer.primary_pressed() || i.pointer.secondary_pressed();
                pressed
                    && i.pointer.interact_pos().is_some_and(|p| {
                        !popup_rect.contains(p) && !more_rect.contains(p)
                    })
            });
            if outside_press {
                close_menu = true;
            }
        }
        if close_menu {
            set_active_row_menu_id(ui.ctx(), None);
        }
    }

    (
        play_next_clicked,
        enqueue_clicked,
        copy_url_clicked,
        is_open_now,
        btn_interacted,
        download_action,
    )
}

pub(crate) fn row_pill_rect(row_rect: Rect) -> Rect {
    row_rect
}

pub(crate) fn scaled_row_rect(row_rect: Rect, hover_scale: f32, hover_t: f32) -> Rect {
    let s = (hover_scale - 1.0).max(0.0);
    if s <= 0.0005 {
        return row_rect;
    }
    let t = hover_t.clamp(0.0, 1.0);
    let pad_x = (row_rect.width() * s * 0.5).clamp(3.0, 5.0);
    let inset_x = pad_x * (1.0 - t);
    let dy = (row_rect.height() * s * 0.5).clamp(1.0, 2.0) * t;
    Rect::from_min_max(
        pos2(row_rect.left() + inset_x, row_rect.top() - dy),
        pos2(
            (row_rect.right() - inset_x).max(row_rect.left() + inset_x + 1.0),
            row_rect.bottom() + dy,
        ),
    )
}

pub fn row_pill_fill_for_theme_with_look(
    theme: &BongTheme,
    look: RowLook,
    is_current: bool,
    hover_t: f32,
) -> Option<Color32> {
    let hover_t = hover_t.clamp(0.0, 1.0);
    let alpha = if is_current {
        (look.current_alpha + look.hover_alpha * 0.65 * hover_t).clamp(0.0, 0.25)
    } else if hover_t > 0.0 {
        (look.hover_alpha * hover_t).clamp(0.0, 0.25)
    } else {
        0.0
    };
    (alpha > 0.004).then(|| unorm_ink(theme.is_light, alpha))
}

#[cfg(test)]
pub fn row_pill_fill_for_theme(
    theme: &BongTheme,
    is_current: bool,
    hover_t: f32,
) -> Option<Color32> {
    row_pill_fill_for_theme_with_look(theme, theme.classic.row_look, is_current, hover_t)
}

/// Concentric corners: a card's outer radius is its cover's radius plus the padding between.
pub fn concentric_outer(inner: u8, padding: f32) -> u8 {
    (f32::from(inner) + padding).round().clamp(0.0, 255.0) as u8
}

/// Scrollbar track for a vertical `ScrollArea` filling `ui`'s free space, kept below the
/// window-controls notch (the scrollbar then never runs under the top-right buttons).
pub fn scrollbar_rect_below_notch(ui: &Ui) -> Rect {
    let area = ui.available_rect_before_wrap();
    let top = chrome::scrollbar_clear_top(area.top(), ui.ctx().screen_rect().top());
    Rect::from_min_max(pos2(area.left(), top.min(area.bottom())), area.max)
}

/// Last frame the playing bars were drawn on (frame pacing reads it).
pub fn equalizer_id() -> Id {
    Id::new("equalizer_frame")
}

/// Whether the playing bars were on screen last frame.
pub fn equalizer_shown(ctx: &egui::Context) -> bool {
    let now = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<u64>(equalizer_id()))
        .is_some_and(|f| f + 1 >= now)
}

fn mark_equalizer_shown(ctx: &egui::Context) {
    let now = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(equalizer_id(), now));
}

pub fn skeleton_id() -> Id {
    Id::new("skeleton_frame")
}

pub fn skeleton_shown(ctx: &egui::Context) -> bool {
    let now = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<u64>(skeleton_id()))
        .is_some_and(|f| f + 1 >= now)
}

/// Paints `ytm-rs` 1:1 row thumbnail overlay.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_row_thumb_overlay(
    ui: &Ui,
    eq_id: Id,
    art_rect: Rect,
    rounding: CornerRadius,
    is_active: bool,
    is_playing: bool,
    hovered: bool,
    hover_dim: f32,
) {
    let opacity = ui.opacity();
    if is_active {
        ui.painter().rect_filled(
            art_rect,
            rounding,
            unorm_black(0.45).gamma_multiply(opacity),
        );
        let eq_rect = art_rect.shrink(10.0);
        if ui.is_rect_visible(eq_rect) && opacity > 0.001 {
            mark_equalizer_shown(ui.ctx());
            icons::paint_equalizer_bars(ui, eq_id, eq_rect, is_playing);
        }
    } else if hovered {
        ui.painter().rect_filled(
            art_rect,
            rounding,
            unorm_black(hover_dim).gamma_multiply(opacity),
        );
        icons::paint_play_triangle(
            ui.painter(),
            art_rect.center(),
            7.0,
            unorm_white(1.0).gamma_multiply(opacity),
        );
    }
}

pub(crate) fn current_bar_color(theme: &BongTheme) -> Color32 {
    if theme.classic.id == PresetId::BetterYtm {
        if theme.is_light {
            theme.on_surface
        } else {
            Color32::WHITE
        }
    } else {
        theme.primary
    }
}

pub(crate) fn paint_current_row_left_bar(
    painter: &egui::Painter,
    row_rect: Rect,
    bar_px: f32,
    color: Color32,
    opacity: f32,
) {
    if bar_px <= 0.0 {
        return;
    }
    let bar_rect = Rect::from_min_size(row_rect.min, vec2(bar_px, row_rect.height()));
    let r = (bar_px * 0.5).round().clamp(1.0, 255.0) as u8;
    painter.rect_filled(bar_rect, CornerRadius::same(r), color.gamma_multiply(opacity));
}

#[allow(clippy::too_many_arguments)]
fn render_track_row_core(
    ui: &mut Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl Hash,
    title: &str,
    artist: &str,
    duration_ms: u64,
    artwork_url: Option<&str>,
    is_active: bool,
    is_playing: bool,
    is_liked: bool,
    row_width: f32,
    row_height: f32,
    art_dim: f32,
    show_duration: bool,
    download_status: TrackDownloadStatus,
) -> TrackRowOutcome {
    let base_id = ui.make_persistent_id(id_salt);
    let heart_salt = base_id.with("heart");
    let menu_id = base_id.with("menu");

    let (row_rect, row_resp) = ui.allocate_exact_size(vec2(row_width, row_height), Sense::click());
    if !ui.is_rect_visible(row_rect) {
        return TrackRowOutcome::default();
    }
    let menu_open = active_row_menu_id(ui.ctx()) == Some(menu_id);
    let dragging = is_pointer_dragging(ui);
    let pointer_in = !dragging && ui.rect_contains_pointer(row_rect);
    if pointer_in {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let look = theme.classic.row_look;
    let hover_t = row_hover_t(
        ui,
        base_id.with("hov"),
        pointer_in || menu_open,
        theme.scaled_anim_secs(0.10),
    );
    let rounding = CornerRadius::same(look.radius);
    let pill_rect = scaled_row_rect(row_pill_rect(row_rect), look.hover_scale, hover_t);
    if let Some(fill) = row_pill_fill_for_theme_with_look(theme, look, is_active, hover_t) {
        ui.painter()
            .rect_filled(pill_rect, rounding, fill.gamma_multiply(ui.opacity()));
    }
    if is_active && look.current_bar_px > 0.0 {
        paint_current_row_left_bar(
            ui.painter(),
            pill_rect,
            look.current_bar_px,
            current_bar_color(theme),
            ui.opacity(),
        );
    }

    let mut artist_clicked = false;
    let mut like_clicked = false;
    let mut secondary_interacted = false;

    let cy = pill_rect.center().y;
    let pad_x = 12.0_f32;
    let thumb_rounding = CornerRadius::same(theme.classic.thumb_radius);
    let thumb_grow = if look.hover_scale > 1.001 {
        art_dim * (look.hover_scale - 1.0) * 0.6 * hover_t
    } else {
        0.0
    };
    let art_slot = Rect::from_min_size(
        pos2(pill_rect.left() + pad_x, cy - art_dim * 0.5),
        vec2(art_dim, art_dim),
    );
    let art_rect = art_slot.expand(thumb_grow);
    paint_artwork_thumb_at(
        ui,
        artwork,
        artwork_url,
        title.chars().next(),
        art_rect,
        thumb_rounding,
        theme,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
    );
    paint_row_thumb_overlay(
        ui,
        base_id.with("eq"),
        art_rect,
        thumb_rounding,
        is_active,
        is_playing,
        pointer_in,
        look.image_dim,
    );

    let has_dl_badge = !matches!(download_status, TrackDownloadStatus::NotDownloaded);
    let right_controls_w = match (show_duration, has_dl_badge) {
        (true, true) => 136.0,
        (true, false) => 118.0,
        (false, true) => 84.0,
        (false, false) => 66.0,
    };
    let right_rect = Rect::from_min_max(
        pos2(
            (pill_rect.right() - pad_x - right_controls_w).max(art_rect.right() + 14.0),
            pill_rect.top(),
        ),
        pos2(pill_rect.right() - pad_x, pill_rect.bottom()),
    );

    let text_x = art_rect.right() + 14.0;
    let text_w = (right_rect.left() - text_x - 8.0).max(48.0);
    let title_color = if is_active {
        let cover_acc = artwork_url.and_then(|u| artwork.accent_color(u));
        theme.active_row_title_color(cover_acc)
    } else {
        theme.on_surface
    };

    let title_font = if is_active {
        theme.bold(14.5)
    } else {
        theme.semibold(14.5)
    };
    let mut title_job = egui::text::LayoutJob::simple_singleline(
        title.to_owned(),
        title_font,
        title_color,
    );
    title_job.wrap = egui::text::TextWrapping {
        max_width: text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let title_galley = ui.painter().layout_job(title_job);
    ui.painter()
        .galley(pos2(text_x, cy - 18.0), title_galley, title_color);

    if !artist.trim().is_empty() {
        let mut artist_job = egui::text::LayoutJob::simple_singleline(
            artist.to_owned(),
            theme.body_font(13.0),
            theme.on_surface_variant,
        );
        artist_job.wrap = egui::text::TextWrapping {
            max_width: text_w,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        let artist_galley = ui.painter().layout_job(artist_job);
        let artist_sz = vec2(
            artist_galley.size().x.min(text_w).max(1.0),
            artist_galley.size().y.max(15.0),
        );
        let artist_rect = Rect::from_min_size(pos2(text_x, cy + 2.0), artist_sz);
        let artist_resp = ui.interact(artist_rect, base_id.with("artist"), Sense::click());
        let artist_hovered = !dragging && ui.rect_contains_pointer(artist_rect);
        if artist_hovered {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let artist_fg = if artist_hovered {
            theme.on_surface
        } else {
            theme.on_surface_variant
        };
        ui.painter()
            .galley(pos2(text_x, cy + 2.0), artist_galley, artist_fg);
        if artist_hovered {
            let ul_y = (artist_rect.bottom() - 1.0).min(cy + 16.0);
            ui.painter().line_segment(
                [pos2(artist_rect.left(), ul_y), pos2(artist_rect.right(), ul_y)],
                Stroke::new(1.0_f32, theme.on_surface.gamma_multiply(0.75)),
            );
        }
        if artist_resp.clicked() {
            artist_clicked = true;
            secondary_interacted = true;
        } else if artist_hovered || artist_resp.is_pointer_button_down_on() {
            secondary_interacted = true;
        }
    }

    let (play_next_clicked, enqueue_clicked, copy_url_clicked, download_action) = {
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(right_rect)
                .layout(Layout::right_to_left(Align::Center)),
        );
        let ui = &mut child;
        ui.spacing_mut().item_spacing.x = 4.0;
        let (pn, enq, copy, _, menu_interacted, dl_act) =
            render_track_context_menu_button_with_download(
                ui,
                theme,
                menu_id,
                pointer_in,
                vec2(28.0, 28.0),
                18.0,
                download_status,
            );
        if menu_interacted {
            secondary_interacted = true;
        }

        let show_heart = pointer_in || is_liked || menu_open;
        if show_heart {
            let (heart_act, heart_resp) = icons::borderless_heart_button(
                ui,
                heart_salt,
                is_liked,
                vec2(28.0, 28.0),
                18.0,
                theme,
            );
            if matches!(heart_act, HeartAction::Like | HeartAction::Unlike) {
                like_clicked = true;
            }
            if heart_resp.clicked()
                || heart_resp.is_pointer_button_down_on()
                || heart_resp.hovered()
            {
                secondary_interacted = true;
            }
        } else {
            ui.allocate_exact_size(vec2(28.0, 28.0), Sense::empty());
        }

        if show_duration {
            ui.add(
                egui::Label::new(
                    RichText::new(format_duration_ms(duration_ms))
                        .font(theme.regular(12.0))
                        .color(theme.text_faint),
                )
                .selectable(false),
            );
        }
        paint_download_status_badge(ui, download_status, theme);
        (pn, enq, copy, dl_act)
    };

    TrackRowOutcome {
        row_clicked: !secondary_interacted && row_resp.clicked(),
        artist_clicked,
        play_next_clicked,
        enqueue_clicked,
        copy_url_clicked,
        like_clicked,
        download_action,
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn render_clickable_track_row(
    ui: &mut Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl Hash,
    title: &str,
    artist: &str,
    duration_ms: u64,
    artwork_url: Option<&str>,
    is_active: bool,
    is_playing: bool,
    is_liked: bool,
) -> TrackRowOutcome {
    render_clickable_track_row_with_status(
        ui,
        theme,
        artwork,
        id_salt,
        title,
        artist,
        duration_ms,
        artwork_url,
        is_active,
        is_playing,
        is_liked,
        TrackDownloadStatus::NotDownloaded,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_clickable_track_row_with_status(
    ui: &mut Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl Hash,
    title: &str,
    artist: &str,
    duration_ms: u64,
    artwork_url: Option<&str>,
    is_active: bool,
    is_playing: bool,
    is_liked: bool,
    download_status: TrackDownloadStatus,
) -> TrackRowOutcome {
    let row_w = ui.available_width();
    render_track_row_core(
        ui,
        theme,
        artwork,
        id_salt,
        title,
        artist,
        duration_ms,
        artwork_url,
        is_active,
        is_playing,
        is_liked,
        row_w,
        theme.classic.row_look.height,
        TRACK_THUMB_PX,
        true,
        download_status,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_compact_track_tile(
    ui: &mut Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl Hash,
    track: &Track,
    width: f32,
    is_active: bool,
    is_playing: bool,
    is_liked: bool,
) -> TrackRowOutcome {
    let download_status = frame_download_status(ui.ctx(), track.id);
    render_track_row_core(
        ui,
        theme,
        artwork,
        id_salt,
        &track.title,
        &track.artist,
        track.duration_ms,
        track.artwork_url.as_deref(),
        is_active,
        is_playing,
        is_liked,
        width,
        theme.classic.row_look.height,
        TRACK_THUMB_PX,
        false,
        download_status,
    )
}

pub fn apply_download_menu_action(
    action: Option<DownloadMenuAction>,
    track: &Track,
    actions: &mut ViewsActions,
) {
    match action {
        Some(DownloadMenuAction::Download) => actions.download_track = Some(track.clone()),
        Some(DownloadMenuAction::Cancel) => actions.cancel_download = Some(track.id),
        Some(DownloadMenuAction::Remove) => actions.remove_download = Some(track.id),
        Some(DownloadMenuAction::Reveal) => actions.reveal_download = Some(track.id),
        None => {}
    }
}

pub fn apply_track_row_outcome(
    outcome: TrackRowOutcome,
    track: &Track,
    queue_tracks: &[Track],
    idx: usize,
    actions: &mut ViewsActions,
) {
    if outcome.artist_clicked {
        actions.open_artist_by_name = Some((track.artist.clone(), track.permalink_url.clone()));
    }
    if outcome.play_next_clicked {
        actions.play_next = Some(track.clone());
    }
    if outcome.enqueue_clicked {
        actions.enqueue = Some(track.clone());
    }
    if outcome.copy_url_clicked {
        actions.copy_url = Some(track.permalink_url.clone());
    }
    if outcome.like_clicked {
        actions.toggle_like = Some(track.clone());
    }
    apply_download_menu_action(outcome.download_action, track, actions);
    if outcome.row_clicked {
        actions.set_queue_and_play = Some((queue_tracks.to_vec(), idx));
    }
}

pub fn visible_rows_range(
    total: usize,
    origin_y: f32,
    stride: f32,
    clip_rect: Rect,
) -> (usize, usize) {
    if total == 0 || stride <= 0.0 {
        return (0, 0);
    }
    let overscan = 2usize;
    let rel_top = (clip_rect.top() - origin_y).max(0.0);
    let rel_bot = (clip_rect.bottom() - origin_y).max(0.0);
    let first = ((rel_top / stride).floor() as usize)
        .saturating_sub(overscan)
        .min(total);
    let last = (((rel_bot / stride).ceil() as usize) + overscan).min(total);
    (first, last.max(first))
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn render_track_rows_slice(
    ui: &mut Ui,
    theme: &BongTheme,
    rows: &[Track],
    queue_tracks: &[Track],
    index_offset: usize,
    active_id: Option<u64>,
    is_playing: bool,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    group_key: &str,
    actions: &mut ViewsActions,
) {
    render_track_rows_slice_draggable(
        ui,
        theme,
        rows,
        queue_tracks,
        index_offset,
        active_id,
        is_playing,
        liked_ids,
        artwork,
        group_key,
        None,
        actions,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn render_track_rows_slice_draggable(
    ui: &mut Ui,
    theme: &BongTheme,
    rows: &[Track],
    queue_tracks: &[Track],
    index_offset: usize,
    active_id: Option<u64>,
    is_playing: bool,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    group_key: &str,
    mut row_drag: Option<&mut Option<RowDrag>>,
    actions: &mut ViewsActions,
) {
    if rows.is_empty() {
        return;
    }
    ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
    let row_h = theme.classic.row_look.height;
    let stride = row_h + TRACK_ROW_GAP;
    let list_id = Id::new(("bong_track_rows_drag", group_key));
    let (first, last) = visible_rows_range(rows.len(), ui.cursor().min.y, stride, ui.clip_rect());

    if first > 0 {
        let top_h = (first as f32 * stride - TRACK_ROW_GAP).max(0.0);
        ui.allocate_space(vec2(ui.available_width().max(1.0), top_h));
    }

    const ROW_ARRIVE_CHUNK: usize = 6;
    for (local_idx, track) in rows.iter().enumerate().take(last).skip(first) {
        let queue_idx = index_offset + local_idx;
        let chunk_since = arrive::group(ui, ("track_list", group_key, local_idx / ROW_ARRIVE_CHUNK));
        arrive::item(ui, chunk_since, local_idx % ROW_ARRIVE_CHUNK, arrive::RISE, |ui| {
            let prev_op = ui.opacity();
            if let Some(drag) = row_drag.as_deref_mut() {
                row_drag::grip(ui, drag, list_id, queue_idx, track, row_h);
            }
            let is_active = active_id == Some(track.id);
            let is_liked = liked_ids.contains(&track.id);
            let dl_status = frame_download_status(ui.ctx(), track.id);
            let outcome = render_clickable_track_row_with_status(
                ui,
                theme,
                artwork,
                ("track_list_row", group_key, queue_idx, track.id),
                &track.title,
                &track.artist,
                track.duration_ms,
                track.artwork_url.as_deref(),
                is_active,
                is_playing,
                is_liked,
                dl_status,
            );
            ui.set_opacity(prev_op);
            apply_track_row_outcome(outcome, track, queue_tracks, queue_idx, actions);
        });
    }

    if last < rows.len() {
        let rem = rows.len() - last;
        let bot_h = (rem as f32 * stride - TRACK_ROW_GAP).max(0.0);
        ui.allocate_space(vec2(ui.available_width().max(1.0), bot_h));
    }
    if let Some(drag) = row_drag {
        row_drag::carry(ui, drag, list_id, theme, artwork);
    }
}

/// Shared circular `18x18px` M3E-style check button (zero icon) for `Auto-Vibe` rows.
pub fn paint_circular_check(
    ui: &Ui,
    id: Id,
    center: Pos2,
    checked: bool,
    theme: &BongTheme,
) {
    let t = anim_bool_timed(
        ui.ctx(),
        id.with("chk"),
        checked,
        theme.scaled_anim_secs(0.14),
    );
    if 1.0 - t > 0.01 {
        ui.painter().circle_stroke(
            center,
            8.25,
            Stroke::new(1.5_f32, unorm_ink(theme.is_light, 0.28 * (1.0 - t))),
        );
    }
    if t > 0.01 {
        ui.painter()
            .circle_filled(center, 9.0, theme.primary.gamma_multiply(t));
        let pts = vec![
            center + vec2(-3.8, 0.2),
            center + vec2(-1.1, 3.0),
            center + vec2(4.0, -2.8),
        ];
        ui.painter().add(PathShape::line(
            pts,
            PathStroke::new(1.7_f32, theme.on_primary.gamma_multiply(t)),
        ));
    }
}

/// Shared clean `"Auto-Vibe"` row (zero icon) with right-aligned `18x18px` circular check button.
pub fn render_auto_vibe_row(
    ui: &mut Ui,
    id_salt: impl Hash,
    fixed_rect: Option<Rect>,
    enabled: bool,
    subtitle: Option<&str>,
    theme: &BongTheme,
) -> bool {
    let row_id = ui.make_persistent_id(id_salt);
    let (row_rect, resp) = if let Some(rect) = fixed_rect {
        (rect, ui.interact(rect, row_id, Sense::click()))
    } else {
        let h = if subtitle.is_some() { 40.0 } else { 28.0 };
        let w = ui.available_width().max(120.0);
        let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::empty());
        let resp = ui.interact(r, row_id, Sense::click());
        (r, resp)
    };

    let hov = resp.hovered();
    if hov {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let ht = anim_bool_timed(
        ui.ctx(),
        row_id.with("hov"),
        hov,
        theme.scaled_anim_secs(0.12),
    );
    if ht > 0.004 && subtitle.is_none() {
        ui.painter().rect_filled(
            row_rect,
            CornerRadius::same(8),
            unorm_ink(theme.is_light, 0.06 * ht),
        );
    }

    let label_fg = if enabled || hov {
        theme.on_surface
    } else {
        theme.on_surface_variant
    };
    let left_pad = if subtitle.is_some() { 0.0 } else { 8.0 };
    if let Some(sub) = subtitle {
        let title_galley = ui.painter().layout_no_wrap(
            "Auto-Vibe".to_owned(),
            theme.medium(13.5),
            theme.on_surface,
        );
        let sub_galley = ui.painter().layout(
            sub.to_owned(),
            theme.regular(11.5),
            theme.on_surface_variant,
            (row_rect.width() - 36.0).max(100.0),
        );
        let total_h = title_galley.size().y + 2.0 + sub_galley.size().y;
        let top = row_rect.center().y - total_h * 0.5;
        let title_h = title_galley.size().y;
        ui.painter()
            .galley(pos2(row_rect.left(), top), title_galley, theme.on_surface);
        ui.painter().galley(
            pos2(row_rect.left(), top + title_h + 2.0),
            sub_galley,
            theme.on_surface_variant,
        );
    } else {
        let galley = ui.painter().layout_no_wrap(
            "Auto-Vibe".to_owned(),
            theme.medium(12.5),
            label_fg,
        );
        ui.painter().galley(
            pos2(
                row_rect.left() + left_pad,
                row_rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            label_fg,
        );
    }

    let check_center = pos2(row_rect.right() - 15.0, row_rect.center().y);
    paint_circular_check(ui, row_id, check_center, enabled, theme);

    resp.on_hover_text(theme.tr(
        "Tự động thêm nhạc cùng vibe khi sắp hết hàng đợi",
        "Automatically queue related tracks near the end of your queue",
    ))
    .clicked()
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SquareCardOutcome {
    pub clicked: bool,
    pub artist_clicked: bool,
    pub play_next_clicked: bool,
    pub enqueue_clicked: bool,
    pub copy_url_clicked: bool,
    pub download_action: Option<DownloadMenuAction>,
}

/// Returns `(card_fill, title_color, artist_color)` for active playing/hovered square cards.
pub fn active_card_colors(theme: &BongTheme) -> (Color32, Color32, Color32) {
    let fill = if theme.classic.card_fill > 0.0 {
        unorm_ink(
            theme.is_light,
            (theme.classic.card_fill + 0.04).clamp(0.0, 0.25),
        )
    } else {
        Color32::TRANSPARENT
    };
    (fill, theme.on_surface, theme.on_surface_variant)
}

/// Square-cover card (`144x144` artwork, frameless by default matching `ytm-rs`, or subtly framed when `card_fill > 0.0`).
#[allow(clippy::too_many_arguments)]
pub fn render_square_track_card_ex(
    ui: &mut Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl Hash,
    title: &str,
    artist: &str,
    artwork_url: Option<&str>,
    is_active: bool,
    is_playing: bool,
    enable_context_menu: bool,
) -> SquareCardOutcome {
    render_square_track_card_with_download(
        ui,
        theme,
        artwork,
        id_salt,
        title,
        artist,
        artwork_url,
        is_active,
        is_playing,
        enable_context_menu,
        TrackDownloadStatus::NotDownloaded,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_square_track_card_with_download(
    ui: &mut Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl Hash,
    title: &str,
    artist: &str,
    artwork_url: Option<&str>,
    is_active: bool,
    is_playing: bool,
    enable_context_menu: bool,
    download_status: TrackDownloadStatus,
) -> SquareCardOutcome {
    let base_id = ui.make_persistent_id(id_salt);
    let menu_id = base_id.with("card_menu");
    let mut out = SquareCardOutcome::default();

    let m = square_card_metrics(ui.ctx(), theme);
    let card_w = m.card_w;
    let card_h = m.card_h;

    let expected_rect = Rect::from_min_size(ui.cursor().min, vec2(card_w, card_h));
    if !ui.is_rect_visible(expected_rect) {
        ui.allocate_space(vec2(card_w, card_h));
        return out;
    }

    ui.allocate_ui_with_layout(
        vec2(card_w, card_h),
        Layout::top_down(Align::Min),
        |ui| {
            ui.set_min_size(vec2(card_w, card_h));
            ui.set_max_size(vec2(card_w, card_h));
            let (card_rect, card_resp) =
                ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
            let menu_open = enable_context_menu && is_row_menu_open(ui.ctx(), menu_id);
            let dragging_any = is_pointer_dragging(ui);
            let pointer_in = (!dragging_any
                && (card_resp.hovered() || ui.rect_contains_pointer(card_rect)))
                || menu_open;
            if pointer_in {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if enable_context_menu && card_resp.secondary_clicked() {
                set_active_row_menu_id(ui.ctx(), if menu_open { None } else { Some(menu_id) });
            }

            let h = anim_bool_timed(
                ui.ctx(),
                base_id.with("hov"),
                pointer_in,
                theme.scaled_anim_secs(0.15),
            );
            let card_look = theme.classic.card_look;
            let (active_fill, active_title_col, _) = active_card_colors(theme);
            let art_corner = CornerRadius::same(theme.classic.cover_radius.min(24));
            let card_corner = CornerRadius::same(concentric_outer(art_corner.nw, m.pad_x));

            if theme.classic.card_fill > 0.0 {
                let fill = if is_active {
                    active_fill
                } else {
                    let a = (theme.classic.card_fill + card_look.hover_bg_alpha * 0.5 * h)
                        .clamp(0.0, 0.25);
                    unorm_ink(theme.is_light, a)
                };
                ui.painter().rect_filled(card_rect, card_corner, fill);
            }
            if theme.classic.card_stroke > 0.0 {
                ui.painter().rect_stroke(
                    card_rect,
                    card_corner,
                    Stroke::new(1.0_f32, unorm_ink(theme.is_light, theme.classic.card_stroke)),
                    StrokeKind::Inside,
                );
            }

            let mut secondary_interacted = false;
            let art_slot = Rect::from_min_size(
                card_rect.min + vec2(m.pad_x, m.pad_top),
                vec2(m.img_size, m.img_size),
            );
            let scale_grow = (card_look.hover_scale - 1.0).max(0.0) * h;
            let img = if scale_grow > 0.0005 {
                art_slot.expand(art_slot.width() * scale_grow * 0.5)
            } else {
                art_slot
            };

            if card_look.shadow_rest || h > 0.004 {
                if let Some([dy, blur, alpha]) = card_look.hover_shadow {
                    let k = if card_look.shadow_rest { 1.0 } else { h };
                    ui.painter().add(
                        egui::epaint::Shadow {
                            offset: [0, (dy * k).round() as i8],
                            blur: (blur * k).round().min(255.0) as u8,
                            spread: 0,
                            color: unorm_black(alpha * k),
                        }
                        .as_shape(img, art_corner),
                    );
                }
            }

            let z = (card_look.image_zoom * 0.5 * h).clamp(0.0, 0.25);
            let uv = Rect::from_min_max(pos2(z, z), pos2(1.0 - z, 1.0 - z));
            paint_artwork_thumb_at(
                ui,
                artwork,
                artwork_url,
                title.chars().next(),
                img,
                art_corner,
                theme,
                uv,
            );

            if is_active {
                ui.painter()
                    .rect_filled(img, art_corner, unorm_black(0.47));
            } else if h > 0.004 {
                ui.painter().rect_filled(
                    img,
                    art_corner,
                    unorm_black(card_look.image_dim * h),
                );
            }

            if card_look.image_outline > 0.001 {
                ui.painter().rect_stroke(
                    img,
                    art_corner,
                    Stroke::new(1.0_f32, unorm_ink(theme.is_light, card_look.image_outline)),
                    StrokeKind::Inside,
                );
            }

            if is_active {
                let eq_rect = Rect::from_center_size(img.center(), vec2(32.0, 28.0));
                if ui.is_rect_visible(eq_rect) && ui.opacity() > 0.001 {
                    mark_equalizer_shown(ui.ctx());
                    icons::paint_equalizer_bars(ui, base_id.with("eq"), eq_rect, is_playing);
                }
            } else if h > 0.01 {
                match card_look.play_style {
                    CardPlayStyle::BareCenter => {
                        let hit_rect = Rect::from_center_size(img.center(), vec2(48.0, 48.0));
                        let center_hov = pointer_in && ui.rect_contains_pointer(hit_rect);
                        let ph = anim_bool_timed(
                            ui.ctx(),
                            base_id.with("play_hov"),
                            center_hov,
                            theme.scaled_anim_secs(0.12),
                        );
                        let enter_scale = 0.86 + 0.14 * h;
                        let hover_scale =
                            1.0 + (theme.classic.controls.hover_scale - 1.0).max(0.0) * ph;
                        let glyph_px = card_look.play_glyph_px * enter_scale * hover_scale;
                        icons::paint_play_icon(
                            ui.painter(),
                            img.center(),
                            glyph_px,
                            unorm_white(h),
                        );
                    }
                    CardPlayStyle::CircleWhiteBlack => {
                        let fab_center =
                            img.right_bottom() + vec2(-30.0, -30.0 + 8.0 * (1.0 - h));
                        let (disc_col, icon_col) = if theme.is_light {
                            (TEXT_LIGHT, Color32::WHITE)
                        } else {
                            (Color32::WHITE, Color32::BLACK)
                        };
                        ui.painter()
                            .circle_filled(fab_center, 16.0, disc_col.gamma_multiply(h));
                        icons::paint_play_icon(
                            ui.painter(),
                            fab_center,
                            14.0,
                            icon_col.gamma_multiply(h),
                        );
                    }
                    CardPlayStyle::PrimaryFab => {
                        let fab_center =
                            img.right_bottom() + vec2(-30.0, -30.0 + 8.0 * (1.0 - h));
                        ui.painter().circle_filled(
                            fab_center,
                            16.0,
                            theme.primary.gamma_multiply(h),
                        );
                        icons::paint_play_icon(
                            ui.painter(),
                            fab_center,
                            14.0,
                            theme.on_primary.gamma_multiply(h),
                        );
                    }
                }
            }

            if enable_context_menu && (pointer_in || is_row_menu_open(ui.ctx(), menu_id)) {
                let btn_rect = Rect::from_min_size(
                    pos2(img.right() - 32.0, img.top() + 6.0),
                    vec2(26.0, 26.0),
                );
                ui.painter()
                    .circle_filled(btn_rect.center(), 13.0, unorm_black(0.55));
                let mut menu_ui = ui.new_child(
                    UiBuilder::new()
                        .id_salt(base_id.with("card_menu_slot"))
                        .max_rect(btn_rect)
                        .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
                );
                let (menu_pn, menu_enq, menu_copy, _, menu_int, dl_act) =
                    render_track_context_menu_button_tinted_with_download(
                        &mut menu_ui,
                        theme,
                        menu_id,
                        true,
                        vec2(26.0, 26.0),
                        15.0,
                        Some(Color32::WHITE),
                        download_status,
                    );
                out.play_next_clicked = menu_pn;
                out.enqueue_clicked = menu_enq;
                out.copy_url_clicked = menu_copy;
                out.download_action = dl_act;
                if menu_int {
                    secondary_interacted = true;
                }
            }

            let title_color = if is_active {
                active_title_col
            } else {
                theme.on_surface
            };
            let text_left = art_slot.left();
            let text_w = m.img_size;
            let clean_title = collapse_line_breaks(title).into_owned();
            let title_font = theme.semibold(SQUARE_CARD_TITLE_FONT_PX);
            let make_title_job = |break_anywhere: bool| {
                let mut job = egui::text::LayoutJob::simple(
                    clean_title.clone(),
                    title_font.clone(),
                    title_color,
                    text_w,
                );
                job.wrap = egui::text::TextWrapping {
                    max_width: text_w,
                    max_rows: 2,
                    break_anywhere,
                    overflow_character: Some('…'),
                };
                job
            };
            let mut title_galley = ui.painter().layout_job(make_title_job(false));
            if title_galley.size().x > text_w + 0.5 {
                title_galley = ui.painter().layout_job(make_title_job(true));
            }
            let title_h = title_galley.size().y.min(2.0 * m.title_line_h);
            let title_pos = pos2(text_left, art_slot.bottom() + m.title_gap);
            ui.painter().galley(title_pos, title_galley, title_color);

            let sub_y = title_pos.y + title_h + m.artist_gap;
            let artist_rect =
                Rect::from_min_size(pos2(text_left, sub_y), vec2(text_w, m.artist_line_h));
            let mut artist_ui = ui.new_child(
                UiBuilder::new()
                    .id_salt(base_id.with("artist_slot"))
                    .max_rect(artist_rect)
                    .layout(Layout::left_to_right(Align::Min)),
            );
            let artist_resp = clickable_artist_label_colored(
                &mut artist_ui,
                theme,
                artist,
                SQUARE_CARD_ARTIST_FONT_PX,
                theme.card_subtitle_color(),
            );
            if artist_resp.clicked() {
                out.artist_clicked = true;
                secondary_interacted = true;
            } else if artist_resp.hovered() || artist_resp.is_pointer_button_down_on() {
                secondary_interacted = true;
            }

            if !secondary_interacted && card_resp.clicked() {
                out.clicked = true;
            }
        },
    );

    out
}

/// Borderless square-cover card (`156x204`, `144x144` artwork, zero accent borders).
#[allow(clippy::too_many_arguments)]
pub fn render_square_track_card(
    ui: &mut Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl Hash,
    title: &str,
    artist: &str,
    artwork_url: Option<&str>,
    is_active: bool,
    is_playing: bool,
) -> (bool, bool) {
    let out = render_square_track_card_ex(
        ui,
        theme,
        artwork,
        id_salt,
        title,
        artist,
        artwork_url,
        is_active,
        is_playing,
        false,
    );
    (out.clicked, out.artist_clicked)
}

/// Vertical space above each section heading (`ytm-rs` `widgets.rs:2186`).
pub const SHELF_HEADING_GAP: f32 = 26.0;

pub fn whole_card_shelf_viewport(full_width: f32, card_width: f32, gap: f32) -> (usize, f32) {
    let full = full_width.max(card_width);
    let step = (card_width + gap).max(1.0);
    let visible = (((full + gap) / step) + 1e-3).floor().max(1.0);
    let viewport = (visible * step - gap).min(full);
    (visible as usize, viewport)
}

pub fn shimmer_band(ui: &Ui, theme: &BongTheme, r: Rect, radius: f32, time: f64) {
    let phase = ((time * 0.8) % 1.6) as f32 - 0.3;
    let x = r.left() + (r.width() + 400.0) * phase - 200.0;
    let band = Rect::from_min_max(
        pos2((x - 120.0).max(r.left()), r.top()),
        pos2((x + 120.0).min(r.right()), r.bottom()),
    );
    if band.width() > 0.0 {
        let cr = CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8);
        ui.painter()
            .rect_filled(band, cr, unorm_ink(theme.is_light, 0.04));
    }
}

fn paint_skeleton_block(ui: &Ui, theme: &BongTheme, r: Rect, radius: f32, time: f64) {
    let cr = CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8);
    ui.painter()
        .rect_filled(r, cr, unorm_ink(theme.is_light, 0.06));
    shimmer_band(ui, theme, r, radius, time);
}

fn mark_skeleton_shown(ui: &Ui, rendered_rect: Rect) {
    if ui.is_rect_visible(rendered_rect) && ui.opacity() > 0.001 {
        let now = ui.ctx().cumulative_pass_nr();
        ui.ctx().data_mut(|d| d.insert_temp(skeleton_id(), now));
        ui.ctx().request_repaint_after(SKELETON_REPAINT_INTERVAL);
    }
}

pub fn render_skeleton_square_card_shelf(
    ui: &mut Ui,
    theme: &BongTheme,
    card_w: f32,
    card_h: f32,
    art_dim: f32,
    max_cards: usize,
) {
    let time = ui.input(|i| i.time);
    let gap = 12.0_f32;
    let (whole_count, _) = whole_card_shelf_viewport(ui.available_width(), card_w, gap);
    let fit_count = whole_count.clamp(1, max_cards);

    let shelf_resp = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for idx in 0..fit_count {
            let (card_rect, _) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::hover());
            if !ui.is_rect_visible(card_rect) {
                continue;
            }
            let pad_x = ((card_w - art_dim) * 0.5).max(0.0);
            let pad_top = if theme.classic.card_fill > 0.0 || theme.classic.card_stroke > 0.0 {
                SQUARE_CARD_BOX_PAD
            } else {
                0.0
            };
            let art_rect = Rect::from_min_size(
                pos2(card_rect.left() + pad_x, card_rect.top() + pad_top),
                vec2(art_dim, art_dim),
            );
            paint_skeleton_block(ui, theme, art_rect, 8.0, time);

            let title_w = art_dim * if idx % 2 == 0 { 0.78 } else { 0.64 };
            let title_rect = Rect::from_min_size(
                pos2(art_rect.left(), art_rect.bottom() + 10.0),
                vec2(title_w, 12.0),
            );
            paint_skeleton_block(ui, theme, title_rect, 6.0, time);

            let sub_w = art_dim * if idx % 2 == 0 { 0.52 } else { 0.44 };
            let sub_rect = Rect::from_min_size(
                pos2(art_rect.left(), title_rect.bottom() + 7.0),
                vec2(sub_w, 10.0),
            );
            paint_skeleton_block(ui, theme, sub_rect, 4.0, time);
        }
    });
    mark_skeleton_shown(ui, shelf_resp.response.rect);
}

pub fn render_skeleton_artist_shelf(ui: &mut Ui, theme: &BongTheme, max_cards: usize) {
    let time = ui.input(|i| i.time);
    let card_w = 124.0_f32;
    let card_h = 168.0_f32;
    let gap = 12.0_f32;
    let (whole_count, _) = whole_card_shelf_viewport(ui.available_width(), card_w, gap);
    let fit_count = whole_count.clamp(1, max_cards);

    let shelf_resp = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for idx in 0..fit_count {
            let (card_rect, _) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::hover());
            if !ui.is_rect_visible(card_rect) {
                continue;
            }
            let avatar_center = pos2(card_rect.center().x, card_rect.top() + 58.0);
            let avatar_r = 48.0_f32;
            let avatar_rect = Rect::from_center_size(avatar_center, Vec2::splat(avatar_r * 2.0));
            let phase = ((time * 0.8) % 1.6) as f32 - 0.3;
            let x = avatar_rect.left() + (avatar_rect.width() + 400.0) * phase - 200.0;
            let band_left = (x - 120.0).max(avatar_rect.left());
            let band_right = (x + 120.0).min(avatar_rect.right());
            let sweep_cover =
                ((band_right - band_left).max(0.0) / avatar_rect.width().max(1.0)).clamp(0.0, 1.0);
            ui.painter().circle_filled(
                avatar_center,
                avatar_r,
                unorm_ink(theme.is_light, 0.06 + 0.04 * sweep_cover),
            );

            let name_w = if idx % 2 == 0 { 78.0 } else { 64.0 };
            let name_rect = Rect::from_center_size(
                pos2(card_rect.center().x, card_rect.top() + 120.0),
                vec2(name_w, 12.0),
            );
            paint_skeleton_block(ui, theme, name_rect, 6.0, time);

            let meta_rect = Rect::from_center_size(
                pos2(card_rect.center().x, card_rect.top() + 138.0),
                vec2(52.0, 9.5),
            );
            paint_skeleton_block(ui, theme, meta_rect, 4.0, time);
        }
    });
    mark_skeleton_shown(ui, shelf_resp.response.rect);
}

pub fn render_skeleton_track_grid(ui: &mut Ui, theme: &BongTheme, rows: usize) {
    let time = ui.input(|i| i.time);
    let avail_w = ui.available_width();
    let gap = HOME_GRID_COL_GAP;
    let cols = if avail_w >= 820.0 {
        3
    } else if avail_w >= 540.0 {
        2
    } else {
        1
    };
    let tile_w = ((avail_w - gap * (cols - 1) as f32) / cols as f32)
        .floor()
        .max(180.0);

    let grid_resp = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
        for r in 0..rows {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for c in 0..cols {
                    let idx = r * cols + c;
                    let (tile_rect, _) = ui.allocate_exact_size(vec2(tile_w, 56.0), Sense::hover());
                    if !ui.is_rect_visible(tile_rect) {
                        continue;
                    }
                    let art_rect = Rect::from_min_size(
                        pos2(tile_rect.left() + 10.0, tile_rect.center().y - 23.0),
                        vec2(46.0, 46.0),
                    );
                    paint_skeleton_block(ui, theme, art_rect, 8.0, time);

                    let text_avail = (tile_rect.right() - art_rect.right() - 28.0).max(72.0);
                    let title_ratio = [0.74_f32, 0.60, 0.82, 0.66][idx % 4];
                    let sub_ratio = [0.44_f32, 0.52, 0.38, 0.48][idx % 4];
                    let title_rect = Rect::from_min_size(
                        pos2(art_rect.right() + 10.0, tile_rect.center().y - 13.0),
                        vec2(text_avail * title_ratio, 11.5),
                    );
                    let sub_rect = Rect::from_min_size(
                        pos2(art_rect.right() + 10.0, tile_rect.center().y + 4.0),
                        vec2(text_avail * sub_ratio, 9.5),
                    );
                    paint_skeleton_block(ui, theme, title_rect, 6.0, time);
                    paint_skeleton_block(ui, theme, sub_rect, 4.0, time);
                }
            });
        }
    });
    mark_skeleton_shown(ui, grid_resp.response.rect);
}

pub fn render_skeleton_track_rows(ui: &mut Ui, theme: &BongTheme, count: usize) {
    let time = ui.input(|i| i.time);
    let row_w = ui.available_width().max(180.0);
    ui.spacing_mut().item_spacing.y = 2.0;

    let mut bounds = Rect::NOTHING;
    for idx in 0..count {
        let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, 54.0), Sense::hover());
        bounds = bounds.union(row_rect);
        if !ui.is_rect_visible(row_rect) {
            continue;
        }
        let art_rect = Rect::from_min_size(
            pos2(row_rect.left() + 10.0, row_rect.center().y - 21.0),
            vec2(42.0, 42.0),
        );
        paint_skeleton_block(ui, theme, art_rect, 8.0, time);

        let text_span = (row_rect.width() - 150.0).max(80.0);
        let title_ratio = [0.44_f32, 0.58, 0.37, 0.51][idx % 4];
        let artist_ratio = [0.24_f32, 0.31, 0.20, 0.28][idx % 4];
        let title_rect = Rect::from_min_size(
            pos2(art_rect.right() + 10.0, row_rect.center().y - 13.0),
            vec2(text_span * title_ratio, 12.0),
        );
        let artist_rect = Rect::from_min_size(
            pos2(art_rect.right() + 10.0, row_rect.center().y + 4.0),
            vec2(text_span * artist_ratio, 10.0),
        );
        paint_skeleton_block(ui, theme, title_rect, 6.0, time);
        paint_skeleton_block(ui, theme, artist_rect, 4.0, time);

        if row_rect.width() >= 280.0 {
            let dur_rect = Rect::from_min_size(
                pos2(row_rect.right() - 52.0, row_rect.center().y - 5.5),
                vec2(38.0, 11.0),
            );
            paint_skeleton_block(ui, theme, dur_rect, 4.0, time);
        }
    }
    if bounds.is_positive() {
        mark_skeleton_shown(ui, bounds);
    }
}

pub fn render_skeleton_unified_search(ui: &mut Ui, theme: &BongTheme) {
    let time = ui.input(|i| i.time);
    let avail_w = ui.available_width();
    let split = avail_w >= 680.0;
    let gap = 14.0_f32;

    let render_hero_card = |ui: &mut Ui, width: f32| {
        ui.label(
            RichText::new(theme.tr("Kết quả hàng đầu", "Top result"))
                .font(theme.display(18.0))
                .color(theme.on_surface),
        );
        ui.add_space(8.0);
        let (card_rect, _) = ui.allocate_exact_size(vec2(width, 196.0), Sense::hover());
        mark_skeleton_shown(ui, card_rect);
        if !ui.is_rect_visible(card_rect) {
            return;
        }
        ui.painter().rect_filled(
            card_rect,
            CornerRadius::same(18),
            theme.panel_fill(theme.surface_container_low),
        );
        let inner = card_rect.shrink2(vec2(16.0, 14.0));
        let art_rect = Rect::from_min_size(inner.min, vec2(88.0, 88.0));
        paint_skeleton_block(ui, theme, art_rect, 8.0, time);
        let title_rect = Rect::from_min_size(
            pos2(inner.left(), art_rect.bottom() + 10.0),
            vec2((inner.width() * 0.64).max(110.0), 15.0),
        );
        let sub_rect = Rect::from_min_size(
            pos2(inner.left(), title_rect.bottom() + 7.0),
            vec2((inner.width() * 0.42).max(80.0), 11.0),
        );
        let pill_rect = Rect::from_min_size(
            pos2(inner.left(), sub_rect.bottom() + 10.0),
            vec2(96.0, 26.0),
        );
        paint_skeleton_block(ui, theme, title_rect, 6.0, time);
        paint_skeleton_block(ui, theme, sub_rect, 4.0, time);
        paint_skeleton_block(ui, theme, pill_rect, 8.0, time);
    };

    if split {
        let left_w = ((avail_w - gap) * 0.42).floor().max(260.0);
        let right_w = (avail_w - gap - left_w).max(260.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(
                vec2(left_w, 232.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_width(left_w);
                    ui.set_max_width(left_w);
                    render_hero_card(ui, left_w);
                },
            );
            ui.add_space(gap);
            ui.allocate_ui_with_layout(
                vec2(right_w, 232.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_width(right_w);
                    ui.set_max_width(right_w);
                    ui.label(
                        RichText::new(theme.tr("Bài hát nổi bật", "Featured tracks"))
                            .font(theme.display(18.0))
                            .color(theme.on_surface),
                    );
                    ui.add_space(6.0);
                    let row_area = Rect::from_min_size(ui.cursor().min, vec2(right_w, 204.0));
                    ui.scope_builder(
                        UiBuilder::new()
                            .max_rect(row_area)
                            .layout(Layout::top_down(Align::Min)),
                        |ui| {
                            render_skeleton_track_rows(ui, theme, 3);
                        },
                    );
                },
            );
        });
    } else {
        render_hero_card(ui, avail_w);
        ui.add_space(16.0);
        ui.label(
            RichText::new(theme.tr("Bài hát nổi bật", "Featured tracks"))
                .font(theme.display(18.0))
                .color(theme.on_surface),
        );
        ui.add_space(6.0);
        render_skeleton_track_rows(ui, theme, 4);
    }

    ui.add_space(18.0);
    ui.label(
        RichText::new(theme.tr("Nghệ sĩ", "Artists"))
            .font(theme.display(18.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);
    render_skeleton_artist_shelf(ui, theme, 6);

    ui.add_space(18.0);
    ui.label(
        RichText::new(theme.tr("Album & Playlist", "Albums & Playlists"))
            .font(theme.display(18.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);
    let card_sz = square_card_size(ui.ctx(), theme);
    render_skeleton_square_card_shelf(ui, theme, card_sz.x, card_sz.y, SQUARE_CARD_ART, 6);
}

#[allow(dead_code)]
fn _smoke_crossfade_import(_: CrossfadeStyle) {}

#[cfg(test)]
mod tests {
    #[test]
    fn concentric_outer_is_inner_plus_padding() {
        for (inner, pad) in [(6u8, 6.0f32), (12, 6.0), (14, 18.0), (24, 6.0), (0, 6.0)] {
            assert_eq!(f32::from(concentric_outer(inner, pad)) - f32::from(inner), pad);
        }
    }

    #[test]
    fn scrollbar_rect_never_enters_notch_band() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let mut tops = Vec::new();
        let _ = ctx.run(
            egui::RawInput { screen_rect: Some(screen), ..Default::default() },
            |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                    tops.push(scrollbar_rect_below_notch(ui).top());
                });
            },
        );
        assert!(tops.iter().all(|t| *t >= chrome::NOTCH_H));
    }

    use super::*;
    use crate::ui::classic::preset::{AppearanceConfig, PresetId};
    use crate::ui::classic::theme::ThemePreset;
    use crate::ui::color::unorm_white;
    use crate::ui::fonts::configure_vietnamese_fonts;

    fn sample_track(id: u64) -> Track {
        Track {
            id,
            title: format!("Track {id}"),
            artist: "Artist".into(),
            duration_ms: 185_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/test/track-{id}"),
            transcodings: Vec::new(),
        }
    }

    #[test]
    fn hover_pill_uses_unorm_alpha_and_active_cards_have_zero_border() {
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        assert_eq!(row_pill_fill_for_theme(&theme, false, 0.0), None);
        assert_eq!(
            row_pill_fill_for_theme(&theme, false, 1.0),
            Some(unorm_white(theme.classic.row_look.hover_alpha))
        );
        assert_eq!(
            row_pill_fill_for_theme(&theme, true, 0.0),
            Some(unorm_white(theme.classic.row_look.current_alpha))
        );

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 400.0));
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_square_track_card(
                        ui,
                        &theme,
                        &mut artwork,
                        "card_no_border",
                        "Active Song",
                        "Artist",
                        None,
                        true,
                        true,
                    );
                });
            },
        );
        let accent_stroke = out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Rect(r) => {
                r.stroke != Stroke::NONE && r.stroke.color == theme.primary.gamma_multiply(0.55)
            }
            _ => false,
        });
        assert!(!accent_stroke, "active card must have zero 0.55 accent border");
    }

    #[test]
    fn better_ytm_row_look_paints_4px_left_bar_and_64px_height() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let cfg = AppearanceConfig {
            preset: PresetId::BetterYtm,
            ..Default::default()
        };
        let theme = BongTheme::from_appearance(&cfg, None, Color32::WHITE, false);
        assert_eq!(theme.classic.row_look.current_bar_px, 4.0);
        assert_eq!(theme.classic.row_look.height, 64.0);

        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 200.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_clickable_track_row(
                        ui,
                        &theme,
                        &mut artwork,
                        "bytm_active",
                        "Track Title",
                        "Artist",
                        120_000,
                        None,
                        true,
                        true,
                        false,
                    );
                });
            },
        );
        let has_4px_bar = out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Rect(r) => {
                (r.rect.width() - 4.0).abs() < 0.1
                    && (r.rect.height() - 64.0).abs() < 0.5
                    && r.fill == Color32::WHITE
            }
            _ => false,
        });
        assert!(
            has_4px_bar,
            "Better-YTM active row must draw full-height 4px white left bar"
        );
        let dur_is_regular = out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Text(t) if t.galley.job.text == "02:00" => t
                .galley
                .job
                .sections
                .iter()
                .all(|s| s.format.font_id == theme.regular(12.0)),
            _ => false,
        });
        assert!(dur_is_regular, "track row duration must use theme.regular(12.0)");

        let fluent_theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Fluent,
                ..Default::default()
            },
            None,
            Color32::from_rgb(0x60, 0xCD, 0xFF),
            false,
        );
        let f_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 200.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_clickable_track_row(
                        ui,
                        &fluent_theme,
                        &mut artwork,
                        "fluent_active",
                        "Track Title",
                        "Artist",
                        120_000,
                        None,
                        true,
                        true,
                        false,
                    );
                });
            },
        );
        assert!(f_out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Rect(r) => {
                (r.rect.width() - 3.0).abs() < 0.1
                    && (r.rect.height() - 56.0).abs() < 0.5
                    && r.fill == fluent_theme.primary
            }
            _ => false,
        }));

        for zero_preset in [
            PresetId::AppleMusicRefine,
            PresetId::Spicy,
            PresetId::Clarity,
        ] {
            let zp_theme = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset: zero_preset,
                    ..Default::default()
                },
                None,
                Color32::WHITE,
                false,
            );
            assert_eq!(zp_theme.classic.row_look.current_bar_px, 0.0);
        }
        assert_eq!(TRACK_ROW_GAP, 6.0);
        assert_eq!(HOME_GRID_COL_GAP, 20.0);

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::BetterYtm,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let rows = vec![sample_track(10), sample_track(11)];
        let liked = HashSet::new();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 300.0));
        // Settle arrive::item, then hover row 1 at its vertical center.
        let mut out = egui::FullOutput::default();
        for t in [0.0_f64, 1.5, 1.8, 2.1] {
            let mut actions = ViewsActions::default();
            let events = if t >= 1.8 {
                vec![egui::Event::PointerMoved(pos2(200.0, 64.0 + 6.0 + 32.0))]
            } else {
                Vec::new()
            };
            out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ctx, |ui| {
                            render_track_rows_slice(
                                ui,
                                &theme,
                                &rows,
                                &rows,
                                0,
                                Some(10),
                                true,
                                &liked,
                                &mut artwork,
                                "slice_gap_hover",
                                &mut actions,
                            );
                        });
                },
            );
        }
        let has_row_stroke = out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Rect(r) => r.stroke != Stroke::NONE && r.rect.height() >= 50.0,
            _ => false,
        });
        assert!(!has_row_stroke, "hovered track row must have zero border stroke");
        assert!(
            out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Rect(r) => {
                    r.stroke == Stroke::NONE
                        && (r.rect.height() - 66.0).abs() < 1.0
                        && r.fill == unorm_white(theme.classic.row_look.hover_alpha)
                }
                _ => false,
            }),
            "Better-YTM hovered track row must paint borderless translucent rect_filled"
        );
        let y0 = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.job.text == "Track 10" => Some(t.pos.y),
                _ => None,
            })
            .expect("Track 10 text");
        let y1 = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.job.text == "Track 11" => Some(t.pos.y),
                _ => None,
            })
            .expect("Track 11 text");
        assert!(
            ((y1 - y0) - (64.0 + 6.0)).abs() < 0.5,
            "consecutive track rows must have 6px vertical gap (stride 70), got {}",
            y1 - y0
        );
    }

    #[test]
    fn visible_rows_range_virtualizes_long_track_lists() {
        let clip = Rect::from_min_max(pos2(0.0, 560.0), pos2(800.0, 960.0));
        let (first, last) = visible_rows_range(500, 0.0, 56.0, clip);
        assert_eq!(first, 8);
        assert_eq!(last, 20);
    }

    #[test]
    fn apply_track_row_outcome_populates_all_actions() {
        let t1 = sample_track(1);
        let t2 = sample_track(2);
        let list = vec![t1, t2.clone()];
        let mut actions = ViewsActions::default();

        apply_track_row_outcome(
            TrackRowOutcome {
                row_clicked: true,
                artist_clicked: true,
                play_next_clicked: true,
                enqueue_clicked: true,
                copy_url_clicked: true,
                like_clicked: true,
                download_action: None,
            },
            &t2,
            &list,
            1,
            &mut actions,
        );

        assert_eq!(actions.set_queue_and_play, Some((list, 1)));
        assert_eq!(actions.play_next.as_ref().map(|t| t.id), Some(2));
        assert_eq!(actions.enqueue.as_ref().map(|t| t.id), Some(2));
        assert_eq!(actions.toggle_like.as_ref().map(|t| t.id), Some(2));
    }

    #[test]
    fn card_shelf_spans_full_width_and_chevrons_are_bare_at_rest_with_hover_fill() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 400.0));
        let mut shelf_w = 0.0_f32;
        let mut btn_rect = Rect::NOTHING;

        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ctx, |ui| {
                        render_shelf_header(ui, &theme, "Nghe gần đây", "test_full_shelf", true);
                        SmoothShelf::new("test_full_shelf", &theme)
                            .card_stride(142.0 + 12.0)
                            .show(ui, |ui| {
                                shelf_w = ui.max_rect().width();
                                ui.allocate_exact_size(vec2(1800.0, 120.0), Sense::hover());
                            });
                        btn_rect = Rect::from_min_size(pos2(760.0, 4.0), vec2(30.0, 30.0));
                    });
            },
        );
        // Frame 2 after overflow discovery renders resting chevrons (still bare, zero circular fill).
        let rest_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ctx, |ui| {
                        render_shelf_header(ui, &theme, "Nghe gần đây", "test_full_shelf", true);
                        SmoothShelf::new("test_full_shelf", &theme)
                            .card_stride(142.0 + 12.0)
                            .show(ui, |ui| {
                                ui.allocate_exact_size(vec2(1800.0, 120.0), Sense::hover());
                            });
                    });
            },
        );
        assert!(
            (shelf_w - 800.0).abs() <= 1.0,
            "shelf must span full available width without right-edge crop, got {shelf_w}"
        );
        assert!(
            !rest_out
                .shapes
                .iter()
                .any(|cs| matches!(&cs.shape, egui::Shape::Circle(c) if (c.radius - 15.0).abs() < 1.0)),
            "resting shelf chevrons must have zero circular background fill"
        );

        let chevron_hit = rest_out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.pos.y < 40.0 && t.pos.x > 700.0 => Some(t.pos),
                _ => None,
            })
            .unwrap_or(btn_rect.center());
        let hover_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerMoved(chevron_hit)],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ctx, |ui| {
                        render_shelf_header(ui, &theme, "Nghe gần đây", "test_full_shelf", true);
                    });
            },
        );
        assert!(
            hover_out.shapes.iter().any(|cs| matches!(
                &cs.shape,
                egui::Shape::Circle(c) if (c.radius - 15.0).abs() < 0.2 && c.fill == unorm_white(0.10)
            )),
            "hovered shelf chevron must paint circular unorm_white(0.10) fill"
        );
        assert_eq!(format_compact_count(1_500), "1.5K");
        assert_eq!(format_compact_count(2_300_000), "2.3M");
    }

    #[test]
    fn square_track_card_metadata_stays_locked_below_art_on_hover_with_context_menu() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::BetterYtm,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 320.0));

        let rest_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ctx, |ui| {
                        let _ = render_square_track_card_ex(
                            ui,
                            &theme,
                            &mut artwork,
                            "recent_card_lock",
                            "Locked Title",
                            "Locked Artist",
                            None,
                            false,
                            false,
                            true,
                        );
                    });
            },
        );

        let title_y_at = |out: &egui::FullOutput| -> f32 {
            out.shapes
                .iter()
                .find_map(|cs| match &cs.shape {
                    egui::Shape::Text(t) if t.galley.job.text == "Locked Title" => Some(t.pos.y),
                    _ => None,
                })
                .expect("Locked Title text")
        };
        let rest_y = title_y_at(&rest_out);
        assert!(rest_y >= SQUARE_CARD_ART + 6.0);

        let hover_pos = pos2(70.0, 70.0);
        let mut hover_out = egui::FullOutput::default();
        for f in 1..=3 {
            hover_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(f as f64 * 0.15),
                    events: vec![egui::Event::PointerMoved(hover_pos)],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ctx, |ui| {
                            let _ = render_square_track_card_ex(
                                ui,
                                &theme,
                                &mut artwork,
                                "recent_card_lock",
                                "Locked Title",
                                "Locked Artist",
                                None,
                                false,
                                false,
                                true,
                            );
                        });
                },
            );
        }
        let hover_y = title_y_at(&hover_out);
        assert!(
            (hover_y - rest_y).abs() < 0.5,
            "title Y shifted on hover: rest={rest_y}, hover={hover_y}"
        );
        assert!(hover_out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Circle(c) => {
                (c.radius - 16.0).abs() < 0.2
                    && c.fill == Color32::WHITE
                    && (c.center.x - (SQUARE_CARD_ART - 30.0)).abs() < 1.0
                    && (c.center.y - (SQUARE_CARD_ART - 30.0)).abs() < 2.0
            }
            _ => false,
        }));

        // Frameless presets (card_fill == 0.0): zero outer hover/active card box across all 4.
        for frameless_preset in [
            PresetId::AppleMusicRefine,
            PresetId::BetterYtm,
            PresetId::Spicy,
            PresetId::Clarity,
        ] {
            let ft = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset: frameless_preset,
                    ..Default::default()
                },
                None,
                Color32::WHITE,
                false,
            );
            assert_eq!(ft.classic.card_fill, 0.0);
            for (is_active, hov) in [(false, true), (true, false)] {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(1.0),
                    events: if hov {
                        vec![egui::Event::PointerMoved(hover_pos)]
                    } else {
                        vec![egui::Event::PointerMoved(pos2(350.0, 300.0))]
                    },
                    ..Default::default()
                };
                let f_out = ctx.run(input, |ctx| {
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ctx, |ui| {
                            let _ = render_square_track_card_ex(
                                ui,
                                &ft,
                                &mut artwork,
                                ("frameless_check", frameless_preset, is_active, hov),
                                "Title",
                                "Artist Line",
                                None,
                                is_active,
                                is_active,
                                false,
                            );
                        });
                });
                let ft_sz = square_card_size(&ctx, &ft);
                let has_outer_box = f_out.shapes.iter().any(|cs| match &cs.shape {
                    egui::Shape::Rect(r) => {
                        r.rect.width() <= ft_sz.x + 14.0
                            && r.rect.height() >= ft_sz.y - 12.0
                            && r.rect.height() <= ft_sz.y + 24.0
                    }
                    _ => false,
                });
                assert!(
                    !has_outer_box,
                    "{frameless_preset:?} (active={is_active}, hov={hov}) must not draw outer card box"
                );
                if frameless_preset == PresetId::AppleMusicRefine {
                    let art_corner = CornerRadius::same(ft.classic.cover_radius.min(24));
                    let has_outline = f_out.shapes.iter().any(|cs| match &cs.shape {
                        egui::Shape::Rect(r) => {
                            r.corner_radius == art_corner
                                && (r.rect.width() - SQUARE_CARD_ART).abs() < 0.5
                                && r.stroke == Stroke::new(1.0_f32, unorm_white(0.15))
                        }
                        _ => false,
                    });
                    assert!(
                        has_outline,
                        "AppleMusicRefine must draw 1px 0.15 image_outline on artwork"
                    );
                    let (title_pos, title_h) = f_out
                        .shapes
                        .iter()
                        .find_map(|cs| match &cs.shape {
                            egui::Shape::Text(t) if t.galley.job.text == "Title" => {
                                Some((t.pos, t.galley.size().y))
                            }
                            _ => None,
                        })
                        .expect("AMR Title text");
                    let artist_pos = f_out
                        .shapes
                        .iter()
                        .find_map(|cs| match &cs.shape {
                            egui::Shape::Text(t) if t.galley.job.text == "Artist Line" => Some(t.pos),
                            _ => None,
                        })
                        .expect("AMR Artist Line text");
                    assert!((title_pos.x - 0.0).abs() < 1.0);
                    assert!((title_pos.y - (SQUARE_CARD_ART + 10.0)).abs() < 1.0);
                    assert!((artist_pos.y - (SQUARE_CARD_ART + 14.0 + title_h)).abs() < 1.0);
                }
            }
        }

        // Bordered preset (Fluent: card_fill > 0.0 && card_stroke > 0.0) draws subtle outer card box.
        let fluent = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Fluent,
                ..Default::default()
            },
            None,
            Color32::from_rgb(0x60, 0xCD, 0xFF),
            false,
        );
        let fl_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(1.0),
                events: vec![egui::Event::PointerMoved(pos2(350.0, 300.0))],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ctx, |ui| {
                        let _ = render_square_track_card_ex(
                            ui,
                            &fluent,
                            &mut artwork,
                            "fluent_bordered_card",
                            "Title",
                            "Artist Line",
                            None,
                            false,
                            false,
                            false,
                        );
                    });
            },
        );
        let expected_r = CornerRadius::same(concentric_outer(
            fluent.classic.cover_radius.min(24),
            6.0,
        ));
        let fl_sz = square_card_size(&ctx, &fluent);
        let has_fluent_fill = fl_out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Rect(r) => {
                r.corner_radius == expected_r
                    && (r.rect.height() - fl_sz.y).abs() < 1.0
                    && (r.rect.width() - fl_sz.x).abs() < 1.0
                    && r.fill == unorm_white(fluent.classic.card_fill)
            }
            _ => false,
        });
        let has_fluent_stroke = fl_out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Rect(r) => {
                r.corner_radius == expected_r
                    && (r.rect.height() - fl_sz.y).abs() < 1.0
                    && (r.rect.width() - fl_sz.x).abs() < 1.0
                    && r.stroke == Stroke::new(1.0_f32, unorm_white(fluent.classic.card_stroke))
            }
            _ => false,
        });
        assert!(has_fluent_fill, "Fluent must draw subtle outer card fill");
        assert!(has_fluent_stroke, "Fluent must draw subtle outer card stroke");
    }

    #[test]
    fn equalizer_shown_gates_repaints_only_while_equalizer_is_visible_on_screen() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 200.0));

        // Frame 0: nothing active -> equalizer_shown is false.
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |_ui| {});
            },
        );
        assert!(!equalizer_shown(&ctx));

        // Frame 1: active playing row visible on screen -> equalizer_shown is true and schedules ~12 Hz.
        let vis_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.1),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let art = Rect::from_min_size(pos2(20.0, 20.0), vec2(40.0, 40.0));
                    paint_row_thumb_overlay(
                        ui,
                        Id::new("vis_eq"),
                        art,
                        CornerRadius::same(6),
                        true,
                        true,
                        false,
                        0.5,
                    );
                });
            },
        );
        assert!(equalizer_shown(&ctx));
        assert!(
            vis_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                <= Duration::from_millis(100)
        );

        // Frames 2..4: equalizer scrolled outside clip_rect -> zero 12 Hz repaints and equalizer_shown clears.
        let mut clipped_out = egui::FullOutput::default();
        for step in 2..=4 {
            clipped_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(f64::from(step) * 0.2),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.set_clip_rect(Rect::from_min_size(Pos2::ZERO, vec2(100.0, 100.0)));
                        let offscreen_art =
                            Rect::from_min_size(pos2(260.0, 260.0), vec2(40.0, 40.0));
                        paint_row_thumb_overlay(
                            ui,
                            Id::new("vis_eq"),
                            offscreen_art,
                            CornerRadius::same(6),
                            true,
                            true,
                            false,
                            0.5,
                        );
                    });
                },
            );
        }
        assert!(
            !equalizer_shown(&ctx),
            "clipped-out equalizer must not mark equalizer_shown"
        );
        assert_eq!(
            clipped_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX,
            "off-screen equalizer must request zero repaints"
        );
    }

    #[test]
    fn skeleton_shimmer_uses_unorm_ink_6_percent_radii_8_6_4_and_gates_66ms_repaints() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(960.0, 540.0));

        for is_light in [false, true] {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let theme = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset: PresetId::Clarity,
                    theme_mode: if is_light {
                        crate::ui::classic::preset::ThemeMode::Light
                    } else {
                        crate::ui::classic::preset::ThemeMode::Dark
                    },
                    ..Default::default()
                },
                None,
                Color32::WHITE,
                is_light,
            );
            // Warm up Pass 0 with an empty panel so egui settles initial layout without priming a timer,
            // then pick t=1.0s (phase = 0.5) so shimmer_band centers over the rendered rects.
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.9),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ctx, |_ui| {});
                },
            );
            let vis_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(1.0),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ctx, |ui| {
                            render_skeleton_track_rows(ui, &theme, 2);
                        });
                },
            );
            assert!(skeleton_shown(&ctx));
            let vis_delay = vis_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            assert!(
                vis_delay <= SKELETON_REPAINT_INTERVAL && vis_delay >= Duration::from_millis(40),
                "expected ~66ms (15 FPS) repaint while skeleton is visible, got {vis_delay:?}"
            );

            let base_ink = unorm_ink(is_light, 0.06);
            let band_ink = unorm_ink(is_light, 0.04);
            let base_rects: Vec<_> = vis_out
                .shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    egui::Shape::Rect(r) if r.fill == base_ink => Some(r.corner_radius),
                    _ => None,
                })
                .collect();
            assert!(base_rects.contains(&CornerRadius::same(8)));
            assert!(base_rects.contains(&CornerRadius::same(6)));
            assert!(base_rects.contains(&CornerRadius::same(4)));
            assert!(
                vis_out.shapes.iter().any(|cs| match &cs.shape {
                    egui::Shape::Rect(r) => r.fill == band_ink && r.rect.width() > 0.0,
                    _ => false,
                }),
                "shimmer_band must paint unorm_ink(is_light={is_light}, 0.04) sweep"
            );

            // Offscreen (clipped out) -> 0 repaints and !skeleton_shown.
            let mut off_out = egui::FullOutput::default();
            for step in 1..=3 {
                off_out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(1.0 + f64::from(step) * 0.1),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(Frame::NONE)
                            .show(ctx, |ui| {
                                ui.set_clip_rect(Rect::from_min_size(Pos2::ZERO, vec2(100.0, 40.0)));
                                ui.add_space(200.0);
                                render_skeleton_square_card_shelf(ui, &theme, 142.0, 204.0, 128.0, 4);
                            });
                    },
                );
            }
            assert!(!skeleton_shown(&ctx));
            assert_eq!(
                off_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
                Duration::MAX
            );

            // Loaded content (no skeleton rendered) -> 0 repaints and !skeleton_shown.
            let mut loaded_out = egui::FullOutput::default();
            for step in 1..=3 {
                loaded_out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(1.5 + f64::from(step) * 0.1),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(Frame::NONE)
                            .show(ctx, |ui| {
                                ui.label("Loaded content");
                            });
                    },
                );
            }
            assert!(!skeleton_shown(&ctx));
            assert_eq!(
                loaded_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
                Duration::MAX
            );
        }
    }

    #[test]
    fn spicy_square_card_renders_bare_24px_centered_play_resting_shadow_and_dim() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Spicy,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 320.0));

        // At rest: resting shadow mesh emitted, zero outer card box, zero Play badge circle.
        let rest_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ctx, |ui| {
                        let _ = render_square_track_card_ex(
                            ui,
                            &theme,
                            &mut artwork,
                            "spicy_card_test",
                            "Spicy Track",
                            "Spicy Artist",
                            None,
                            false,
                            false,
                            false,
                        );
                    });
            },
        );
        let has_resting_shadow = rest_out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Rect(r) => r.blur_width > 0.0 && r.fill == unorm_black(0.30),
            _ => false,
        });
        assert!(has_resting_shadow, "Spicy shadow_rest must emit resting shadow rect");
        assert!(
            !rest_out
                .shapes
                .iter()
                .any(|cs| matches!(&cs.shape, egui::Shape::Circle(_))),
            "Spicy card at rest must emit zero Play badge circles"
        );

        // Hover at artwork center -> 0.50 image dim veil + bare 24px Play triangle (no circle fill).
        let center_pos = pos2(SQUARE_CARD_ART * 0.5, SQUARE_CARD_ART * 0.5);
        let mut hover_out = egui::FullOutput::default();
        for step in 1..=4 {
            hover_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(f64::from(step) * 0.15),
                    events: vec![egui::Event::PointerMoved(center_pos)],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ctx, |ui| {
                            let _ = render_square_track_card_ex(
                                ui,
                                &theme,
                                &mut artwork,
                                "spicy_card_test",
                                "Spicy Track",
                                "Spicy Artist",
                                None,
                                false,
                                false,
                                false,
                            );
                        });
                },
            );
        }
        assert!(
            hover_out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Rect(r) => {
                    (r.rect.width() - SQUARE_CARD_ART).abs() < 12.0 && r.fill == unorm_black(0.50)
                }
                _ => false,
            }),
            "Spicy card hover must apply 0.50 image_dim veil"
        );
        assert!(
            !hover_out
                .shapes
                .iter()
                .any(|cs| matches!(&cs.shape, egui::Shape::Circle(_))),
            "Spicy CardPlayStyle::BareCenter must emit ZERO circular Play badge"
        );
        let has_centered_play_icon = hover_out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Mesh(m) if m.vertices.len() == 4 => {
                let cx = m.vertices.iter().map(|v| v.pos.x).sum::<f32>() / 4.0;
                let cy = m.vertices.iter().map(|v| v.pos.y).sum::<f32>() / 4.0;
                m.vertices.iter().all(|v| v.color == Color32::WHITE)
                    && (cx - center_pos.x).abs() < 2.0
                    && (cy - center_pos.y).abs() < 2.0
            }
            _ => false,
        });
        assert!(
            has_centered_play_icon,
            "Spicy card hover must render bare Play icon centered on artwork"
        );
    }

    #[test]
    fn square_card_two_line_title_and_artist_keep_positive_bottom_clearance_across_all_presets() {
        use crate::ui::classic::preset::ThemeMode;
        use crate::ui::fonts::install_fonts;

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(420.0, 360.0));

        let long_title =
            "Bông Tuyết Mùa Đông Trên Phố Xa Lạ — Extended Acoustic Midnight Session Vol. 4";
        let long_artist = "Nguyễn Trần Trung Quân feat. Hoàng Dũng & Vũ.";

        for preset in PresetId::ALL {
            for mode in [ThemeMode::Dark, ThemeMode::Light] {
                let is_light = mode == ThemeMode::Light;
                let mut theme = BongTheme::from_appearance(
                    &AppearanceConfig {
                        preset,
                        theme_mode: mode,
                        ..Default::default()
                    },
                    None,
                    Color32::from_rgb(0x60, 0xCD, 0xFF),
                    is_light,
                );
                install_fonts(&ctx, theme.classic.font, theme.classic.all_bold);

                // Check natural preset plus an explicit boxed Clarity check (`card_fill`/`card_stroke` > 0).
                let variants: &[(&str, BongTheme)] = if preset == PresetId::Clarity {
                    let mut boxed_clarity = theme;
                    boxed_clarity.classic.card_fill = 0.05;
                    boxed_clarity.classic.card_stroke = 0.07;
                    &[("natural", theme), ("boxed", boxed_clarity)]
                } else {
                    let _ = &mut theme;
                    &[("natural", theme)]
                };

                for (tag, th) in variants {
                    for (case_tag, title_in, artist_in) in [
                        ("wrapped", long_title, long_artist),
                        (
                            "unbroken_and_newlines",
                            "very_long_unbroken_soundcloud_upload_title_final_master_v3_2026_edit\nExtraLine",
                            "ArtistOne_WithVeryLongUnbrokenHandleName_Official\nSecondArtistLine",
                        ),
                    ] {
                        let mut allocated_card = Rect::NOTHING;
                        let out = ctx.run(
                            egui::RawInput {
                                screen_rect: Some(screen),
                                time: Some(1.0),
                                ..Default::default()
                            },
                            |ctx| {
                                egui::CentralPanel::default()
                                    .frame(Frame::NONE)
                                    .show(ctx, |ui| {
                                        let inner = ui.horizontal(|ui| {
                                            let _ = render_square_track_card_ex(
                                                ui,
                                                th,
                                                &mut artwork,
                                                ("two_line_clearance", preset, is_light, *tag, case_tag),
                                                title_in,
                                                artist_in,
                                                None,
                                                false,
                                                false,
                                                true,
                                            );
                                        });
                                        allocated_card = inner.response.rect;
                                    });
                            },
                        );

                        let texts: Vec<&egui::epaint::TextShape> = out
                            .shapes
                            .iter()
                            .filter_map(|cs| match &cs.shape {
                                egui::Shape::Text(t) => Some(t),
                                _ => None,
                            })
                            .collect();
                        assert!(
                            texts.len() >= 2,
                            "{preset:?} {mode:?} ({tag}/{case_tag}) expected title + artist text shapes"
                        );
                        // Title is above artist vertically.
                        let mut sorted_texts = texts;
                        sorted_texts.sort_by(|a, b| a.pos.y.total_cmp(&b.pos.y));
                        let artist_shape = sorted_texts.last().expect("artist shape");
                        let title_shape = sorted_texts[sorted_texts.len() - 2];

                        assert!(
                            title_shape.galley.rows.len() <= 2,
                            "{preset:?} {mode:?} ({tag}/{case_tag}) title exceeded 2 rows: {}",
                            title_shape.galley.rows.len()
                        );
                        assert_eq!(
                            title_shape.galley.rows.len(),
                            2,
                            "{preset:?} {mode:?} ({tag}/{case_tag}) overflowing title must wrap to 2 rows"
                        );
                        assert!(
                            title_shape.galley.size().x <= SQUARE_CARD_ART + 1.0,
                            "{preset:?} {mode:?} ({tag}/{case_tag}) title width {} overflowed art width {}",
                            title_shape.galley.size().x,
                            SQUARE_CARD_ART
                        );
                        assert_eq!(
                            artist_shape.galley.rows.len(),
                            1,
                            "{preset:?} {mode:?} ({tag}/{case_tag}) artist must stay strictly 1 row"
                        );
                        assert!(
                            title_shape
                                .galley
                                .rows
                                .last()
                                .is_some_and(|r| r.glyphs.iter().any(|g| g.chr == '…')),
                            "{preset:?} {mode:?} ({tag}/{case_tag}) overflowing 2-line title must end with ellipsis"
                        );
                        assert!(
                            artist_shape.galley.rows[0]
                                .glyphs
                                .iter()
                                .any(|g| g.chr == '…'),
                            "{preset:?} {mode:?} ({tag}/{case_tag}) overflowing 1-line artist must end with ellipsis"
                        );
                        let expected_sz = square_card_size(&ctx, th);
                        assert!(
                            (allocated_card.size() - expected_sz).length() < 0.5,
                            "{preset:?} {mode:?} ({tag}/{case_tag}) allocated {:?} != square_card_size {:?}",
                            allocated_card.size(),
                            expected_sz
                        );

                        let artist_bottom = artist_shape.pos.y + artist_shape.galley.size().y;
                        let is_boxed =
                            th.classic.card_fill > 0.0 || th.classic.card_stroke > 0.0;
                        let min_clearance = if is_boxed { 6.0 } else { 4.0 };
                        let clearance = allocated_card.bottom() - artist_bottom;
                        assert!(
                            clearance >= min_clearance - 0.5,
                            "{preset:?} {mode:?} ({tag}/{case_tag}) bottom clearance {clearance:.2}px < {min_clearance:.1}px (card_h={:.1}, artist_bottom={artist_bottom:.2})",
                            allocated_card.height()
                        );

                        if is_boxed {
                            let outer_box = out
                                .shapes
                                .iter()
                                .find_map(|cs| match &cs.shape {
                                    egui::Shape::Rect(r)
                                        if (r.rect.width() - allocated_card.width()).abs()
                                            < 0.5
                                            && r.rect.height() >= 180.0 =>
                                    {
                                        Some(r.rect)
                                    }
                                    _ => None,
                                })
                                .expect("boxed preset outer card rect");
                            let border_clearance = (outer_box.bottom() - 1.0) - artist_bottom;
                            assert!(
                                border_clearance >= 5.0,
                                "{preset:?} {mode:?} ({tag}/{case_tag}) artist too close to 1px bottom border: {border_clearance:.2}px"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn vertical_click_drag_and_scrollbar_drag_work_on_frame_1_without_wheel() {
        use bong::audio::AudioState;
        use bong::models::{EXPLORE_VIBES, RepeatMode};
        use std::sync::Arc;
        use crate::ui::classic::chrome::render_floating_search_header;
        use crate::ui::classic::pages::explore::render_explore_view;
        use crate::ui::classic::queue::render_queue_drawer;
        use crate::ui::classic::shelf;
        use crate::ui::state::{ExploreState, SearchBarState, WindowActions};

        let make_audio_state = |q: Vec<Track>| AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: q.first().cloned(),
            loading_track: None,
            queue: Arc::from(q),
            queue_index: Some(0),
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            active_stream_preset: None,
            last_error: None,
        };

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1160.0, 740.0));
        let tracks: Vec<Track> = (0..28_u64).map(sample_track).collect();
        let liked = HashSet::new();

        let mut explore_state = ExploreState::default();
        let vibe_id = EXPLORE_VIBES[0].id;
        explore_state.selected_vibe_id = vibe_id;
        explore_state.tracks_by_vibe.insert(vibe_id, tracks.clone());

        let run_explore_case = || {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let theme = BongTheme::from_preset(ThemePreset::BongWarm);
            theme.apply(&ctx);
            (
                ctx,
                theme,
                make_audio_state(Vec::new()),
                ArtworkCache::new(reqwest::Client::new(), rt.handle().clone()),
                SearchBarState::default(),
            )
        };

        // 1) True Frame-1 vertical content click-drag on Explore (0 prior wheel events, 0 warmup frames):
        {
            let (ctx, theme, audio_state, mut artwork, mut search_bar) = run_explore_case();
            let mut run_pass = |t: f64, reset: bool, events: Vec<egui::Event>| {
                let mut scrolled_y = 0.0_f32;
                let mut view_actions = ViewsActions::default();
                let mut win_actions = WindowActions::default();
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(t),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        shelf::begin_frame(ctx);
                        let mut panel_rect = screen;
                        egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                            panel_rect = ui.max_rect();
                            let (act, sy, _) = render_explore_view(
                                ui,
                                &theme,
                                &audio_state,
                                &explore_state,
                                &liked,
                                reset,
                                &mut artwork,
                            );
                            view_actions = act;
                            scrolled_y = sy;
                        });
                        let _ = render_floating_search_header(
                            ctx,
                            &theme,
                            panel_rect,
                            &mut search_bar,
                            false,
                            scrolled_y,
                            &mut win_actions,
                        );
                    },
                );
                (scrolled_y, view_actions, win_actions)
            };

            // Pass 0: initial layout with reset_scroll = true (simulating fresh tab open, 0 wheel events).
            let (y0, _, _) = run_pass(0.0, true, Vec::new());
            assert_eq!(y0, 0.0);

            // Frame 1: immediate press + vertical drag upward on page content (0 wheel events).
            let start = pos2(420.0, 520.0);
            let end = pos2(420.0, 410.0);
            let (y1, act1, win1) = run_pass(
                0.016,
                false,
                vec![
                    egui::Event::PointerMoved(start),
                    egui::Event::PointerButton {
                        pos: start,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerMoved(end),
                ],
            );
            assert!(
                y1 >= 90.0,
                "Frame-1 vertical click-drag without wheel must move scroll offset immediately, got {y1}"
            );
            assert!(!win1.start_drag);
            assert!(act1.set_queue_and_play.is_none());
        }

        // 2) Vertical scrollbar thumb drag at offset.y == 0.0 (inside y = 34..58 below notch, 0 wheel events):
        {
            let (ctx, theme, audio_state, mut artwork, mut search_bar) = run_explore_case();
            let mut run_pass = |t: f64, events: Vec<egui::Event>| {
                let mut scrolled_y = 0.0_f32;
                let mut win_actions = WindowActions::default();
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(t),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        shelf::begin_frame(ctx);
                        let mut panel_rect = screen;
                        egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                            panel_rect = ui.max_rect();
                            let (_, sy, _) = render_explore_view(
                                ui,
                                &theme,
                                &audio_state,
                                &explore_state,
                                &liked,
                                false,
                                &mut artwork,
                            );
                            scrolled_y = sy;
                        });
                        let _ = render_floating_search_header(
                            ctx,
                            &theme,
                            panel_rect,
                            &mut search_bar,
                            false,
                            scrolled_y,
                            &mut win_actions,
                        );
                    },
                );
                (scrolled_y, win_actions)
            };

            let _ = run_pass(0.0, Vec::new());
            // Grab thumb near top of scrollbar track (x = 1152, y = 44) and drag down to y = 140 on Frame 1.
            let thumb_start = pos2(screen.right() - 8.0, 44.0);
            let thumb_end = pos2(screen.right() - 8.0, 140.0);
            let (y1, win1) = run_pass(
                0.016,
                vec![
                    egui::Event::PointerMoved(thumb_start),
                    egui::Event::PointerButton {
                        pos: thumb_start,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerMoved(thumb_end),
                ],
            );
            assert!(
                !win1.start_drag,
                "grabbing vertical scrollbar thumb at y=44 must NOT trigger top-bar window drag"
            );
            assert!(
                y1 > 80.0,
                "Frame-1 vertical scrollbar thumb drag at offset 0 must scroll immediately without wheel, got {y1}"
            );
        }

        // 3) Settled SmoothShelf vertical drag handoff + horizontal fling & card click preservation (0 wheel events):
        {
            let (ctx, theme, audio_state, mut artwork, mut search_bar) = run_explore_case();
            let mut run_pass = |t: f64, events: Vec<egui::Event>| {
                let mut scrolled_y = 0.0_f32;
                let mut view_actions = ViewsActions::default();
                let mut win_actions = WindowActions::default();
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(t),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        shelf::begin_frame(ctx);
                        let mut panel_rect = screen;
                        egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                            panel_rect = ui.max_rect();
                            let (act, sy, _) = render_explore_view(
                                ui,
                                &theme,
                                &audio_state,
                                &explore_state,
                                &liked,
                                false,
                                &mut artwork,
                            );
                            view_actions = act;
                            scrolled_y = sy;
                        });
                        let _ = render_floating_search_header(
                            ctx,
                            &theme,
                            panel_rect,
                            &mut search_bar,
                            false,
                            scrolled_y,
                            &mut win_actions,
                        );
                    },
                );
                (scrolled_y, view_actions)
            };

            // Two passes so overflowing SmoothShelf registers its own Sense::drag() rect (live settled state, 0 wheel events).
            let _ = run_pass(0.0, Vec::new());
            let _ = run_pass(0.016, Vec::new());

            // Drag vertically starting right on top of `explore_highlight_cards_shelf` (y = 350 -> 250, both inside shelf).
            let card_pt = pos2(120.0, 350.0);
            let (y_vdrag, act_vdrag) = run_pass(
                0.032,
                vec![
                    egui::Event::PointerMoved(card_pt),
                    egui::Event::PointerButton {
                        pos: card_pt,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerMoved(pos2(120.0, 250.0)),
                ],
            );
            assert!(
                y_vdrag >= 85.0,
                "vertical drag starting on SmoothShelf must hand off and scroll vertically immediately, got {y_vdrag}"
            );
            assert_eq!(
                shelf_scroll_offset_and_id(&ctx, "explore_highlight_cards_shelf").0,
                0.0,
                "vertical drag handoff must not shift horizontal shelf offset"
            );
            assert!(act_vdrag.set_queue_and_play.is_none());

            // Continue vertical drag on next frame after handoff, then release without triggering card click.
            let (y_vdrag2, _) = run_pass(0.048, vec![egui::Event::PointerMoved(pos2(120.0, 190.0))]);
            assert!(
                y_vdrag2 > y_vdrag + 45.0,
                "continued vertical drag after SmoothShelf handoff must keep scrolling ({y_vdrag} -> {y_vdrag2})"
            );
            let (_, act_rel) = run_pass(
                0.064,
                vec![egui::Event::PointerButton {
                    pos: pos2(120.0, 190.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            assert!(act_rel.set_queue_and_play.is_none());

            // Scroll back to top via drag so shelf is in view, then verify horizontal SmoothShelf drag AND card click still work.
            let _ = run_pass(
                0.200,
                vec![
                    egui::Event::PointerMoved(pos2(300.0, 120.0)),
                    egui::Event::PointerButton {
                        pos: pos2(300.0, 120.0),
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerMoved(pos2(300.0, 360.0)),
                ],
            );
            let _ = run_pass(
                0.216,
                vec![egui::Event::PointerButton {
                    pos: pos2(300.0, 360.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            let _ = run_pass(0.400, Vec::new());

            // Horizontal drag on SmoothShelf moves shelf_x > 0 without moving vertical scroll.
            let y_before_h = run_pass(0.416, Vec::new()).0;
            let h_start = pos2(320.0, 300.0);
            let (y_after_h, _) = run_pass(
                0.432,
                vec![
                    egui::Event::PointerMoved(h_start),
                    egui::Event::PointerButton {
                        pos: h_start,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerMoved(pos2(200.0, 300.0)),
                ],
            );
            let _ = run_pass(
                0.448,
                vec![egui::Event::PointerButton {
                    pos: pos2(200.0, 300.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            assert!(
                shelf_scroll_offset_and_id(&ctx, "explore_highlight_cards_shelf").0 >= 80.0,
                "horizontal SmoothShelf drag must remain intact"
            );
            assert!((y_after_h - y_before_h).abs() < 0.5);

            // Stationary click on a visible shelf card triggers playback cleanly.
            let click_pt = pos2(240.0, 300.0);
            let _ = run_pass(
                0.800,
                vec![
                    egui::Event::PointerMoved(click_pt),
                    egui::Event::PointerButton {
                        pos: click_pt,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            let (_, act_click) = run_pass(
                0.816,
                vec![egui::Event::PointerButton {
                    pos: click_pt,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            assert!(
                act_click.set_queue_and_play.is_some(),
                "card click inside SmoothShelf must still fire set_queue_and_play"
            );
        }

        // 4) Queue drawer Frame-1 vertical click-drag without wheel:
        {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let mut theme = BongTheme::from_preset(ThemePreset::BongWarm);
            theme.anim_speed = 0.0; // open drawer immediately on Pass 0
            theme.apply(&ctx);
            let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
            let mut width = 340.0_f32;
            let q_state = make_audio_state(tracks);

            let mut run_q = |t: f64, events: Vec<egui::Event>| {
                let mut win_actions = WindowActions::default();
                let mut q_actions = ViewsActions::default();
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(t),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        shelf::begin_frame(ctx);
                        let (act, _, _, _) = render_queue_drawer(
                            ctx,
                            &theme,
                            &q_state,
                            &liked,
                            &mut artwork,
                            true,
                            0.0,
                            &mut width,
                            &mut win_actions,
                        );
                        q_actions = act;
                    },
                );
                let q_y = ctx
                    .data(|d| d.get_temp::<f32>(Id::new("bong_queue_drawer_scroll_y")))
                    .unwrap_or(0.0);
                (q_y, q_actions)
            };

            let (qy0, _) = run_q(0.0, Vec::new());
            assert_eq!(qy0, 0.0);
            let q_start = pos2(960.0, 420.0);
            let (qy1, qact1) = run_q(
                0.016,
                vec![
                    egui::Event::PointerMoved(q_start),
                    egui::Event::PointerButton {
                        pos: q_start,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerMoved(pos2(960.0, 300.0)),
                ],
            );
            assert!(
                qy1 >= 90.0,
                "Queue Frame-1 vertical click-drag without wheel must scroll immediately, got {qy1}"
            );
            assert!(qact1.play_queue_index.is_none() && !qact1.toggle_pause);
        }

        // 5) Non-scrollable container must not capture drag, show grabbing cursor, or coast-repaint:
        {
            let ctx = egui::Context::default();
            let run_non_scroll = |t: f64, events: Vec<egui::Event>| {
                let mut scroll_y = 0.0_f32;
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(t),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        shelf::begin_frame(ctx);
                        egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                            let so = show_vertical_scroll(ui, "non_scroll_test", false, |ui| {
                                ui.add_space(120.0);
                            });
                            scroll_y = so.state.offset.y;
                        });
                    },
                );
                (scroll_y, out)
            };
            let _ = run_non_scroll(0.0, Vec::new());
            let start = pos2(300.0, 400.0);
            let (sy1, out1) = run_non_scroll(
                0.016,
                vec![
                    egui::Event::PointerMoved(start),
                    egui::Event::PointerButton {
                        pos: start,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerMoved(pos2(300.0, 220.0)),
                ],
            );
            assert_eq!(sy1, 0.0);
            assert_ne!(out1.platform_output.cursor_icon, CursorIcon::Grabbing);
            let _ = run_non_scroll(
                0.032,
                vec![egui::Event::PointerButton {
                    pos: pos2(300.0, 220.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            assert!(
                !shelf::is_active(&ctx),
                "non-scrollable container must not mark scroll active on flick release"
            );
            let _ = run_non_scroll(0.048, Vec::new());
            let (_, out_idle) = run_non_scroll(0.25, Vec::new());
            assert!(
                !shelf::is_active(&ctx)
                    && out_idle.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                        == std::time::Duration::MAX,
                "non-scrollable container must settle cleanly to zero-Hz idle without coast repaints"
            );
        }
    }

    #[test]
    fn offscreen_artwork_cards_and_avatars_do_not_enqueue_fetches_until_near_viewport() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(crate::ui::classic::theme::ThemePreset::BongWarm);
        let mut cache = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());

        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    // Far below the fold (> ARTWORK_PRELOAD_MARGIN_Y) -> must NOT enqueue.
                    let below_fold = Rect::from_min_size(
                        pos2(24.0, screen.max.y + ARTWORK_PRELOAD_MARGIN_Y + 200.0),
                        vec2(160.0, 160.0),
                    );
                    paint_artwork_thumb_at(
                        ui,
                        &mut cache,
                        Some("https://i1.sndcdn.com/artworks-offscreen-below-t300x300.jpg"),
                        Some('B'),
                        below_fold,
                        CornerRadius::same(8),
                        &theme,
                        uv,
                    );

                    // Far past right edge (> ARTWORK_PRELOAD_MARGIN_X) -> must NOT enqueue.
                    let right_offscreen = Rect::from_min_size(
                        pos2(screen.max.x + ARTWORK_PRELOAD_MARGIN_X + 200.0, 40.0),
                        vec2(160.0, 160.0),
                    );
                    paint_artwork_thumb_at(
                        ui,
                        &mut cache,
                        Some("https://i1.sndcdn.com/artworks-offscreen-right-t300x300.jpg"),
                        Some('R'),
                        right_offscreen,
                        CornerRadius::same(8),
                        &theme,
                        uv,
                    );

                    // Off-screen avatar -> must NOT enqueue.
                    ui.scope_builder(
                        egui::UiBuilder::new().max_rect(below_fold),
                        |ui| {
                            paint_avatar(
                                ui,
                                &mut cache,
                                Some("https://i1.sndcdn.com/avatars-offscreen-t300x300.jpg"),
                                48.0,
                                &theme,
                            );
                        },
                    );
                    assert_eq!(
                        cache.in_flight_len(),
                        0,
                        "off-screen covers and avatars must not enqueue artwork fetches"
                    );

                    // Inverted/empty clip rect (e.g. horizontal shelf below vertical fold) -> must NOT enqueue.
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(below_fold));
                    child.set_clip_rect(Rect::from_min_max(pos2(0.0, 800.0), pos2(800.0, 600.0)));
                    assert!(!is_artwork_rect_visible(&child, below_fold));

                    // Visible on-screen card + within horizontal preload margin -> DO enqueue.
                    let visible = Rect::from_min_size(pos2(24.0, 40.0), vec2(160.0, 160.0));
                    paint_artwork_thumb_at(
                        ui,
                        &mut cache,
                        Some("https://i1.sndcdn.com/artworks-visible-1-t300x300.jpg"),
                        Some('V'),
                        visible,
                        CornerRadius::same(8),
                        &theme,
                        uv,
                    );
                    let preload_right = Rect::from_min_size(
                        pos2(screen.max.x + 60.0, 40.0),
                        vec2(160.0, 160.0),
                    );
                    paint_artwork_thumb_at(
                        ui,
                        &mut cache,
                        Some("https://i1.sndcdn.com/artworks-preload-2-t300x300.jpg"),
                        Some('P'),
                        preload_right,
                        CornerRadius::same(8),
                        &theme,
                        uv,
                    );
                    assert_eq!(
                        cache.in_flight_len(),
                        2,
                        "visible and preload-margin covers must enqueue artwork fetches"
                    );
                });
            },
        );
    }
}
