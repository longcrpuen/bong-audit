//! Unified customizable hotkey registry, conflict detection, key capture, and dispatch.

use bong::config::AppLanguage;
pub use bong::config::{HotkeyAction, HotkeyBinding, HotkeyConfig};
use egui::{Context, Event, Key, Modifiers};

use crate::ui::i18n::tr;

/// Temp context flag set while Settings is recording a new hotkey binding.
pub const HOTKEY_RECORDING_KEY: &str = "bong_hotkey_recording_active";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyCategory {
    Navigation,
    Playback,
    StudioAndPanels,
}

impl HotkeyCategory {
    pub const ALL: [Self; 3] = [Self::Navigation, Self::Playback, Self::StudioAndPanels];

    pub fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            Self::Navigation => tr(lang, "Điều hướng", "Navigation"),
            Self::Playback => tr(lang, "Phát nhạc", "Playback"),
            Self::StudioAndPanels => tr(lang, "Studio & Bảng", "Studio & Panels"),
        }
    }
}

pub fn actions_in_category(cat: HotkeyCategory) -> &'static [HotkeyAction] {
    match cat {
        HotkeyCategory::Navigation => &[
            HotkeyAction::JumpToVibe,
            HotkeyAction::JumpToHome,
            HotkeyAction::NextTab,
            HotkeyAction::PrevTab,
            HotkeyAction::JumpToTab1,
            HotkeyAction::JumpToTab2,
            HotkeyAction::JumpToTab3,
            HotkeyAction::JumpToTab4,
            HotkeyAction::FocusSearch,
            HotkeyAction::ToggleFocusView,
            HotkeyAction::ToggleFullscreen,
            HotkeyAction::ToggleMiniPlayer,
        ],
        HotkeyCategory::Playback => &[
            HotkeyAction::TogglePause,
            HotkeyAction::SeekBackward,
            HotkeyAction::SeekForward,
            HotkeyAction::PreviousTrack,
            HotkeyAction::NextTrack,
            HotkeyAction::VolumeUp,
            HotkeyAction::VolumeDown,
            HotkeyAction::ToggleMute,
        ],
        HotkeyCategory::StudioAndPanels => &[
            HotkeyAction::ToggleM3eStudio,
            HotkeyAction::OpenFullSettings,
            HotkeyAction::ToggleQueue,
        ],
    }
}

pub fn action_label(lang: AppLanguage, action: HotkeyAction) -> &'static str {
    match action {
        HotkeyAction::JumpToVibe => tr(lang, "Về Vibe", "Jump to Vibe"),
        HotkeyAction::JumpToHome => tr(lang, "Về Trang chủ", "Jump to Home"),
        HotkeyAction::NextTab => tr(lang, "Tab kế tiếp", "Next Tab"),
        HotkeyAction::PrevTab => tr(lang, "Tab trước đó", "Previous Tab"),
        HotkeyAction::JumpToTab1 => tr(lang, "Mở tab 1 (Vibe)", "Switch to Tab 1 (Vibe)"),
        HotkeyAction::JumpToTab2 => tr(lang, "Mở tab 2 (Trang chủ)", "Switch to Tab 2 (Home)"),
        HotkeyAction::JumpToTab3 => tr(lang, "Mở tab 3 (Khám phá)", "Switch to Tab 3 (Discover)"),
        HotkeyAction::JumpToTab4 => tr(lang, "Mở tab 4 (Thư viện)", "Switch to Tab 4 (Library)"),
        HotkeyAction::FocusSearch => tr(lang, "Tìm kiếm", "Focus Search"),
        HotkeyAction::ToggleFocusView => tr(lang, "Chế độ Focus", "Focus View"),
        HotkeyAction::ToggleFullscreen => tr(lang, "Toàn màn hình", "Fullscreen"),
        HotkeyAction::ToggleMiniPlayer => tr(lang, "Trình phát thu nhỏ", "Mini Player"),
        HotkeyAction::TogglePause => tr(lang, "Phát / Tạm dừng", "Play / Pause"),
        HotkeyAction::SeekBackward => tr(lang, "Tua lùi", "Seek Backward"),
        HotkeyAction::SeekForward => tr(lang, "Tua tới", "Seek Forward"),
        HotkeyAction::PreviousTrack => tr(lang, "Bài trước", "Previous Track"),
        HotkeyAction::NextTrack => tr(lang, "Bài tiếp", "Next Track"),
        HotkeyAction::VolumeUp => tr(lang, "Tăng âm lượng", "Volume Up"),
        HotkeyAction::VolumeDown => tr(lang, "Giảm âm lượng", "Volume Down"),
        HotkeyAction::ToggleMute => tr(lang, "Tắt / Bật tiếng", "Toggle Mute"),
        HotkeyAction::ToggleM3eStudio => tr(lang, "Bật/tắt M3E Studio", "Toggle M3E Studio"),
        HotkeyAction::OpenFullSettings => tr(lang, "Mở Cài đặt", "Open Settings"),
        HotkeyAction::ToggleQueue => tr(lang, "Bật/tắt Hàng đợi", "Toggle Queue"),
    }
}

fn is_global_action(action: HotkeyAction, binding: &HotkeyBinding) -> bool {
    match action {
        HotkeyAction::FocusSearch => true,
        HotkeyAction::ToggleFullscreen => {
            binding.ctrl
                || binding.alt
                || matches!(
                    parse_egui_key(&binding.key),
                    Some(
                        Key::Escape
                            | Key::F1
                            | Key::F2
                            | Key::F3
                            | Key::F4
                            | Key::F5
                            | Key::F6
                            | Key::F7
                            | Key::F8
                            | Key::F9
                            | Key::F10
                            | Key::F11
                            | Key::F12
                            | Key::F13
                            | Key::F14
                            | Key::F15
                            | Key::F16
                            | Key::F17
                            | Key::F18
                            | Key::F19
                            | Key::F20
                    )
                )
        }
        _ => false,
    }
}

pub fn parse_egui_key(name: &str) -> Option<Key> {
    Some(match name.trim() {
        "A" => Key::A,
        "B" => Key::B,
        "C" => Key::C,
        "D" => Key::D,
        "E" => Key::E,
        "F" => Key::F,
        "G" => Key::G,
        "H" => Key::H,
        "I" => Key::I,
        "J" => Key::J,
        "K" => Key::K,
        "L" => Key::L,
        "M" => Key::M,
        "N" => Key::N,
        "O" => Key::O,
        "P" => Key::P,
        "Q" => Key::Q,
        "R" => Key::R,
        "S" => Key::S,
        "T" => Key::T,
        "U" => Key::U,
        "V" => Key::V,
        "W" => Key::W,
        "X" => Key::X,
        "Y" => Key::Y,
        "Z" => Key::Z,
        "Num0" | "0" => Key::Num0,
        "Num1" | "1" => Key::Num1,
        "Num2" | "2" => Key::Num2,
        "Num3" | "3" => Key::Num3,
        "Num4" | "4" => Key::Num4,
        "Num5" | "5" => Key::Num5,
        "Num6" | "6" => Key::Num6,
        "Num7" | "7" => Key::Num7,
        "Num8" | "8" => Key::Num8,
        "Num9" | "9" => Key::Num9,
        "F1" => Key::F1,
        "F2" => Key::F2,
        "F3" => Key::F3,
        "F4" => Key::F4,
        "F5" => Key::F5,
        "F6" => Key::F6,
        "F7" => Key::F7,
        "F8" => Key::F8,
        "F9" => Key::F9,
        "F10" => Key::F10,
        "F11" => Key::F11,
        "F12" => Key::F12,
        "F13" => Key::F13,
        "F14" => Key::F14,
        "F15" => Key::F15,
        "F16" => Key::F16,
        "F17" => Key::F17,
        "F18" => Key::F18,
        "F19" => Key::F19,
        "F20" => Key::F20,
        "Escape" => Key::Escape,
        "Space" => Key::Space,
        "Backtick" | "`" => Key::Backtick,
        "Comma" | "," => Key::Comma,
        "Period" | "." => Key::Period,
        "Slash" | "/" => Key::Slash,
        "Semicolon" | ";" => Key::Semicolon,
        "Minus" | "-" => Key::Minus,
        "Equals" | "=" => Key::Equals,
        "OpenBracket" | "[" => Key::OpenBracket,
        "CloseBracket" | "]" => Key::CloseBracket,
        "Backslash" | "\\" => Key::Backslash,
        "ArrowLeft" => Key::ArrowLeft,
        "ArrowRight" => Key::ArrowRight,
        "ArrowUp" => Key::ArrowUp,
        "ArrowDown" => Key::ArrowDown,
        "Home" => Key::Home,
        "End" => Key::End,
        "PageUp" => Key::PageUp,
        "PageDown" => Key::PageDown,
        "Tab" => Key::Tab,
        "Enter" => Key::Enter,
        "Backspace" => Key::Backspace,
        "Delete" => Key::Delete,
        _ => return None,
    })
}

pub fn egui_key_to_name(key: Key) -> Option<&'static str> {
    Some(match key {
        Key::A => "A",
        Key::B => "B",
        Key::C => "C",
        Key::D => "D",
        Key::E => "E",
        Key::F => "F",
        Key::G => "G",
        Key::H => "H",
        Key::I => "I",
        Key::J => "J",
        Key::K => "K",
        Key::L => "L",
        Key::M => "M",
        Key::N => "N",
        Key::O => "O",
        Key::P => "P",
        Key::Q => "Q",
        Key::R => "R",
        Key::S => "S",
        Key::T => "T",
        Key::U => "U",
        Key::V => "V",
        Key::W => "W",
        Key::X => "X",
        Key::Y => "Y",
        Key::Z => "Z",
        Key::Num0 => "Num0",
        Key::Num1 => "Num1",
        Key::Num2 => "Num2",
        Key::Num3 => "Num3",
        Key::Num4 => "Num4",
        Key::Num5 => "Num5",
        Key::Num6 => "Num6",
        Key::Num7 => "Num7",
        Key::Num8 => "Num8",
        Key::Num9 => "Num9",
        Key::F1 => "F1",
        Key::F2 => "F2",
        Key::F3 => "F3",
        Key::F4 => "F4",
        Key::F5 => "F5",
        Key::F6 => "F6",
        Key::F7 => "F7",
        Key::F8 => "F8",
        Key::F9 => "F9",
        Key::F10 => "F10",
        Key::F11 => "F11",
        Key::F12 => "F12",
        Key::F13 => "F13",
        Key::F14 => "F14",
        Key::F15 => "F15",
        Key::F16 => "F16",
        Key::F17 => "F17",
        Key::F18 => "F18",
        Key::F19 => "F19",
        Key::F20 => "F20",
        Key::Space => "Space",
        Key::Backtick => "Backtick",
        Key::Comma => "Comma",
        Key::Period => "Period",
        Key::Slash => "Slash",
        Key::Semicolon => "Semicolon",
        Key::Minus => "Minus",
        Key::Equals => "Equals",
        Key::OpenBracket => "OpenBracket",
        Key::CloseBracket => "CloseBracket",
        Key::Backslash => "Backslash",
        Key::ArrowLeft => "ArrowLeft",
        Key::ArrowRight => "ArrowRight",
        Key::ArrowUp => "ArrowUp",
        Key::ArrowDown => "ArrowDown",
        Key::Home => "Home",
        Key::End => "End",
        Key::PageUp => "PageUp",
        Key::PageDown => "PageDown",
        Key::Tab => "Tab",
        Key::Enter => "Enter",
        Key::Backspace => "Backspace",
        Key::Delete => "Delete",
        _ => return None,
    })
}

fn display_key_name(name: &str) -> &str {
    match name.trim() {
        "Backtick" => "`",
        "Comma" => ",",
        "Period" => ".",
        "Slash" => "/",
        "Semicolon" => ";",
        "Minus" => "-",
        "Equals" => "=",
        "OpenBracket" => "[",
        "CloseBracket" => "]",
        "Backslash" => "\\",
        "ArrowLeft" => "←",
        "ArrowRight" => "→",
        "ArrowUp" => "↑",
        "ArrowDown" => "↓",
        "Num0" => "0",
        "Num1" => "1",
        "Num2" => "2",
        "Num3" => "3",
        "Num4" => "4",
        "Num5" => "5",
        "Num6" => "6",
        "Num7" => "7",
        "Num8" => "8",
        "Num9" => "9",
        other => other,
    }
}

pub fn format_binding(binding: &HotkeyBinding) -> String {
    let mut parts = Vec::with_capacity(4);
    if binding.ctrl {
        parts.push("Ctrl");
    }
    if binding.shift {
        parts.push("Shift");
    }
    if binding.alt {
        parts.push("Alt");
    }
    parts.push(display_key_name(&binding.key));
    parts.join("+")
}

pub fn format_action_hotkey(config: &HotkeyConfig, action: HotkeyAction) -> String {
    format_binding(&config.binding_for(action))
}

fn binding_matches_key(binding: &HotkeyBinding, key: Key, mods: Modifiers) -> bool {
    let Some(expected_key) = parse_egui_key(&binding.key) else {
        return false;
    };
    let ev_ctrl = mods.ctrl || mods.command;
    key == expected_key
        && ev_ctrl == binding.ctrl
        && mods.shift == binding.shift
        && mods.alt == binding.alt
}

fn bindings_equivalent(a: &HotkeyBinding, b: &HotkeyBinding) -> bool {
    a.ctrl == b.ctrl
        && a.shift == b.shift
        && a.alt == b.alt
        && parse_egui_key(&a.key).is_some_and(|ka| parse_egui_key(&b.key) == Some(ka))
}

/// Returns another action currently sharing `candidate`, if any.
pub fn detect_conflict(
    config: &HotkeyConfig,
    target: HotkeyAction,
    candidate: &HotkeyBinding,
) -> Option<HotkeyAction> {
    HotkeyAction::ALL.into_iter().find(|&action| {
        action != target && bindings_equivalent(&config.binding_for(action), candidate)
    })
}

/// Assigns `candidate` to `target`, swapping with any conflicting action to keep bindings unique.
pub fn rebind_or_swap(
    config: &mut HotkeyConfig,
    target: HotkeyAction,
    candidate: HotkeyBinding,
) -> Option<HotkeyAction> {
    let conflict = detect_conflict(config, target, &candidate);
    let prev = config.binding_for(target);
    if let Some(other) = conflict {
        config.bindings.insert(other, prev);
    }
    config.bindings.insert(target, candidate);
    conflict
}

pub enum CaptureResult {
    None,
    Cancelled,
    Captured(HotkeyBinding),
}

/// Captures a single non-repeat key press while Settings is in hotkey record mode.
pub fn capture_binding_from_input(ctx: &Context) -> CaptureResult {
    let mut result = CaptureResult::None;
    ctx.input_mut(|i| {
        let mut consumed_idx = None;
        for (idx, event) in i.events.iter().enumerate() {
            let Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            if *key == Key::Escape && !modifiers.ctrl && !modifiers.command && !modifiers.alt {
                consumed_idx = Some(idx);
                result = CaptureResult::Cancelled;
                break;
            }
            if let Some(name) = egui_key_to_name(*key) {
                consumed_idx = Some(idx);
                result = CaptureResult::Captured(HotkeyBinding {
                    ctrl: modifiers.ctrl || modifiers.command,
                    shift: modifiers.shift,
                    alt: modifiers.alt,
                    key: name.to_string(),
                });
                break;
            }
        }
        if let Some(idx) = consumed_idx {
            i.events.remove(idx);
        }
    });
    result
}

/// Consumes configured hotkey events for the current frame.
/// Modified bindings run before unmodified ones so `Ctrl+ArrowLeft` beats `ArrowLeft`.
pub fn consume_hotkey_actions(
    ctx: &Context,
    config: &HotkeyConfig,
    search_owns_keyboard: bool,
    recording: bool,
) -> Vec<(HotkeyAction, bool)> {
    if recording {
        return Vec::new();
    }
    let wants_kb = ctx.wants_keyboard_input();
    let mut actions = Vec::new();
    let mut ordered = HotkeyAction::ALL.to_vec();
    ordered.sort_by_key(|&a| {
        let b = config.binding_for(a);
        let mod_count = u8::from(b.ctrl) + u8::from(b.shift) + u8::from(b.alt);
        std::cmp::Reverse(mod_count)
    });

    ctx.input_mut(|i| {
        let mut focus_search_fired = false;
        for action in ordered {
            let binding = config.binding_for(action);
            if (wants_kb || search_owns_keyboard || focus_search_fired)
                && !is_global_action(action, &binding)
            {
                continue;
            }
            let mut matched_idx = None;
            let mut matched_repeat = false;
            for (idx, event) in i.events.iter().enumerate() {
                if let Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } = event
                {
                    if binding_matches_key(&binding, *key, *modifiers) {
                        matched_idx = Some(idx);
                        matched_repeat = *repeat;
                        break;
                    }
                }
            }
            if let Some(idx) = matched_idx {
                i.events.remove(idx);
                if action == HotkeyAction::FocusSearch {
                    focus_search_fired = true;
                }
                actions.push((action, matched_repeat));
            }
        }
    });
    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::RawInput;

    fn key_event(key: Key, modifiers: Modifiers, repeat: bool) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers,
        }
    }

    #[test]
    fn defaults_and_formatting_match_left_hand_layout() {
        let cfg = HotkeyConfig::default();
        assert_eq!(format_action_hotkey(&cfg, HotkeyAction::ToggleM3eStudio), "E");
        assert_eq!(format_action_hotkey(&cfg, HotkeyAction::OpenFullSettings), "Ctrl+`");
        assert_eq!(format_action_hotkey(&cfg, HotkeyAction::JumpToVibe), "V");
        assert_eq!(format_action_hotkey(&cfg, HotkeyAction::JumpToHome), "H");
        assert_eq!(format_action_hotkey(&cfg, HotkeyAction::NextTab), "Ctrl+Tab");
        assert_eq!(format_action_hotkey(&cfg, HotkeyAction::PrevTab), "Ctrl+Shift+Tab");
        assert_eq!(format_action_hotkey(&cfg, HotkeyAction::JumpToTab1), "Ctrl+1");
        assert_eq!(format_action_hotkey(&cfg, HotkeyAction::JumpToTab2), "Ctrl+2");
        assert_eq!(format_action_hotkey(&cfg, HotkeyAction::JumpToTab3), "Ctrl+3");
        assert_eq!(format_action_hotkey(&cfg, HotkeyAction::JumpToTab4), "Ctrl+4");
        assert_eq!(format_action_hotkey(&cfg, HotkeyAction::FocusSearch), "Ctrl+K");
        assert_eq!(format_action_hotkey(&cfg, HotkeyAction::PreviousTrack), "Ctrl+←");
        assert_eq!(format_action_hotkey(&cfg, HotkeyAction::ToggleFullscreen), "F11");

        // All 23 default bindings must be unique.
        for &a in &HotkeyAction::ALL {
            assert_eq!(
                detect_conflict(&cfg, a, &cfg.binding_for(a)),
                None,
                "default binding conflict on {a:?}"
            );
        }
    }

    #[test]
    fn ctrl_shift_tab_beats_ctrl_tab_and_nav_jumps_dispatch() {
        let ctx = Context::default();
        let cfg = HotkeyConfig::default();
        let _ = ctx.run(
            RawInput {
                events: vec![
                    key_event(Key::Tab, Modifiers::CTRL | Modifiers::SHIFT, false),
                    key_event(Key::Num3, Modifiers::CTRL, false),
                    key_event(Key::H, Modifiers::NONE, false),
                ],
                ..Default::default()
            },
            |ctx| {
                let got = consume_hotkey_actions(ctx, &cfg, false, false);
                assert_eq!(
                    got,
                    vec![
                        (HotkeyAction::PrevTab, false),
                        (HotkeyAction::JumpToTab3, false),
                        (HotkeyAction::JumpToHome, false),
                    ]
                );
            },
        );
        let ctx2 = Context::default();
        let _ = ctx2.run(
            RawInput {
                events: vec![key_event(Key::Tab, Modifiers::CTRL, false)],
                ..Default::default()
            },
            |ctx| {
                let got = consume_hotkey_actions(ctx, &cfg, false, false);
                assert_eq!(got, vec![(HotkeyAction::NextTab, false)]);
            },
        );
    }

    #[test]
    fn conflict_detection_and_rebind_swap_keep_bindings_unique() {
        let mut cfg = HotkeyConfig::default();
        assert_eq!(
            detect_conflict(&cfg, HotkeyAction::ToggleM3eStudio, &HotkeyBinding::plain("V")),
            Some(HotkeyAction::JumpToVibe)
        );
        let swapped = rebind_or_swap(&mut cfg, HotkeyAction::ToggleM3eStudio, HotkeyBinding::plain("V"));
        assert_eq!(swapped, Some(HotkeyAction::JumpToVibe));
        assert_eq!(cfg.binding_for(HotkeyAction::ToggleM3eStudio), HotkeyBinding::plain("V"));
        assert_eq!(cfg.binding_for(HotkeyAction::JumpToVibe), HotkeyBinding::plain("E"));
        assert_eq!(
            detect_conflict(&cfg, HotkeyAction::ToggleM3eStudio, &HotkeyBinding::plain("V")),
            None
        );
    }

    #[test]
    fn text_edit_and_recording_suppress_unmodified_shortcuts_and_modifiers_take_priority() {
        let ctx = Context::default();
        let cfg = HotkeyConfig::default();

        // While recording, everything is suppressed.
        let _ = ctx.run(
            RawInput {
                events: vec![key_event(Key::F11, Modifiers::NONE, false)],
                ..Default::default()
            },
            |ctx| {
                assert!(consume_hotkey_actions(ctx, &cfg, false, true).is_empty());
            },
        );

        // Search owning keyboard suppresses E/V/Space while keeping Ctrl+K & F11 global.
        let ctx_search = Context::default();
        let _ = ctx_search.run(
            RawInput {
                events: vec![
                    key_event(Key::E, Modifiers::NONE, false),
                    key_event(Key::V, Modifiers::NONE, false),
                    key_event(Key::Space, Modifiers::NONE, false),
                    key_event(Key::F11, Modifiers::NONE, false),
                ],
                ..Default::default()
            },
            |ctx| {
                let got = consume_hotkey_actions(ctx, &cfg, true, false);
                assert_eq!(got, vec![(HotkeyAction::ToggleFullscreen, false)]);
            },
        );

        // Ctrl+ArrowLeft fires PreviousTrack, never SeekBackward; Ctrl+E never fires E.
        let _ = ctx.run(
            RawInput {
                events: vec![
                    key_event(Key::ArrowLeft, Modifiers::CTRL, false),
                    key_event(Key::E, Modifiers::CTRL, false),
                    key_event(Key::Backtick, Modifiers::CTRL, false),
                ],
                ..Default::default()
            },
            |ctx| {
                let got = consume_hotkey_actions(ctx, &cfg, false, false);
                assert_eq!(
                    got,
                    vec![
                        (HotkeyAction::PreviousTrack, false),
                        (HotkeyAction::OpenFullSettings, false),
                    ]
                );
            },
        );
    }

    #[test]
    fn fullscreen_f11_fires_while_keyboard_is_focused() {
        let ctx = Context::default();
        let config = HotkeyConfig::default();
        let _ = ctx.run(
            RawInput {
                events: vec![key_event(Key::F11, Modifiers::NONE, false)],
                ..Default::default()
            },
            |ctx| {
                ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("text-edit")));
                assert!(ctx.wants_keyboard_input());
                assert_eq!(
                    consume_hotkey_actions(ctx, &config, false, false),
                    vec![(HotkeyAction::ToggleFullscreen, false)]
                );
            },
        );
    }

    #[test]
    fn fullscreen_plain_f_only_fires_without_keyboard_focus() {
        let ctx = Context::default();
        let mut config = HotkeyConfig::default();
        assert_eq!(
            rebind_or_swap(
                &mut config,
                HotkeyAction::ToggleFullscreen,
                HotkeyBinding::plain("F"),
            ),
            Some(HotkeyAction::ToggleFocusView)
        );
        let _ = ctx.run(
            RawInput {
                events: vec![key_event(Key::F, Modifiers::NONE, false)],
                ..Default::default()
            },
            |ctx| {
                let text_edit = egui::Id::new("text-edit");
                ctx.memory_mut(|memory| memory.request_focus(text_edit));
                assert!(ctx.wants_keyboard_input());
                assert!(consume_hotkey_actions(ctx, &config, false, false).is_empty());

                ctx.memory_mut(|memory| memory.surrender_focus(text_edit));
                assert!(!ctx.wants_keyboard_input());
                assert_eq!(
                    consume_hotkey_actions(ctx, &config, false, false),
                    vec![(HotkeyAction::ToggleFullscreen, false)]
                );
            },
        );
    }

    #[test]
    fn capture_records_binding_and_cancels_on_escape() {
        let ctx = Context::default();
        let _ = ctx.run(
            RawInput {
                events: vec![key_event(Key::Escape, Modifiers::NONE, false)],
                ..Default::default()
            },
            |ctx| assert!(matches!(capture_binding_from_input(ctx), CaptureResult::Cancelled)),
        );
        let _ = ctx.run(
            RawInput {
                events: vec![key_event(Key::J, Modifiers::CTRL | Modifiers::SHIFT, false)],
                ..Default::default()
            },
            |ctx| match capture_binding_from_input(ctx) {
                CaptureResult::Captured(b) => {
                    assert!(b.ctrl && b.shift && !b.alt);
                    assert_eq!(b.key, "J");
                }
                _ => panic!("expected captured binding"),
            },
        );
    }
}
