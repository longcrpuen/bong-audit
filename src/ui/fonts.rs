use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily, FontId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiFontFamily {
    #[default]
    Inter,
    PlusJakartaSans,
    SegoeUi,
}

impl UiFontFamily {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Inter => "Inter",
            Self::PlusJakartaSans => "Plus Jakarta Sans",
            Self::SegoeUi => "Segoe UI",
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
    SegoeUi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub enum FontWeight {
    Light,
    Regular,
    Medium,
    SemiBold,
    Bold,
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

#[cfg_attr(not(test), allow(dead_code))]
pub fn light(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("light".into()))
}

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

#[cfg_attr(not(test), allow(dead_code))]
pub fn display_font_id(size: f32) -> FontId {
    bold(size)
}

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

#[cfg(windows)]
fn load_windows_segoe_fonts() -> [Option<Vec<u8>>; 4] {
    let fonts_dir = std::env::var_os("SystemRoot")
        .map(|r| std::path::PathBuf::from(r).join("Fonts"))
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows\Fonts"));
    let read_opt = |name: &str| std::fs::read(fonts_dir.join(name)).ok();
    let regular = read_opt("SegUIVar.ttf").or_else(|| read_opt("segoeui.ttf"));
    let light = read_opt("segoeuil.ttf");
    let semibold = read_opt("seguisb.ttf");
    let bold = read_opt("segoeuib.ttf");
    [regular, light, semibold, bold]
}

#[cfg(not(windows))]
fn load_windows_segoe_fonts() -> [Option<Vec<u8>>; 4] {
    [None, None, None, None]
}

/// Builds 5-weight Vietnamese-safe `FontDefinitions` (`Proportional` 400, `"light"` 300,
/// `"medium"` 500, `"semibold"` 600, `"bold"`/`"display"`/`"extrabold"` 800 + `Monospace` + `"icons"`)
/// with `inter_*` Vietnamese fallback chains. When `all_bold` is true, all body/UI weights map
/// to the semibold/bold chain while preserving `"display"` / `"extrabold"` hierarchy.
pub fn build_font_definitions(family: UiFontFamily, all_bold: bool) -> FontDefinitions {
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

    let (light_chain, regular_chain, medium_chain, semibold_chain, bold_chain, display_chain) =
        match family {
            UiFontFamily::Inter => {
                let bold_c = vec![inter_extrabold.clone(), inter_regular.clone()];
                (
                    vec![inter_light, inter_regular.clone()],
                    vec![inter_regular.clone()],
                    vec![inter_medium, inter_regular.clone()],
                    vec![inter_semibold.clone(), inter_regular.clone()],
                    bold_c.clone(),
                    bold_c,
                )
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

                let bold_c = vec![pjs_bold, inter_extrabold, inter_regular.clone()];
                (
                    vec![pjs_regular.clone(), inter_light, inter_regular.clone()],
                    vec![pjs_regular, inter_regular.clone()],
                    vec![pjs_medium, inter_medium, inter_regular.clone()],
                    vec![pjs_semibold, inter_semibold.clone(), inter_regular.clone()],
                    bold_c.clone(),
                    bold_c,
                )
            }
            UiFontFamily::SegoeUi => {
                let [reg_b, light_b, sb_b, bold_b] = load_windows_segoe_fonts();
                let insert_opt = |fonts: &mut FontDefinitions, key: &str, bytes: Option<Vec<u8>>| {
                    bytes.map(|b| {
                        fonts
                            .font_data
                            .insert(key.to_owned(), Arc::new(FontData::from_owned(b)));
                        key.to_owned()
                    })
                };
                let s_reg = insert_opt(&mut fonts, "segoe_regular", reg_b);
                let s_light = insert_opt(&mut fonts, "segoe_light", light_b);
                let s_sb = insert_opt(&mut fonts, "segoe_semibold", sb_b);
                let s_bold = insert_opt(&mut fonts, "segoe_bold", bold_b);

                let push_opt = |v: &mut Vec<String>, opt: Option<String>| {
                    if let Some(k) = opt {
                        v.push(k);
                    }
                };

                let mut reg_c = Vec::new();
                push_opt(&mut reg_c, s_reg.clone());
                reg_c.push(inter_regular.clone());

                let mut light_c = Vec::new();
                push_opt(&mut light_c, s_light);
                push_opt(&mut light_c, s_reg.clone());
                light_c.push(inter_light);
                light_c.push(inter_regular.clone());

                let mut med_c = Vec::new();
                push_opt(&mut med_c, s_sb.clone());
                push_opt(&mut med_c, s_reg.clone());
                med_c.push(inter_medium);
                med_c.push(inter_regular.clone());

                let mut sb_c = Vec::new();
                push_opt(&mut sb_c, s_sb);
                push_opt(&mut sb_c, s_reg);
                sb_c.push(inter_semibold.clone());
                sb_c.push(inter_regular.clone());

                let mut bold_c = Vec::new();
                push_opt(&mut bold_c, s_bold);
                bold_c.push(inter_extrabold);
                bold_c.push(inter_regular.clone());

                (light_c, reg_c, med_c, sb_c, bold_c.clone(), bold_c)
            }
        };

    if all_bold {
        fonts
            .families
            .insert(FontFamily::Proportional, semibold_chain.clone());
        fonts
            .families
            .insert(FontFamily::Name("regular".into()), semibold_chain.clone());
        fonts
            .families
            .insert(FontFamily::Name("light".into()), semibold_chain.clone());
        fonts
            .families
            .insert(FontFamily::Name("medium".into()), semibold_chain.clone());
        fonts
            .families
            .insert(FontFamily::Name("semibold".into()), semibold_chain.clone());
        fonts
            .families
            .insert(FontFamily::Name("bold".into()), semibold_chain.clone());
        fonts
            .families
            .insert(FontFamily::Name("display".into()), display_chain.clone());
        fonts
            .families
            .insert(FontFamily::Name("extrabold".into()), display_chain);
        let mut mono_bold = semibold_chain;
        mono_bold.push(mono_key);
        mono_bold.push(inter_regular);
        fonts.families.insert(FontFamily::Monospace, mono_bold);
    } else {
        fonts
            .families
            .insert(FontFamily::Proportional, regular_chain.clone());
        fonts
            .families
            .insert(FontFamily::Name("regular".into()), regular_chain);
        fonts
            .families
            .insert(FontFamily::Name("light".into()), light_chain);
        fonts
            .families
            .insert(FontFamily::Name("medium".into()), medium_chain);
        fonts
            .families
            .insert(FontFamily::Name("semibold".into()), semibold_chain);
        fonts
            .families
            .insert(FontFamily::Name("bold".into()), bold_chain);
        fonts
            .families
            .insert(FontFamily::Name("display".into()), display_chain.clone());
        fonts
            .families
            .insert(FontFamily::Name("extrabold".into()), display_chain);
        fonts
            .families
            .insert(FontFamily::Monospace, vec![mono_key, inter_regular]);
    }

    fonts
}

/// Generation-gated font installer: calls `ctx.set_fonts(...)` ONLY when `(family, all_bold)` changes.
pub fn install_fonts(ctx: &egui::Context, family: UiFontFamily, all_bold: bool) -> bool {
    let cache_id = egui::Id::new("bong_installed_font_family");
    let key = (family, all_bold);
    let already_installed =
        ctx.data(|d| d.get_temp::<(UiFontFamily, bool)>(cache_id) == Some(key));
    if already_installed {
        return false;
    }
    ctx.set_fonts(build_font_definitions(family, all_bold));
    ctx.data_mut(|d| d.insert_temp(cache_id, key));
    tracing::info!(
        "Installed 5-weight Vietnamese font family: {} (all_bold={})",
        family.display_name(),
        all_bold
    );
    true
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn configure_vietnamese_fonts(ctx: &egui::Context) {
    install_fonts(ctx, UiFontFamily::Inter, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_registry_maps_display_to_bold_with_regular_fallback_chains() {
        assert_eq!(display_font_id(20.0), bold(20.0));
        for family in [
            UiFontFamily::Inter,
            UiFontFamily::PlusJakartaSans,
            UiFontFamily::SegoeUi,
        ] {
            let defs = build_font_definitions(family, false);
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
            if family != UiFontFamily::SegoeUi {
                assert!(defs
                    .font_data
                    .values()
                    .all(|d| matches!(d.font, std::borrow::Cow::Borrowed(_))));
            }
        }

        let bold_defs = build_font_definitions(UiFontFamily::Inter, true);
        assert_eq!(bold_defs.families[&FontFamily::Proportional][0], "inter_semibold");
        for fam in ["light", "regular", "medium", "semibold", "bold"] {
            assert_eq!(
                bold_defs.families[&FontFamily::Name(fam.into())][0],
                "inter_semibold",
                "all_bold must promote {fam} to inter_semibold"
            );
        }

        let ctx = egui::Context::default();
        assert!(install_fonts(&ctx, UiFontFamily::Inter, false));
        assert!(!install_fonts(&ctx, UiFontFamily::Inter, false));
        assert!(install_fonts(&ctx, UiFontFamily::Inter, true));
        assert!(!install_fonts(&ctx, UiFontFamily::Inter, true));
        assert!(install_fonts(&ctx, UiFontFamily::PlusJakartaSans, false));
        assert!(install_fonts(&ctx, UiFontFamily::SegoeUi, false));
        assert!(!install_fonts(&ctx, UiFontFamily::SegoeUi, false));
    }

    #[test]
    fn lucide_and_vietnamese_glyphs_have_full_coverage() {
        let ctx = egui::Context::default();
        install_fonts(&ctx, UiFontFamily::Inter, false);
        let lucide_chars = [
            '\u{e154}', '\u{e1ac}', '\u{e1aa}', '\u{e1ab}', '\u{e0f2}', '\u{e0b7}', '\u{e0f5}',
            '\u{e09b}', '\u{e100}', '\u{e151}', '\u{e19f}', '\u{e15f}', '\u{e160}', '\u{e15e}',
            '\u{e146}', '\u{e1fd}', '\u{e2e0}', '\u{e1b2}', '\u{e070}', '\u{e06d}', '\u{e06e}',
            '\u{e06f}', '\u{e122}', '\u{e412}', '\u{e13c}', '\u{e12e}',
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
