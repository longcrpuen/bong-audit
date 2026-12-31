//! Staggered scroll-reveal cascade arrival animation (`ytm-rs` contract):
//! items lay out in-place while their rendered shapes rise smoothly from below and fade in
//! the exact frame their section enters the visible viewport.

use std::cell::Cell;
use std::collections::HashMap;
use std::hash::Hash;

use egui::{Id, Rect, Shape, emath::TSTransform, vec2};

pub const FADE: f64 = 0.86;
pub const STEP: f64 = 0.045;
pub const MAX_SEQ: usize = 14;
pub const SLOWEST: f64 = 1.5;
pub const RISE: f32 = 16.0;
const MAX_TRACKED_GROUPS: usize = 512;

#[derive(Clone, Copy)]
struct ArriveFrameCache {
    pass: u64,
    now: f64,
    k: f64,
    anim_speed: f32,
    active_marked: bool,
}

impl Default for ArriveFrameCache {
    fn default() -> Self {
        Self {
            pass: u64::MAX,
            now: 0.0,
            k: 1.0,
            anim_speed: 1.0,
            active_marked: false,
        }
    }
}

thread_local! {
    /// Per-frame read-through cache avoiding repeated `ctx.data` locks inside `arrive::item`.
    static FRAME_CACHE: Cell<ArriveFrameCache> = Cell::new(ArriveFrameCache::default());
}

#[derive(Clone)]
struct Shown {
    page_at: Option<f64>,
    groups: HashMap<Id, f64>,
    active: bool,
    anim_speed: f32,
    preset_motion: f32,
}

impl Default for Shown {
    fn default() -> Self {
        Self {
            page_at: None,
            groups: HashMap::new(),
            active: false,
            anim_speed: 1.0,
            preset_motion: 1.0,
        }
    }
}

fn state_id() -> Id {
    Id::new("bong_arrive_state")
}

fn group_id(key: impl Hash) -> Id {
    Id::new(("bong_arrive_group", key))
}

/// Effective cascade duration multiplier combining user animation speed and preset motion.
pub fn speed(anim_speed: f32, preset_motion: f32) -> f64 {
    let anim = if anim_speed.is_finite() {
        anim_speed
    } else {
        1.0
    };
    let motion = if preset_motion.is_finite() {
        preset_motion
    } else {
        1.0
    };
    let fast = f64::from(anim.clamp(0.05, 2.0));
    f64::from(motion.max(0.1)).min(SLOWEST) / fast
}

/// Clears the per-frame active animation flag while preserving `anim_speed` and `preset_motion`.
#[cfg(test)]
pub fn begin_frame(ctx: &egui::Context) {
    let now = ctx.input(|i| i.time);
    let (k, anim_speed) = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<Shown>(state_id());
        state.active = false;
        let k = speed(state.anim_speed, state.preset_motion);
        (k, state.anim_speed)
    });
    FRAME_CACHE.with(|c| {
        c.set(ArriveFrameCache {
            pass: ctx.cumulative_pass_nr(),
            now,
            k,
            anim_speed,
            active_marked: false,
        });
    });
}

/// Updates `anim_speed` and clears the per-frame active animation flag before UI rendering begins.
pub fn begin_frame_with_speed(ctx: &egui::Context, anim_speed: f32) {
    let anim_speed = if anim_speed.is_finite() {
        anim_speed.clamp(0.0, 2.0)
    } else {
        1.0
    };
    let now = ctx.input(|i| i.time);
    let k = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<Shown>(state_id());
        state.anim_speed = anim_speed;
        state.active = false;
        speed(state.anim_speed, state.preset_motion)
    });
    FRAME_CACHE.with(|c| {
        c.set(ArriveFrameCache {
            pass: ctx.cumulative_pass_nr(),
            now,
            k,
            anim_speed,
            active_marked: false,
        });
    });
}

/// Resets all groups when navigating to a different page.
pub fn page(ctx: &egui::Context, page_changed_at: f64) {
    let reset = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<Shown>(state_id());
        if state.page_at != Some(page_changed_at) {
            state.page_at = Some(page_changed_at);
            state.groups.clear();
            state.active = false;
            true
        } else {
            false
        }
    });
    if reset {
        let pass = ctx.cumulative_pass_nr();
        FRAME_CACHE.with(|c| {
            let mut cur = c.get();
            if cur.pass == pass {
                cur.active_marked = false;
                c.set(cur);
            } else {
                c.set(ArriveFrameCache::default());
            }
        });
    }
}

/// Restarts a single group the next time it is visible.
pub fn reset_group(ctx: &egui::Context, key: impl Hash) {
    let id = group_id(key);
    ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<Shown>(state_id());
        state.groups.remove(&id);
        state.active = true;
    });
}

/// Returns `true` if any arriving item animated during the current frame.
pub fn is_active(ctx: &egui::Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    if FRAME_CACHE.with(|c| {
        let cur = c.get();
        cur.pass == pass && cur.anim_speed <= 0.01
    }) {
        return false;
    }
    ctx.data(|d| {
        d.get_temp::<Shown>(state_id())
            .is_some_and(|state| state.active)
    })
}

/// Records and returns the first-visible timestamp for a logical stagger group (`ytm-rs` contract).
/// While a section is still outside the visible clip rect (e.g. below the fold), returns `None`
/// without recording a timestamp early. The exact frame it scrolls into view, stamps and returns `Some(now)`.
pub fn group(ui: &egui::Ui, key: impl Hash) -> Option<f64> {
    let pass = ui.ctx().cumulative_pass_nr();
    let cached = FRAME_CACHE.with(|c| {
        let cur = c.get();
        (cur.pass == pass).then_some(cur)
    });
    if let Some(c) = cached {
        if c.anim_speed <= 0.01 {
            return None;
        }
    }

    let id = group_id(key);
    let now = cached.map_or_else(|| ui.input(|i| i.time), |c| c.now);

    let (anim_speed, existing) = ui.ctx().data(|d| {
        d.get_temp::<Shown>(state_id())
            .map_or((1.0, None), |s| (s.anim_speed, s.groups.get(&id).copied()))
    });

    if anim_speed <= 0.01 {
        return None;
    }
    if let Some(since) = existing {
        return Some(since);
    }

    if !ui.clip_rect().is_positive() {
        return None;
    }
    let probe = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width().max(1.0), 24.0));
    if !ui.is_rect_visible(probe) {
        return None;
    }

    Some(ui.ctx().data_mut(|d| {
        let state = d.get_temp_mut_or_default::<Shown>(state_id());
        if state.groups.len() >= MAX_TRACKED_GROUPS && !state.groups.contains_key(&id) {
            // Treat invalid timestamps as oldest. Break ties by ID for groups first seen together.
            let oldest = state
                .groups
                .iter()
                .min_by(|(a_id, a), (b_id, b)| {
                    let timestamp = |t: f64| if t.is_nan() { f64::NEG_INFINITY } else { t };
                    timestamp(**a)
                        .total_cmp(&timestamp(**b))
                        .then_with(|| a_id.value().cmp(&b_id.value()))
                })
                .map(|(&id, _)| id);
            if let Some(oldest) = oldest {
                state.groups.remove(&oldest);
            }
        }
        *state.groups.entry(id).or_insert(now)
    }))
}

pub fn ease_out_quint(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv.powi(5)
}

pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = (edge1 - edge0).max(f32::EPSILON);
    let t = ((x - edge0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn progress_with_speed(elapsed_secs: f64, seq: usize, k: f64) -> f32 {
    let k = if k.is_finite() { k.max(f64::EPSILON) } else { 1.0 };
    let delay = seq.min(MAX_SEQ) as f64 * STEP * k;
    ((elapsed_secs - delay) / (FADE * k)).clamp(0.0, 1.0) as f32
}

#[cfg(test)]
pub fn progress(elapsed_secs: f64, seq: usize) -> f32 {
    progress_with_speed(elapsed_secs, seq, 1.0)
}

/// Lays out `add` in-place at its final rect and translates only its emitted shapes while arriving.
pub fn item<R>(
    ui: &mut egui::Ui,
    since: Option<f64>,
    seq: usize,
    rise: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let Some(since_time) = since else {
        return add(ui);
    };

    let pass = ui.ctx().cumulative_pass_nr();
    let cached = FRAME_CACHE.with(|c| {
        let cur = c.get();
        (cur.pass == pass).then_some(cur)
    });
    let (k, now) = if let Some(c) = cached {
        if c.anim_speed <= 0.01 {
            return add(ui);
        }
        (c.k, c.now)
    } else {
        let (anim_speed, preset_motion) = ui.ctx().data(|d| {
            d.get_temp::<Shown>(state_id())
                .map_or((1.0, 1.0), |s| (s.anim_speed, s.preset_motion))
        });
        if anim_speed <= 0.01 {
            return add(ui);
        }
        (speed(anim_speed, preset_motion), ui.input(|i| i.time))
    };

    let elapsed = (now - since_time).max(0.0);
    let p = progress_with_speed(elapsed, seq, k);
    if p >= 1.0 {
        return add(ui);
    }

    let need_mark_active = cached.is_none_or(|c| !c.active_marked);
    if need_mark_active {
        ui.ctx().data_mut(|d| {
            d.get_temp_mut_or_default::<Shown>(state_id()).active = true;
        });
        if let Some(mut c) = cached {
            c.active_marked = true;
            FRAME_CACHE.with(|cell| cell.set(c));
        }
    }
    ui.ctx().request_repaint();

    let layer = ui.layer_id();
    let start = ui.painter().add(Shape::Noop);
    let dy = rise * (1.0 - ease_out_quint(p));
    let opacity = smoothstep(0.0, 0.85, p);

    let prev_clip = ui.clip_rect();
    let prev_opacity = ui.opacity();
    ui.set_clip_rect(prev_clip.translate(vec2(0.0, -dy)));
    ui.multiply_opacity(opacity);
    let ret = add(ui);
    ui.set_clip_rect(prev_clip);
    ui.set_opacity(prev_opacity);

    if dy > 0.0 {
        ui.ctx().graphics_mut(|g| {
            let list = g.entry(layer);
            let end = list.next_idx();
            list.transform_range(start, end, TSTransform::from_translation(vec2(0.0, dy)));
        });
    }

    ret
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fonts::configure_vietnamese_fonts;

    #[test]
    fn progress_respects_stagger_and_max_seq_cap() {
        assert!((FADE - 0.86).abs() < f64::EPSILON);
        assert!((STEP - 0.045).abs() < f64::EPSILON);
        assert_eq!(MAX_SEQ, 14);

        assert_eq!(progress(0.0, 0), 0.0);
        assert!(progress(STEP, 0) > 0.0);
        assert_eq!(progress(STEP, 1), 0.0);
        assert!(progress(STEP * 2.0 + 0.1, 2) > 0.0);
        assert!(progress(0.2, 0) > progress(0.2, 2));
        assert_eq!(progress(FADE, 0), 1.0);
        assert_eq!(progress(1.0, MAX_SEQ + 10), progress(1.0, MAX_SEQ));
        assert_eq!(
            progress(FADE + MAX_SEQ as f64 * STEP + 0.01, MAX_SEQ + 5),
            1.0
        );
    }

    #[test]
    fn group_tracking_evicts_oldest_and_retains_recent_arrivals() {
        let ctx = egui::Context::default();
        let total = MAX_TRACKED_GROUPS + 8;
        for key in 0..total {
            let now = key as f64;
            let _ = ctx.run(
                egui::RawInput { time: Some(now), ..Default::default() },
                |ctx| {
                    begin_frame(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert_eq!(group(ui, key), Some(now));
                    });
                },
            );
            ctx.data(|d| {
                let state = d.get_temp::<Shown>(state_id()).unwrap();
                assert_eq!(state.groups.len(), (key + 1).min(MAX_TRACKED_GROUPS));
            });
        }
        ctx.data(|d| {
            let state = d.get_temp::<Shown>(state_id()).unwrap();
            for key in 0..total {
                let expected = (key >= total - MAX_TRACKED_GROUPS).then_some(key as f64);
                assert_eq!(state.groups.get(&group_id(key)).copied(), expected);
            }
        });
    }

    #[test]
    fn page_reset_replays_groups_on_navigation() {
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0))),
            time: Some(0.0),
            ..Default::default()
        };
        let _ = ctx.run(raw.clone(), |ctx| {
            begin_frame(ctx);
            page(ctx, 0.0);
            egui::CentralPanel::default().show(ctx, |ui| {
                assert_eq!(group(ui, "replay_group"), Some(0.0));
            });
        });

        raw.time = Some(2.0);
        let _ = ctx.run(raw.clone(), |ctx| {
            begin_frame(ctx);
            page(ctx, 0.0);
            egui::CentralPanel::default().show(ctx, |ui| {
                assert_eq!(group(ui, "replay_group"), Some(0.0));
            });
        });

        page(&ctx, 2.0);
        let _ = ctx.run(raw, |ctx| {
            begin_frame(ctx);
            page(ctx, 2.0);
            egui::CentralPanel::default().show(ctx, |ui| {
                assert_eq!(group(ui, "replay_group"), Some(2.0));
            });
        });
    }

    #[test]
    fn reset_group_restarts_only_the_targeted_cascade() {
        let ctx = egui::Context::default();
        let content = ("content", 2);
        let frame = |time, reset| {
            let raw = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                begin_frame(ctx);
                if reset {
                    reset_group(ctx, content);
                    assert!(is_active(ctx));
                }
                page(ctx, 0.0);
                egui::CentralPanel::default().show(ctx, |ui| {
                    let content_since = group(ui, content).unwrap();
                    let header_since = group(ui, "header").unwrap();
                    let sibling_since = group(ui, ("content", 1)).unwrap();
                    assert_eq!(progress(time - content_since, 0), 0.0);
                    let sibling_progress = if reset { 1.0 } else { 0.0 };
                    for sibling in [header_since, sibling_since] {
                        assert_eq!(sibling, 0.0);
                        assert_eq!(progress(time - sibling, 0), sibling_progress);
                    }
                });
            });
        };
        frame(0.0, false);
        frame(2.0, true);
    }

    #[test]
    fn reduced_motion_disables_group_and_requests_no_repaint() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        for time in [0.0, 0.1] {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0))),
                time: Some(time),
                ..Default::default()
            };
            let mut observed_since = Some(123.0);
            let mut rendered_opacity = -1.0;
            let out = ctx.run(raw, |ctx| {
                begin_frame_with_speed(ctx, 0.0);
                page(ctx, 0.0);
                egui::CentralPanel::default().show(ctx, |ui| {
                    observed_since = group(ui, "reduced_motion_group");
                    item(ui, observed_since, 0, RISE, |ui| {
                        rendered_opacity = ui.opacity();
                        ui.label("Instant");
                    });
                });
            });
            assert_eq!(observed_since, None);
            assert_eq!(rendered_opacity, 1.0);
            assert!(!is_active(&ctx));
            if time > 0.0 {
                assert!(
                    !out.viewport_output
                        .values()
                        .any(|v| v.repaint_delay.is_zero()),
                    "reduced motion must not request immediate repaints"
                );
            }
        }
    }

    #[test]
    fn wrapped_row_layout_stays_identical_while_arriving_and_settled() {
        let mut all_rects = Vec::new();
        for time in [0.1, FADE * 0.5, 10.0] {
            let ctx = egui::Context::default();
            let mut rects = Vec::new();
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 2000.0))),
                time: Some(time),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                begin_frame(ctx);
                page(ctx, 0.0);
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(20.0, 22.0);
                            for i in 0..12 {
                                rects.push(item(ui, Some(0.0), i, RISE, |ui| {
                                    ui.allocate_exact_size(
                                        vec2(180.0, 238.0),
                                        egui::Sense::click(),
                                    )
                                    .0
                                }));
                            }
                        });
                    });
            });
            assert!(
                rects.iter().all(|r| r.right() <= 600.0),
                "at {time}: past the edge: {rects:?}"
            );
            let rows = rects
                .iter()
                .map(|r| r.top() as i32)
                .collect::<std::collections::BTreeSet<_>>();
            assert_eq!(rows.len(), 4, "at {time}: three to a row, four rows: {rects:?}");
            all_rects.push(rects);
        }
        assert_eq!(all_rects[0], all_rects[2]);
        assert_eq!(all_rects[1], all_rects[2]);
    }

    #[test]
    fn click_during_arrival_completes_successfully() {
        use egui::{Event, Modifiers, PointerButton, RawInput, pos2};
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let button = std::cell::Cell::new(Rect::NOTHING);
        let clicked = std::cell::Cell::new(false);
        let frame = |time: f64, events: Vec<Event>| {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 300.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                begin_frame(ctx);
                page(ctx, 0.0);
                egui::CentralPanel::default().show(ctx, |ui| {
                    let r = item(ui, Some(0.0), 0, 20.0, |ui| ui.button("Open"));
                    button.set(r.rect);
                    clicked.set(clicked.get() || r.clicked());
                });
            });
        };
        frame(0.0, vec![]);
        let at = button.get().center();
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(FADE * 0.6, vec![Event::PointerMoved(at), press(true)]);
        frame(FADE * 0.6 + 0.1, vec![Event::PointerMoved(at)]);
        frame(FADE + 0.05, vec![press(false)]);
        frame(FADE + 0.1, vec![]);
        assert!(
            clicked.get(),
            "the press at {:?} was lost (button at {:?})",
            pos2(at.x, at.y),
            button.get()
        );
    }

    #[test]
    fn settled_items_stop_requesting_repaints() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let run_at = |time: f64| {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0))),
                time: Some(time),
                ..Default::default()
            };
            ctx.run(raw, |ctx| {
                begin_frame(ctx);
                page(ctx, 0.0);
                egui::CentralPanel::default().show(ctx, |ui| {
                    let since = group(ui, "settle_repaint_group");
                    item(ui, since, 0, RISE, |ui| ui.label("Track"));
                });
            })
        };

        let out_arriving = run_at(0.1);
        assert!(is_active(&ctx));
        assert!(
            out_arriving
                .viewport_output
                .values()
                .any(|v| v.repaint_delay.is_zero())
        );

        let out_settled_first = run_at(FADE + 0.1);
        assert!(!is_active(&ctx));
        assert!(!out_settled_first.shapes.is_empty());
        let out_settled = run_at(FADE + 0.2);
        assert!(!is_active(&ctx));
        assert!(
            !out_settled
                .viewport_output
                .values()
                .any(|v| v.repaint_delay.is_zero()),
            "settled items must not request zero-delay repaints"
        );
    }

    #[test]
    fn below_fold_group_returns_none_until_scrolled_into_visible_clip_rect() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let run_frame = |time: f64, y_offset: f32| {
            let mut observed_since = None;
            let mut observed_opacity = 1.0;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 400.0))),
                time: Some(time),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                begin_frame(ctx);
                page(ctx, 0.0);
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.add_space(y_offset);
                    observed_since = group(ui, "below_fold_group");
                    item(ui, observed_since, 0, RISE, |ui| {
                        observed_opacity = ui.opacity();
                        ui.label("Scrolled-in row");
                    });
                });
            });
            (observed_since, observed_opacity, out)
        };

        // Initial frames: group sits below the 400px viewport fold -> returns None, never stamped early.
        let (since0, _, _) = run_frame(0.0, 520.0);
        assert_eq!(since0, None, "below-fold group must return None");
        assert!(!is_active(&ctx));

        let (since1, _, out_below) = run_frame(1.0, 520.0);
        assert_eq!(since1, None, "below-fold group must stay None before scroll");
        assert!(!is_active(&ctx));
        assert!(
            !out_below
                .viewport_output
                .values()
                .any(|v| v.repaint_delay.is_zero()),
            "below-fold group must not request repaints while offscreen"
        );

        // User scrolls down at t=2.5 bringing the group into the visible clip rect -> stamps Some(2.5)!
        let (since_reveal, op_reveal, out_reveal) = run_frame(2.5, 40.0);
        assert_eq!(
            since_reveal,
            Some(2.5),
            "group must stamp exact reveal timestamp when scrolled into view"
        );
        assert!(op_reveal < 0.05, "newly revealed item should start faded out");
        assert!(is_active(&ctx), "arriving item must activate PaceMode::Ui");
        assert!(
            out_reveal
                .viewport_output
                .values()
                .any(|v| v.repaint_delay.is_zero()),
            "arriving item must request immediate repaint while p < 1.0"
        );

        // Mid-arrival retains the original reveal timestamp and fades smoothly in.
        let (since_mid, op_mid, _) = run_frame(2.5 + FADE * 0.5, 40.0);
        assert_eq!(since_mid, Some(2.5));
        assert!(op_mid > 0.2 && op_mid < 1.0);
        assert!(is_active(&ctx));

        // Once p >= 1.0, drops cleanly back to idle with full opacity and zero immediate repaints.
        let _ = run_frame(2.5 + FADE + 0.05, 40.0);
        assert!(!is_active(&ctx));
        let (since_done, op_done, out_done) = run_frame(2.5 + FADE + 0.15, 40.0);
        assert_eq!(since_done, Some(2.5));
        assert_eq!(op_done, 1.0);
        assert!(!is_active(&ctx));
        assert!(
            !out_done
                .viewport_output
                .values()
                .any(|v| v.repaint_delay.is_zero()),
            "settled scroll-revealed group must drop cleanly to idle"
        );
    }
}
