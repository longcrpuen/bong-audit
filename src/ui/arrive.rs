use std::collections::HashMap;

use egui::{Id, Rect, Shape, emath::TSTransform, vec2};

pub const FADE: f64 = 0.56;
pub const STEP: f64 = 0.045;
pub const MAX_SEQ: usize = 14;

#[derive(Clone, Default)]
struct ArriveState {
    page_at: f64,
    groups: HashMap<Id, f64>,
    active: bool,
}

fn state_id() -> Id {
    Id::new("bong_arrive_state")
}

/// Resets per-group arrival timestamps when the active view changes.
pub fn page(ctx: &egui::Context, changed_time: f64) {
    ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<ArriveState>(state_id());
        state.page_at = changed_time;
        state.groups.clear();
        state.active = false;
    });
}

/// Clears the per-frame active animation flag before UI rendering begins.
pub fn begin_frame(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<ArriveState>(state_id()).active = false;
    });
}

/// Returns `true` if any arriving item animated during the current frame.
pub fn is_active(ctx: &egui::Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<ArriveState>(state_id())
            .is_some_and(|state| state.active)
    })
}

/// Records and returns the first-visible timestamp for a logical stagger group.
pub fn group(ui: &egui::Ui, key: impl std::hash::Hash) -> Option<f64> {
    let id = Id::new(key);
    if let Some(since) = ui.ctx().data(|d| {
        d.get_temp::<ArriveState>(state_id())
            .and_then(|s| s.groups.get(&id).copied())
    }) {
        return Some(since);
    }

    let top = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width().max(1.0), 24.0));
    if !ui.is_rect_visible(top) {
        return None;
    }

    let now = ui.input(|i| i.time);
    ui.ctx().data_mut(|d| {
        let state = d.get_temp_mut_or_default::<ArriveState>(state_id());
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

pub fn progress(elapsed_secs: f64, seq: usize) -> f32 {
    let delay = seq.min(MAX_SEQ) as f64 * STEP;
    ((elapsed_secs - delay) / FADE).clamp(0.0, 1.0) as f32
}

pub fn item_motion(elapsed_secs: f64, seq: usize, rise: f32) -> (f32, f32, f32) {
    let p = progress(elapsed_secs, seq);
    let dy = rise * (1.0 - ease_out_quint(p));
    let opacity = smoothstep(0.0, 0.85, p);
    (p, dy, opacity)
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
        let prev_opacity = ui.opacity();
        ui.multiply_opacity(0.0);
        let ret = add(ui);
        ui.set_opacity(prev_opacity);
        return ret;
    };

    let now = ui.input(|i| i.time);
    let (p, dy, opacity) = item_motion((now - since_time).max(0.0), seq, rise);
    if p >= 1.0 {
        return add(ui);
    }

    ui.ctx().data_mut(|d| {
        let state = d.get_temp_mut_or_default::<ArriveState>(state_id());
        state.active = true;
    });
    ui.ctx().request_repaint();

    let layer = ui.layer_id();
    let start = ui.painter().add(Shape::Noop);
    let prev_clip = ui.clip_rect();
    let prev_opacity = ui.opacity();

    ui.set_clip_rect(prev_clip.translate(vec2(0.0, -dy)));
    ui.multiply_opacity(opacity);
    let ret = add(ui);
    ui.set_clip_rect(prev_clip);
    ui.set_opacity(prev_opacity);

    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx();
        list.transform_range(start, end, TSTransform::from_translation(vec2(0.0, dy)));
    });

    ret
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_respects_stagger_and_max_seq_cap() {
        assert_eq!(progress(0.0, 0), 0.0);
        assert_eq!(progress(STEP, 1), 0.0);
        assert!(progress(STEP * 2.0 + 0.1, 2) > 0.0);
        assert!(progress(0.2, 0) > progress(0.2, 2));
        assert_eq!(progress(0.8, MAX_SEQ), progress(0.8, MAX_SEQ + 10));
        assert_eq!(progress(FADE + MAX_SEQ as f64 * STEP + 0.01, MAX_SEQ + 5), 1.0);
    }

    #[test]
    fn item_motion_rises_and_fades_monotonically() {
        let (p0, dy0, op0) = item_motion(0.0, 0, 16.0);
        assert_eq!(p0, 0.0);
        assert!((dy0 - 16.0).abs() < 1e-5);
        assert_eq!(op0, 0.0);

        let (p_mid, dy_mid, op_mid) = item_motion(FADE * 0.4, 0, 16.0);
        assert!(p_mid > 0.0 && p_mid < 1.0);
        assert!(dy_mid > 0.0 && dy_mid < 16.0);
        assert!(op_mid > 0.0 && op_mid < 1.0);

        let (p1, dy1, op1) = item_motion(FADE, 0, 16.0);
        assert_eq!(p1, 1.0);
        assert_eq!(dy1, 0.0);
        assert_eq!(op1, 1.0);
    }

    #[test]
    fn arrive_item_transforms_emitted_shapes_without_panicking() {
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput {
            time: Some(0.0),
            ..Default::default()
        };
        let out = ctx.run(raw.clone(), |ctx| {
            begin_frame(ctx);
            page(ctx, 0.0);
            egui::CentralPanel::default().show(ctx, |ui| {
                let since = group(ui, "test_group");
                assert_eq!(since, Some(0.0));
                item(ui, since, 0, 16.0, |ui| {
                    ui.label("Test item");
                });
            });
            assert!(is_active(ctx));
        });
        assert!(!out.shapes.is_empty());

        raw.time = Some(1.5);
        let _ = ctx.run(raw, |ctx| {
            begin_frame(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                let since = group(ui, "test_group");
                item(ui, since, 0, 16.0, |ui| {
                    ui.label("Settled item");
                });
            });
            assert!(!is_active(ctx));
        });
    }
}
