//! Staggered page cascade arrival animation: items lay out in-place while their
//! rendered shapes rise smoothly from below and fade in.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use egui::{Id, Shape, emath::TSTransform, vec2};

pub const FADE: f64 = 0.86;
pub const STEP: f64 = 0.07;
pub const MAX_SEQ: usize = 14;
pub const SLOWEST: f64 = 1.5;
pub const RISE: f32 = 16.0;

#[derive(Clone, Copy)]
struct ArriveFrameCache {
    pass: u64,
    bypass: bool,
    now: f64,
    k: f64,
    anim_speed: f32,
    active_marked: bool,
}

impl Default for ArriveFrameCache {
    fn default() -> Self {
        Self {
            pass: u64::MAX,
            bypass: false,
            now: 0.0,
            k: 1.0,
            anim_speed: 1.0,
            active_marked: false,
        }
    }
}

thread_local! {
    /// Per-frame fast-path cache: once initial page arrival completes or scrolling starts,
    /// `group`/`item`/`mark_scrolled` short-circuit on a single `bool` without locking `ctx.data`.
    static FRAME_CACHE: Cell<ArriveFrameCache> = Cell::new(ArriveFrameCache::default());
}

#[derive(Clone)]
struct ArriveState {
    page_at: Option<f64>,
    groups: HashMap<Id, f64>,
    settled: HashSet<Id>,
    active: bool,
    had_arriving_group: bool,
    page_settled: bool,
    anim_speed: f32,
    preset_motion: f32,
}

impl Default for ArriveState {
    fn default() -> Self {
        Self {
            page_at: None,
            groups: HashMap::new(),
            settled: HashSet::new(),
            active: false,
            had_arriving_group: false,
            page_settled: false,
            anim_speed: 1.0,
            preset_motion: 1.0,
        }
    }
}

fn state_id() -> Id {
    Id::new("bong_arrive_state")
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
    let (bypass, k, anim_speed) = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<ArriveState>(state_id());
        if !state.page_settled
            && state.had_arriving_group
            && !state.active
            && state.groups.is_empty()
        {
            state.page_settled = true;
        }
        state.active = false;
        let k = speed(state.anim_speed, state.preset_motion);
        let bypass = state.anim_speed <= 0.01 || state.page_settled;
        (bypass, k, state.anim_speed)
    });
    FRAME_CACHE.with(|c| {
        c.set(ArriveFrameCache {
            pass: ctx.cumulative_pass_nr(),
            bypass,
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
    let (bypass, k) = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<ArriveState>(state_id());
        if !state.page_settled
            && state.had_arriving_group
            && !state.active
            && state.groups.is_empty()
        {
            state.page_settled = true;
        }
        state.anim_speed = anim_speed;
        state.active = false;
        let k = speed(state.anim_speed, state.preset_motion);
        let bypass = state.anim_speed <= 0.01 || state.page_settled;
        (bypass, k)
    });
    FRAME_CACHE.with(|c| {
        c.set(ArriveFrameCache {
            pass: ctx.cumulative_pass_nr(),
            bypass,
            now,
            k,
            anim_speed,
            active_marked: false,
        });
    });
}

/// Marks the current page as settled once scrolling starts so `group`/`item` take the zero-cost
/// `bool` fast-path and skip `ctx.data` locks and `HashMap` lookups for the rest of the page.
pub fn mark_scrolled(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    if FRAME_CACHE.with(|c| {
        let cur = c.get();
        cur.pass == pass && cur.bypass
    }) {
        return;
    }
    ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<ArriveState>(state_id());
        state.page_settled = true;
        state.groups.clear();
        state.active = false;
    });
    FRAME_CACHE.with(|c| {
        let mut cur = c.get();
        if cur.pass == pass {
            cur.bypass = true;
            cur.active_marked = false;
            c.set(cur);
        }
    });
}

/// Resets active arrival and settled groups whenever the active page timestamp changes.
pub fn page(ctx: &egui::Context, changed_time: f64) {
    let reset = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<ArriveState>(state_id());
        if state.page_at != Some(changed_time) {
            state.page_at = Some(changed_time);
            state.groups.clear();
            state.settled.clear();
            state.active = false;
            state.had_arriving_group = false;
            state.page_settled = false;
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
                cur.bypass = cur.anim_speed <= 0.01;
                cur.active_marked = false;
                c.set(cur);
            } else {
                c.set(ArriveFrameCache::default());
            }
        });
    }
}

/// Returns `true` if any arriving item animated during the current frame.
pub fn is_active(ctx: &egui::Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    if FRAME_CACHE.with(|c| {
        let cur = c.get();
        cur.pass == pass && cur.bypass
    }) {
        return false;
    }
    ctx.data(|d| {
        d.get_temp::<ArriveState>(state_id())
            .is_some_and(|state| state.active)
    })
}

/// Records and returns the first-visible timestamp for a logical stagger group.
/// Tests only the vertical Y-axis against `ui.clip_rect()` so horizontal shelves
/// scrolled offscreen X still receive a valid timestamp.
pub fn group(ui: &egui::Ui, key: impl Hash) -> Option<f64> {
    let pass = ui.ctx().cumulative_pass_nr();
    let cached = FRAME_CACHE.with(|c| {
        let cur = c.get();
        (cur.pass == pass).then_some(cur)
    });
    if let Some(c) = cached {
        if c.bypass {
            return None;
        }
    }

    let id = Id::new(("bong_arrive_group", key));
    let now = cached.map_or_else(|| ui.input(|i| i.time), |c| c.now);

    let (anim_speed, preset_motion, recorded, page_settled) = ui.ctx().data(|d| {
        d.get_temp::<ArriveState>(state_id()).map_or(
            (1.0, 1.0, None, false),
            |s| {
                if s.page_settled {
                    return (s.anim_speed, s.preset_motion, None, true);
                }
                let k = speed(s.anim_speed, s.preset_motion);
                let already_settled_since = now - (FADE + MAX_SEQ as f64 * STEP) * k - 1.0;
                let existing = s
                    .groups
                    .get(&id)
                    .copied()
                    .map(|since| (since, true))
                    .or_else(|| {
                        s.settled
                            .contains(&id)
                            .then_some((already_settled_since, false))
                    });
                (s.anim_speed, s.preset_motion, existing, false)
            },
        )
    });

    if page_settled || anim_speed <= 0.01 {
        return None;
    }

    let k = speed(anim_speed, preset_motion);
    if let Some((since, in_groups)) = recorded {
        if in_groups && now - since >= (FADE + MAX_SEQ as f64 * STEP) * k {
            ui.ctx().data_mut(|d| {
                let state = d.get_temp_mut_or_default::<ArriveState>(state_id());
                state.groups.remove(&id);
                state.settled.insert(id);
            });
        }
        return Some(since);
    }

    let top_y = ui.cursor().min.y;
    let bot_y = top_y + 24.0;
    let clip = ui.clip_rect();
    let scrolled_down = clip.top() - ui.max_rect().top() > 24.0;

    if bot_y < clip.top() || top_y > clip.bottom() || scrolled_down {
        ui.ctx().data_mut(|d| {
            d.get_temp_mut_or_default::<ArriveState>(state_id())
                .settled
                .insert(id);
        });
        return None;
    }

    ui.ctx().data_mut(|d| {
        let state = d.get_temp_mut_or_default::<ArriveState>(state_id());
        state.had_arriving_group = true;
        *state.groups.entry(id).or_insert(now)
    });
    Some(now)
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
        if c.bypass || c.anim_speed <= 0.01 {
            return add(ui);
        }
        (c.k, c.now)
    } else {
        let (anim_speed, preset_motion, page_settled) = ui.ctx().data(|d| {
            d.get_temp::<ArriveState>(state_id())
                .map_or((1.0, 1.0, false), |s| {
                    (s.anim_speed, s.preset_motion, s.page_settled)
                })
        });
        if page_settled || anim_speed <= 0.01 {
            return add(ui);
        }
        (
            speed(anim_speed, preset_motion),
            ui.input(|i| i.time),
        )
    };

    let elapsed = (now - since_time).max(0.0);
    let p = progress_with_speed(elapsed, seq, k);
    if p >= 1.0 {
        return add(ui);
    }

    let need_mark_active = cached.is_none_or(|c| !c.active_marked);
    if need_mark_active {
        ui.ctx().data_mut(|d| {
            d.get_temp_mut_or_default::<ArriveState>(state_id()).active = true;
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
    use egui::Rect;

    #[test]
    fn progress_respects_stagger_and_max_seq_cap() {
        assert!((FADE - 0.86).abs() < f64::EPSILON);
        assert!((STEP - 0.07).abs() < f64::EPSILON);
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
    fn arrive_group_succeeds_even_when_horizontal_cursor_is_far_offscreen() {
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0))),
            time: Some(1.0),
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            begin_frame(ctx);
            page(ctx, 1.0);
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.allocate_space(vec2(1800.0, 10.0));
                let since = group(ui, "horiz_shelf_group");
                assert_eq!(since, Some(1.0));
            });
        });
    }

    #[test]
    fn page_reset_replays_settled_groups_on_tab_switch() {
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
                let since = group(ui, "replay_group").expect("settled group timestamp");
                assert!(since < 2.0);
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
    fn below_fold_groups_stay_settled_when_scrolled_into_view() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let run_frame = |time: f64, y_offset: f32| {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 400.0))),
                time: Some(time),
                ..Default::default()
            };
            ctx.run(raw, |ctx| {
                begin_frame(ctx);
                page(ctx, 0.0);
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.add_space(y_offset);
                    let since = group(ui, "below_fold_group");
                    item(ui, since, 0, RISE, |ui| ui.label("Scrolled-in row"));
                });
            })
        };

        // Initial page render: group starts below the 400px fold -> marked settled, no animation.
        let _ = run_frame(0.0, 520.0);
        assert!(!is_active(&ctx));
        let out_initial = run_frame(0.1, 520.0);
        assert!(!is_active(&ctx));
        assert!(
            !out_initial
                .viewport_output
                .values()
                .any(|v| v.repaint_delay.is_zero())
        );

        // Later scroll brings the group into view -> must NOT start a new cascade animation.
        let _ = run_frame(1.5, 40.0);
        assert!(
            !is_active(&ctx),
            "newly scrolled-in groups must not trigger cascade animations"
        );
        let out_scrolled = run_frame(1.6, 40.0);
        assert!(!is_active(&ctx));
        assert!(
            !out_scrolled
                .viewport_output
                .values()
                .any(|v| v.repaint_delay.is_zero()),
            "newly scrolled-in groups must not request continuous repaints"
        );
    }

    #[test]
    fn mark_scrolled_and_completed_arrival_enable_fast_bypass_until_page_switch() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let run = |time: f64, page_t: f64, trigger_scroll: bool| {
            let mut observed = None;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0))),
                time: Some(time),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                begin_frame(ctx);
                page(ctx, page_t);
                if trigger_scroll {
                    mark_scrolled(ctx);
                }
                egui::CentralPanel::default().show(ctx, |ui| {
                    observed = group(ui, "fast_path_group");
                    item(ui, observed, 0, RISE, |ui| ui.label("Item"));
                });
            });
            observed
        };

        // Initial render starts arriving.
        assert_eq!(run(0.0, 0.0, false), Some(0.0));
        // Scrolling immediately flips the fast-path bypass on (`group` returns None).
        assert_eq!(run(0.1, 0.0, true), None);
        assert!(!is_active(&ctx));
        // Subsequent frames stay bypassed on the same page.
        assert_eq!(run(0.2, 0.0, false), None);
        // Switching pages resets bypass and replays arrival.
        assert_eq!(run(1.0, 1.0, false), Some(1.0));
        // After full cascade duration settles, next frame enters fast-path bypass automatically.
        assert!(run(1.0 + FADE + MAX_SEQ as f64 * STEP + 0.1, 1.0, false).is_some());
        assert_eq!(run(1.0 + FADE + MAX_SEQ as f64 * STEP + 0.2, 1.0, false), None);
    }
}
