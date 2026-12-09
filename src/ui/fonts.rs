use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily, FontId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiFontFamily {
    #[default]
    Inter,
    PlusJakartaSans,
}

impl UiFontFamily {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Inter => "Inter",
            Self::PlusJakartaSans => "Plus Jakarta Sans",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FontChoice {
    #[default]
    Preset,
    Inter,
    PlusJakartaSans,
}

static INTER_LIGHT: &[u8] = include_bytes!("../../assets/fonts/Inter-Light.ttf");
static INTER_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
static INTER_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/Inter-Medium.ttf");
static INTER_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
static INTER_EXTRABOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-ExtraBold.ttf");
static LUCIDE: &[u8] = include_bytes!("../../assets/fonts/lucide.ttf");

static PJS_REGULAR: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-Regular.ttf");
static PJS_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-Medium.ttf");
static PJS_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-SemiBold.ttf");
static PJS_BOLD: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-Bold.ttf");
static JETBRAINS_MONO: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf");

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn display_font_id(size: f32) -> FontId {
    bold(size)
}

pub fn semibold_font_id(size: f32) -> FontId {
    semibold(size)
}

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// Builds 5-weight Vietnamese-safe `FontDefinitions` (`Proportional` 400, `"light"` 300,
/// `"medium"` 500, `"semibold"` 600, `"bold"`/`"display"`/`"extrabold"` 800 + `Monospace` + `"icons"`)
/// with `inter_*` Vietnamese fallback chains.
pub fn build_font_definitions(family: UiFontFamily) -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();

    let inter_light = "inter_light".to_owned();
    let inter_regular = "inter_regular".to_owned();
    let inter_medium = "inter_medium".to_owned();
    let inter_semibold = "inter_semibold".to_owned();
    let inter_extrabold = "inter_extrabold".to_owned();
    let mono_key = "bong_mono".to_owned();
    let lucide_key = "lucide".to_owned();

    fonts
        .font_data
        .insert(inter_light.clone(), Arc::new(FontData::from_static(INTER_LIGHT)));
    fonts
        .font_data
        .insert(inter_regular.clone(), Arc::new(FontData::from_static(INTER_REGULAR)));
    fonts
        .font_data
        .insert(inter_medium.clone(), Arc::new(FontData::from_static(INTER_MEDIUM)));
    fonts
        .font_data
        .insert(inter_semibold.clone(), Arc::new(FontData::from_static(INTER_SEMIBOLD)));
    fonts
        .font_data
        .insert(inter_extrabold.clone(), Arc::new(FontData::from_static(INTER_EXTRABOLD)));
    fonts.font_data.insert(
        mono_key.clone(),
        Arc::new(FontData::from_static(JETBRAINS_MONO)),
    );
    fonts.font_data.insert(
        lucide_key.clone(),
        Arc::new(
            FontData::from_static(LUCIDE).tweak(egui::FontTweak {
                y_offset_factor: 0.0,
                ..Default::default()
            }),
        ),
    );

    fonts
        .families
        .insert(FontFamily::Name("icons".into()), vec![lucide_key]);

    match family {
        UiFontFamily::Inter => {
            fonts
                .families
                .insert(FontFamily::Proportional, vec![inter_regular.clone()]);
            fonts
                .families
                .insert(FontFamily::Name("regular".into()), vec![inter_regular.clone()]);
            fonts.families.insert(
                FontFamily::Name("light".into()),
                vec![inter_light, inter_regular.clone()],
            );
            fonts.families.insert(
                FontFamily::Name("medium".into()),
                vec![inter_medium, inter_regular.clone()],
            );
            fonts.families.insert(
                FontFamily::Name("semibold".into()),
                vec![inter_semibold, inter_regular.clone()],
            );
            let bold_chain = vec![inter_extrabold, inter_regular.clone()];
            fonts
                .families
                .insert(FontFamily::Name("bold".into()), bold_chain.clone());
            fonts
                .families
                .insert(FontFamily::Name("display".into()), bold_chain.clone());
            fonts
                .families
                .insert(FontFamily::Name("extrabold".into()), bold_chain);
        }
        UiFontFamily::PlusJakartaSans => {
            let pjs_regular = "pjs_regular".to_owned();
            let pjs_medium = "pjs_medium".to_owned();
            let pjs_semibold = "pjs_semibold".to_owned();
            let pjs_bold = "pjs_bold".to_owned();
            fonts
                .font_data
                .insert(pjs_regular.clone(), Arc::new(FontData::from_static(PJS_REGULAR)));
            fonts
                .font_data
                .insert(pjs_medium.clone(), Arc::new(FontData::from_static(PJS_MEDIUM)));
            fonts
                .font_data
                .insert(pjs_semibold.clone(), Arc::new(FontData::from_static(PJS_SEMIBOLD)));
            fonts
                .font_data
                .insert(pjs_bold.clone(), Arc::new(FontData::from_static(PJS_BOLD)));

            fonts.families.insert(
                FontFamily::Proportional,
                vec![pjs_regular.clone(), inter_regular.clone()],
            );
            fonts.families.insert(
                FontFamily::Name("regular".into()),
                vec![pjs_regular.clone(), inter_regular.clone()],
            );
            fonts.families.insert(
                FontFamily::Name("light".into()),
                vec![pjs_regular, inter_light, inter_regular.clone()],
            );
            fonts.families.insert(
                FontFamily::Name("medium".into()),
                vec![pjs_medium, inter_medium, inter_regular.clone()],
            );
            fonts.families.insert(
                FontFamily::Name("semibold".into()),
                vec![pjs_semibold, inter_semibold, inter_regular.clone()],
            );
            let bold_chain = vec![pjs_bold, inter_extrabold, inter_regular.clone()];
            fonts
                .families
                .insert(FontFamily::Name("bold".into()), bold_chain.clone());
            fonts
                .families
                .insert(FontFamily::Name("display".into()), bold_chain.clone());
            fonts
                .families
                .insert(FontFamily::Name("extrabold".into()), bold_chain);
        }
    }

    fonts
        .families
        .insert(FontFamily::Monospace, vec![mono_key, inter_regular]);

    fonts
}

/// Generation-gated font installer: calls `ctx.set_fonts(...)` ONLY when `family` changes.
pub fn install_fonts(ctx: &egui::Context, family: UiFontFamily) -> bool {
    let cache_id = egui::Id::new("bong_installed_font_family");
    let already_installed = ctx.data(|d| d.get_temp::<UiFontFamily>(cache_id) == Some(family));
    if already_installed {
        return false;
    }
    ctx.set_fonts(build_font_definitions(family));
    ctx.data_mut(|d| d.insert_temp(cache_id, family));
    tracing::info!("Installed 5-weight Vietnamese font family: {}", family.display_name());
    true
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn configure_vietnamese_fonts(ctx: &egui::Context) {
    install_fonts(ctx, UiFontFamily::Inter);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_registry_maps_display_to_bold_with_regular_fallback_chains() {
        assert_eq!(display_font_id(20.0), bold(20.0));
        for family in [UiFontFamily::Inter, UiFontFamily::PlusJakartaSans] {
            let defs = build_font_definitions(family);
            assert!(defs.families.contains_key(&FontFamily::Proportional));
            assert!(defs.families.contains_key(&FontFamily::Name("icons".into())));
            for fam in ["light", "regular", "medium", "semibold", "bold", "display", "extrabold"] {
                let list = defs
                    .families
                    .get(&FontFamily::Name(fam.into()))
                    .expect("weight family present");
                assert!(
                    list.iter().any(|k| k.starts_with("inter_")),
                    "{fam} must include an inter_* Vietnamese fallback"
                );
                assert_eq!(list.last().map(String::as_str), Some("inter_regular"));
            }
            if family == UiFontFamily::Inter {
                assert_eq!(
                    defs.families[&FontFamily::Name("display".into())][0],
                    "inter_extrabold"
                );
            }
            assert!(defs.families.contains_key(&FontFamily::Monospace));
            assert!(defs
                .font_data
                .values()
                .all(|d| matches!(d.font, std::borrow::Cow::Borrowed(_))));
        }

        let ctx = egui::Context::default();
        assert!(install_fonts(&ctx, UiFontFamily::Inter));
        assert!(!install_fonts(&ctx, UiFontFamily::Inter));
        assert!(install_fonts(&ctx, UiFontFamily::PlusJakartaSans));
        assert!(!install_fonts(&ctx, UiFontFamily::PlusJakartaSans));
    }

    #[test]
    fn lucide_and_vietnamese_glyphs_have_full_coverage() {
        let ctx = egui::Context::default();
        install_fonts(&ctx, UiFontFamily::Inter);
        let lucide_chars = [
            '\u{e154}', '\u{e1ac}', '\u{e1aa}', '\u{e1ab}', '\u{e0f2}', '\u{e0b7}', '\u{e0f5}',
            '\u{e09b}', '\u{e100}', '\u{e151}', '\u{e19f}', '\u{e15f}', '\u{e160}', '\u{e15e}',
            '\u{e146}', '\u{e1fd}', '\u{e2e0}', '\u{e1b2}', '\u{e070}', '\u{e06d}', '\u{e06e}',
            '\u{e06f}', '\u{e122}', '\u{e412}',
        ];
        let viet_sample = "Đời Buồn Hàng đợi Không Trọng Lực Sống Chất Và Đẹp Trai";
        let _ = ctx.run(Default::default(), |ctx| {
            ctx.fonts(|f| {
                for ch in lucide_chars {
                    assert!(
                        f.has_glyph(&icon_font(18.0), ch),
                        "lucide.ttf missing glyph U+{:04X}",
                        ch as u32
                    );
                }
                for ch in viet_sample.chars().filter(|c| !c.is_whitespace()) {
                    assert!(
                        f.has_glyph(&regular(14.0), ch),
                        "Inter missing Vietnamese glyph '{ch}' (U+{:04X})",
                        ch as u32
                    );
                }
            });
        });
    }
}
