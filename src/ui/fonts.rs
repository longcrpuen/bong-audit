use std::sync::{Arc, OnceLock};

use bong::config::M3eFontPairing;
use egui::{FontData, FontDefinitions, FontFamily, FontId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiFontFamily {
    #[default]
    #[serde(alias = "plus-jakarta-sans")]
    Inter,
    SegoeUi,
}

impl UiFontFamily {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Inter => "Inter",
            Self::SegoeUi => "Segoe UI",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FontChoice {
    #[default]
    #[serde(alias = "plus-jakarta-sans")]
    Preset,
    Inter,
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
    ExtraBold,
}

static INTER_LIGHT: &[u8] = include_bytes!("../../assets/fonts/Inter-Light.ttf");
static INTER_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
static INTER_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/Inter-Medium.ttf");
static INTER_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
static INTER_EXTRABOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-ExtraBold.ttf");
static GSF_BODY: &[u8] = include_bytes!("../../assets/fonts/GoogleSansFlex-Body.ttf");
static GSF_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/GoogleSansFlex-Medium.ttf");
static GSF_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/GoogleSansFlex-SemiBold.ttf");
static GSF_ITALIC: &[u8] = include_bytes!("../../assets/fonts/GoogleSansFlex-Italic.ttf");
static GSF_DISPLAY_ROUND: &[u8] =
    include_bytes!("../../assets/fonts/GoogleSansFlex-DisplayRound.ttf");
static GSF_DISPLAY_TALL: &[u8] =
    include_bytes!("../../assets/fonts/GoogleSansFlex-DisplayTall.ttf");
static GSF_DISPLAY_SLANT: &[u8] =
    include_bytes!("../../assets/fonts/GoogleSansFlex-DisplaySlant.ttf");
static GSF_DISPLAY_WIDE: &[u8] =
    include_bytes!("../../assets/fonts/GoogleSansFlex-DisplayWide.ttf");
static GSF_DISPLAY_ULTRA_TALL: &[u8] =
    include_bytes!("../../assets/fonts/GoogleSansFlex-DisplayUltraTall.ttf");
static GSF_DISPLAY_TALL_THIN: &[u8] =
    include_bytes!("../../assets/fonts/GoogleSansFlex-DisplayTallThin.ttf");
static GSF_DISPLAY_BLACK_ROUND: &[u8] =
    include_bytes!("../../assets/fonts/GoogleSansFlex-DisplayBlackRound.ttf");
static GSF_DISPLAY_LIGHT: &[u8] =
    include_bytes!("../../assets/fonts/GoogleSansFlex-DisplayLight.ttf");
static GSF_DISPLAY_SLANT_BOLD: &[u8] =
    include_bytes!("../../assets/fonts/GoogleSansFlex-DisplaySlantBold.ttf");
static GSF_ALARM_HOURS: &[u8] =
    include_bytes!("../../assets/fonts/GoogleSansFlex-AlarmHours.ttf");
static GSF_ALARM_MINUTES: &[u8] =
    include_bytes!("../../assets/fonts/GoogleSansFlex-AlarmMinutes.ttf");
static GSF_ALARM_WIDE_HOURS: &[u8] =
    include_bytes!("../../assets/fonts/GoogleSansFlex-AlarmWideHours.ttf");
static GSF_ALARM_WIDE_MINUTES: &[u8] =
    include_bytes!("../../assets/fonts/GoogleSansFlex-AlarmWideMinutes.ttf");
static GSC_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/GoogleSansCode-Medium.ttf");
static GSC_BOLD: &[u8] = include_bytes!("../../assets/fonts/GoogleSansCode-Bold.ttf");
static LUCIDE: &[u8] = include_bytes!("../../assets/fonts/lucide.ttf");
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

#[cfg_attr(not(test), allow(dead_code))]
pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("m3e_body".into()))
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("m3e_medium".into()))
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("m3e_semibold".into()))
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("m3e_display".into()))
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_display_round(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("m3e_display_round".into()))
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_display_tall(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("m3e_display_tall".into()))
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_display_slant(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("m3e_display_slant".into()))
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_display_wide(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("m3e_display_wide".into()))
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_display_ultra_tall(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("m3e_display_ultra_tall".into()))
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_display_black_round(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("m3e_display_black_round".into()))
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_display_light(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("m3e_display_light".into()))
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_display_slant_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("m3e_display_slant_bold".into()))
}

#[inline]
fn resolve_m3e_display_axis(ctx: &egui::Context, family_name: &'static str, size: f32) -> FontId {
    let has_fam = ctx.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| *fam == FontFamily::Name(family_name.into()))
    });
    if has_fam {
        return FontId::new(size, FontFamily::Name(family_name.into()));
    }
    let has_display = ctx.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| *fam == FontFamily::Name("m3e_display".into()))
    });
    if has_display {
        return m3e_display(size);
    }
    let has_bold = ctx.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| *fam == FontFamily::Name("bold".into()))
    });
    if has_bold {
        bold(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

/// Context-aware `GoogleSansFlex-DisplayRound` font helper with graceful fallback in headless tests.
#[cfg_attr(not(test), allow(dead_code))]
pub fn font_display_round(ctx: &egui::Context, size: f32) -> FontId {
    resolve_m3e_display_axis(ctx, "m3e_display_round", size)
}

/// Context-aware `GoogleSansFlex-DisplayTall` font helper with graceful fallback in headless tests.
#[cfg_attr(not(test), allow(dead_code))]
pub fn font_display_tall(ctx: &egui::Context, size: f32) -> FontId {
    resolve_m3e_display_axis(ctx, "m3e_display_tall", size)
}

/// Context-aware `GoogleSansFlex-DisplaySlant` font helper with graceful fallback in headless tests.
#[cfg_attr(not(test), allow(dead_code))]
pub fn font_display_slant(ctx: &egui::Context, size: f32) -> FontId {
    resolve_m3e_display_axis(ctx, "m3e_display_slant", size)
}

/// Context-aware `GoogleSansFlex-DisplayWide` (`wdth=125, wght=1000, ROND=50, opsz=144`).
#[cfg_attr(not(test), allow(dead_code))]
pub fn font_display_wide(ctx: &egui::Context, size: f32) -> FontId {
    resolve_m3e_display_axis(ctx, "m3e_display_wide", size)
}

/// Context-aware `GoogleSansFlex-DisplayUltraTall` (`wdth=32, wght=750, opsz=144`).
#[cfg_attr(not(test), allow(dead_code))]
pub fn font_display_ultra_tall(ctx: &egui::Context, size: f32) -> FontId {
    resolve_m3e_display_axis(ctx, "m3e_display_ultra_tall", size)
}

/// Context-aware `GoogleSansFlex-DisplayTallThin` (`wdth=38, wght=350, opsz=144`).
pub fn font_display_tall_thin(ctx: &egui::Context, size: f32) -> FontId {
    resolve_m3e_display_axis(ctx, "m3e_display_tall_thin", size)
}

/// Context-aware `GoogleSansFlex-DisplayBlackRound` (`ROND=100, wght=900`) font helper.
#[cfg_attr(not(test), allow(dead_code))]
pub fn font_display_black_round(ctx: &egui::Context, size: f32) -> FontId {
    resolve_m3e_display_axis(ctx, "m3e_display_black_round", size)
}

/// Context-aware `GoogleSansFlex-DisplayLight` (`wght=250, wdth=100`) font helper.
#[cfg_attr(not(test), allow(dead_code))]
pub fn font_display_light(ctx: &egui::Context, size: f32) -> FontId {
    resolve_m3e_display_axis(ctx, "m3e_display_light", size)
}

/// Context-aware `GoogleSansFlex-DisplaySlantBold` (`slnt=-10, wght=800`) font helper.
#[cfg_attr(not(test), allow(dead_code))]
pub fn font_display_slant_bold(ctx: &egui::Context, size: f32) -> FontId {
    resolve_m3e_display_axis(ctx, "m3e_display_slant_bold", size)
}

/// Context-aware `GoogleSansFlex-AlarmHours` (`wdth=25, wght=440, opsz=144`) digit-subset helper.
pub fn font_alarm_hours(ctx: &egui::Context, size: f32) -> FontId {
    resolve_m3e_display_axis(ctx, "m3e_alarm_hours", size)
}

/// Context-aware `GoogleSansFlex-AlarmMinutes` (`wdth=25, wght=330, opsz=144`) digit-subset helper.
pub fn font_alarm_minutes(ctx: &egui::Context, size: f32) -> FontId {
    resolve_m3e_display_axis(ctx, "m3e_alarm_minutes", size)
}

/// Context-aware `GoogleSansFlex-AlarmWideHours` (`wdth=62, wght=460, opsz=144`) digit-subset helper.
pub fn font_alarm_wide_hours(ctx: &egui::Context, size: f32) -> FontId {
    resolve_m3e_display_axis(ctx, "m3e_alarm_wide_hours", size)
}

/// Context-aware `GoogleSansFlex-AlarmWideMinutes` (`wdth=62, wght=340, opsz=144`) digit-subset helper.
pub fn font_alarm_wide_minutes(ctx: &egui::Context, size: f32) -> FontId {
    resolve_m3e_display_axis(ctx, "m3e_alarm_wide_minutes", size)
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_italic(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("m3e_italic".into()))
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_mono_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("m3e_mono_bold".into()))
}

#[cfg(windows)]
fn windows_fonts_dir() -> std::path::PathBuf {
    std::env::var_os("SystemRoot")
        .map(|r| std::path::PathBuf::from(r).join("Fonts"))
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows\Fonts"))
}

/// Maps a read-only system font file for the process lifetime so `FontData::from_static`
/// stays zero-copy (`Cow::Borrowed`) without cloning bytes into Private Working Set.
#[cfg(windows)]
fn map_file_readonly_static(path: &std::path::Path) -> Option<&'static [u8]> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, GetFileSizeEx, OPEN_EXISTING,
    };
    use windows::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY,
    };
    use windows::core::PCWSTR;

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: Null-terminated UTF-16 path; handles are closed right after mapping and the
    // read-only view stays mapped for `'static` process lifetime so `FontData::from_static` never dangles.
    unsafe {
        let file = CreateFileW(
            PCWSTR(wide.as_ptr()),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            HANDLE::default(),
        )
        .ok()?;
        let mut size: i64 = 0;
        let got_size = GetFileSizeEx(file, &mut size).is_ok();
        let Ok(len) = usize::try_from(size) else {
            let _ = CloseHandle(file);
            return None;
        };
        if !got_size || len == 0 {
            let _ = CloseHandle(file);
            return None;
        }
        let mapping = CreateFileMappingW(file, None, PAGE_READONLY, 0, 0, PCWSTR::null());
        let _ = CloseHandle(file);
        let Ok(mapping) = mapping else {
            return None;
        };
        let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
        let _ = CloseHandle(mapping);
        if view.Value.is_null() {
            return None;
        }
        Some(std::slice::from_raw_parts(view.Value.cast::<u8>(), len))
    }
}

#[cfg(windows)]
fn load_windows_segoe_fonts() -> &'static [Option<&'static [u8]>; 4] {
    static SEGOE: OnceLock<[Option<&'static [u8]>; 4]> = OnceLock::new();
    SEGOE.get_or_init(|| {
        let fonts_dir = windows_fonts_dir();
        let map_opt = |name: &str| map_file_readonly_static(&fonts_dir.join(name));
        let regular = map_opt("SegUIVar.ttf").or_else(|| map_opt("segoeui.ttf"));
        let light = map_opt("segoeuil.ttf");
        let semibold = map_opt("seguisb.ttf");
        let bold = map_opt("segoeuib.ttf");
        [regular, light, semibold, bold]
    })
}

#[cfg(not(windows))]
fn load_windows_segoe_fonts() -> &'static [Option<&'static [u8]>; 4] {
    &[None, None, None, None]
}

#[cfg(windows)]
fn load_windows_fallback_fonts_uncached() -> Vec<(String, Arc<FontData>)> {
    let fonts_dir = windows_fonts_dir();
    let mut out = Vec::new();
    for (key, file) in [
        ("sys_segoeui", "segoeui.ttf"),
        ("sys_seguisym", "seguisym.ttf"),
        ("sys_seguiemj", "seguiemj.ttf"),
    ] {
        if let Some(bytes) = map_file_readonly_static(&fonts_dir.join(file)) {
            out.push((key.to_owned(), Arc::new(FontData::from_static(bytes))));
        }
    }
    for cjk_file in ["YuGothR.ttc", "meiryo.ttc", "msyh.ttc", "malgun.ttf"] {
        if let Some(bytes) = map_file_readonly_static(&fonts_dir.join(cjk_file)) {
            let mut fd = FontData::from_static(bytes);
            fd.index = 0;
            out.push(("sys_cjk".to_owned(), Arc::new(fd)));
            break;
        }
    }
    out
}

#[cfg(not(windows))]
fn load_windows_fallback_fonts_uncached() -> Vec<(String, Arc<FontData>)> {
    Vec::new()
}

fn load_windows_fallback_fonts() -> &'static [(String, Arc<FontData>)] {
    static FALLBACKS: OnceLock<Vec<(String, Arc<FontData>)>> = OnceLock::new();
    FALLBACKS.get_or_init(load_windows_fallback_fonts_uncached)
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
            UiFontFamily::SegoeUi => {
                let [reg_b, light_b, sb_b, bold_b] = *load_windows_segoe_fonts();
                let insert_opt =
                    |fonts: &mut FontDefinitions, key: &str, bytes: Option<&'static [u8]>| {
                        bytes.map(|b| {
                            fonts
                                .font_data
                                .insert(key.to_owned(), Arc::new(FontData::from_static(b)));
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
            .insert(FontFamily::Proportional, bold_chain.clone());
        for fam in ["regular", "light", "medium", "semibold", "bold"] {
            fonts
                .families
                .insert(FontFamily::Name(fam.into()), bold_chain.clone());
        }
        fonts
            .families
            .insert(FontFamily::Name("display".into()), display_chain.clone());
        fonts
            .families
            .insert(FontFamily::Name("extrabold".into()), display_chain);
        fonts
            .families
            .insert(FontFamily::Monospace, vec![mono_key.clone(), inter_regular.clone()]);
        fonts.families.insert(
            FontFamily::Name("m3e_mono_bold".into()),
            vec![mono_key, inter_regular.clone()],
        );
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
            .insert(FontFamily::Monospace, vec![mono_key.clone(), inter_regular.clone()]);
        fonts.families.insert(
            FontFamily::Name("m3e_mono_bold".into()),
            vec![mono_key, inter_regular.clone()],
        );
    }

    // Append Windows system Unicode/symbol/emoji/CJK fallbacks strictly at the END of every
    // text family so Inter / Segoe UI remain primary for Latin & Vietnamese glyphs.
    let fallbacks = load_windows_fallback_fonts();
    if !fallbacks.is_empty() {
        let mut fallback_keys = Vec::with_capacity(fallbacks.len());
        for (key, data) in fallbacks {
            fonts.font_data.insert(key.clone(), Arc::clone(data));
            fallback_keys.push(key.clone());
        }
        for fam in [
            FontFamily::Proportional,
            FontFamily::Name("regular".into()),
            FontFamily::Name("light".into()),
            FontFamily::Name("medium".into()),
            FontFamily::Name("semibold".into()),
            FontFamily::Name("bold".into()),
            FontFamily::Name("display".into()),
            FontFamily::Name("extrabold".into()),
            FontFamily::Monospace,
            FontFamily::Name("m3e_mono_bold".into()),
        ] {
            if let Some(chain) = fonts.families.get_mut(&fam) {
                chain.extend(fallback_keys.iter().cloned());
            }
        }
    }

    fonts
}

/// Builds `FontDefinitions` for M3E Expressive across 4 Vietnamese-safe `M3eFontPairing`
/// presets (`Rounded`, `Geometric`, `Editorial`, `Mono`) using static-baked Google Sans Flex
/// and Google Sans Code fonts, keeping Classic families untouched.
pub fn build_m3e_font_definitions(all_bold: bool, pairing: M3eFontPairing) -> FontDefinitions {
    let mut fonts = build_font_definitions(UiFontFamily::Inter, all_bold);
    let gsf_body = "gsf_body".to_owned();
    let gsf_medium = "gsf_medium".to_owned();
    let gsf_semibold = "gsf_semibold".to_owned();
    let gsf_italic = "gsf_italic".to_owned();
    let gsf_display_round = "gsf_display_round".to_owned();
    let gsf_display_tall = "gsf_display_tall".to_owned();
    let gsf_display_slant = "gsf_display_slant".to_owned();
    let gsf_display_wide = "gsf_display_wide".to_owned();
    let gsf_display_ultra_tall = "gsf_display_ultra_tall".to_owned();
    let gsf_display_tall_thin = "gsf_display_tall_thin".to_owned();
    let gsf_display_black_round = "gsf_display_black_round".to_owned();
    let gsf_display_light = "gsf_display_light".to_owned();
    let gsf_display_slant_bold = "gsf_display_slant_bold".to_owned();
    let gsf_alarm_hours = "gsf_alarm_hours".to_owned();
    let gsf_alarm_minutes = "gsf_alarm_minutes".to_owned();
    let gsf_alarm_wide_hours = "gsf_alarm_wide_hours".to_owned();
    let gsf_alarm_wide_minutes = "gsf_alarm_wide_minutes".to_owned();
    let gsc_medium = "gsc_medium".to_owned();
    let gsc_bold = "gsc_bold".to_owned();

    for (key, bytes) in [
        (&gsf_body, GSF_BODY),
        (&gsf_medium, GSF_MEDIUM),
        (&gsf_semibold, GSF_SEMIBOLD),
        (&gsf_italic, GSF_ITALIC),
        (&gsf_display_round, GSF_DISPLAY_ROUND),
        (&gsf_display_tall, GSF_DISPLAY_TALL),
        (&gsf_display_slant, GSF_DISPLAY_SLANT),
        (&gsf_display_wide, GSF_DISPLAY_WIDE),
        (&gsf_display_ultra_tall, GSF_DISPLAY_ULTRA_TALL),
        (&gsf_display_tall_thin, GSF_DISPLAY_TALL_THIN),
        (&gsf_display_black_round, GSF_DISPLAY_BLACK_ROUND),
        (&gsf_display_light, GSF_DISPLAY_LIGHT),
        (&gsf_display_slant_bold, GSF_DISPLAY_SLANT_BOLD),
        (&gsf_alarm_hours, GSF_ALARM_HOURS),
        (&gsf_alarm_minutes, GSF_ALARM_MINUTES),
        (&gsf_alarm_wide_hours, GSF_ALARM_WIDE_HOURS),
        (&gsf_alarm_wide_minutes, GSF_ALARM_WIDE_MINUTES),
        (&gsc_medium, GSC_MEDIUM),
        (&gsc_bold, GSC_BOLD),
    ] {
        fonts
            .font_data
            .insert(key.clone(), Arc::new(FontData::from_static(bytes)));
    }

    let fallback_keys: Vec<String> = load_windows_fallback_fonts()
        .iter()
        .map(|(k, _)| k.clone())
        .collect();

    let mut add_m3e_fam = |name: &str, mut chain: Vec<String>| {
        chain.extend(fallback_keys.iter().cloned());
        fonts
            .families
            .insert(FontFamily::Name(name.into()), chain);
    };

    add_m3e_fam(
        "m3e_display_round",
        vec![
            gsf_display_round.clone(),
            "inter_extrabold".to_owned(),
            "inter_regular".to_owned(),
        ],
    );
    add_m3e_fam(
        "m3e_display_tall",
        vec![
            gsf_display_tall.clone(),
            "inter_extrabold".to_owned(),
            "inter_regular".to_owned(),
        ],
    );
    add_m3e_fam(
        "m3e_display_slant",
        vec![
            gsf_display_slant.clone(),
            "inter_extrabold".to_owned(),
            "inter_regular".to_owned(),
        ],
    );
    add_m3e_fam(
        "m3e_display_wide",
        vec![
            gsf_display_wide,
            "inter_extrabold".to_owned(),
            "inter_regular".to_owned(),
        ],
    );
    add_m3e_fam(
        "m3e_display_ultra_tall",
        vec![
            gsf_display_ultra_tall,
            "inter_extrabold".to_owned(),
            "inter_regular".to_owned(),
        ],
    );
    add_m3e_fam(
        "m3e_display_tall_thin",
        vec![
            gsf_display_tall_thin,
            "inter_light".to_owned(),
            "inter_regular".to_owned(),
        ],
    );
    add_m3e_fam(
        "m3e_display_black_round",
        vec![
            gsf_display_black_round,
            "inter_extrabold".to_owned(),
            "inter_regular".to_owned(),
        ],
    );
    add_m3e_fam(
        "m3e_display_light",
        vec![
            gsf_display_light,
            "inter_light".to_owned(),
            "inter_regular".to_owned(),
        ],
    );
    add_m3e_fam(
        "m3e_display_slant_bold",
        vec![
            gsf_display_slant_bold,
            "inter_extrabold".to_owned(),
            "inter_regular".to_owned(),
        ],
    );
    add_m3e_fam(
        "m3e_alarm_hours",
        vec![
            gsf_alarm_hours,
            "inter_extrabold".to_owned(),
            "inter_regular".to_owned(),
        ],
    );
    add_m3e_fam(
        "m3e_alarm_minutes",
        vec![
            gsf_alarm_minutes,
            "inter_light".to_owned(),
            "inter_regular".to_owned(),
        ],
    );
    add_m3e_fam(
        "m3e_alarm_wide_hours",
        vec![
            gsf_alarm_wide_hours,
            "inter_extrabold".to_owned(),
            "inter_regular".to_owned(),
        ],
    );
    add_m3e_fam(
        "m3e_alarm_wide_minutes",
        vec![
            gsf_alarm_wide_minutes,
            "inter_light".to_owned(),
            "inter_regular".to_owned(),
        ],
    );
    add_m3e_fam(
        "m3e_mono_bold",
        vec![
            gsc_bold.clone(),
            gsc_medium.clone(),
            "bong_mono".to_owned(),
            "inter_regular".to_owned(),
        ],
    );
    add_m3e_fam(
        "m3e_italic",
        vec![
            gsf_italic.clone(),
            gsf_body.clone(),
            "inter_regular".to_owned(),
        ],
    );

    match pairing {
        M3eFontPairing::Rounded => {
            add_m3e_fam(
                "m3e_body",
                vec![gsf_body.clone(), "inter_regular".to_owned()],
            );
            add_m3e_fam(
                "m3e_medium",
                vec![
                    gsf_medium.clone(),
                    "inter_medium".to_owned(),
                    "inter_regular".to_owned(),
                ],
            );
            add_m3e_fam(
                "m3e_semibold",
                vec![
                    gsf_semibold.clone(),
                    "inter_semibold".to_owned(),
                    "inter_regular".to_owned(),
                ],
            );
            add_m3e_fam(
                "m3e_display",
                vec![
                    gsf_display_round,
                    "inter_extrabold".to_owned(),
                    "inter_regular".to_owned(),
                ],
            );
        }
        M3eFontPairing::Geometric => {
            add_m3e_fam(
                "m3e_body",
                vec![gsf_body.clone(), "inter_regular".to_owned()],
            );
            add_m3e_fam(
                "m3e_medium",
                vec![
                    gsf_medium.clone(),
                    "inter_medium".to_owned(),
                    "inter_regular".to_owned(),
                ],
            );
            add_m3e_fam(
                "m3e_semibold",
                vec![
                    gsf_semibold.clone(),
                    "inter_semibold".to_owned(),
                    "inter_regular".to_owned(),
                ],
            );
            add_m3e_fam(
                "m3e_display",
                vec![
                    gsf_display_tall.clone(),
                    "inter_extrabold".to_owned(),
                    "inter_regular".to_owned(),
                ],
            );
        }
        M3eFontPairing::Editorial => {
            add_m3e_fam(
                "m3e_body",
                vec![gsf_body.clone(), "inter_regular".to_owned()],
            );
            add_m3e_fam(
                "m3e_medium",
                vec![
                    gsf_medium.clone(),
                    "inter_medium".to_owned(),
                    "inter_regular".to_owned(),
                ],
            );
            add_m3e_fam(
                "m3e_semibold",
                vec![
                    gsf_semibold,
                    "inter_semibold".to_owned(),
                    "inter_regular".to_owned(),
                ],
            );
            add_m3e_fam(
                "m3e_display",
                vec![
                    gsf_display_slant,
                    "inter_extrabold".to_owned(),
                    "inter_regular".to_owned(),
                ],
            );
        }
        M3eFontPairing::Mono => {
            add_m3e_fam(
                "m3e_body",
                vec![gsc_medium.clone(), gsf_body, "inter_regular".to_owned()],
            );
            add_m3e_fam(
                "m3e_medium",
                vec![
                    gsc_medium.clone(),
                    gsf_medium,
                    "inter_medium".to_owned(),
                    "inter_regular".to_owned(),
                ],
            );
            add_m3e_fam(
                "m3e_semibold",
                vec![
                    gsc_bold.clone(),
                    gsc_medium,
                    "inter_semibold".to_owned(),
                    "inter_regular".to_owned(),
                ],
            );
            add_m3e_fam(
                "m3e_display",
                vec![
                    gsc_bold,
                    gsf_display_tall,
                    "inter_extrabold".to_owned(),
                    "inter_regular".to_owned(),
                ],
            );
        }
    }
    fonts
}

/// Generation-gated M3E font installer adding pairing-specific Display/Body faces over Inter.
pub fn install_m3e_fonts(
    ctx: &egui::Context,
    all_bold: bool,
    pairing: M3eFontPairing,
) -> bool {
    let cache_id = egui::Id::new("bong_installed_font_family");
    let m3e_id = egui::Id::new("bong_installed_m3e_fonts");
    let pairing_id = egui::Id::new("bong_installed_m3e_pairing");
    let already = ctx.data(|d| {
        d.get_temp::<(UiFontFamily, bool)>(cache_id) == Some((UiFontFamily::Inter, all_bold))
            && d.get_temp::<bool>(m3e_id) == Some(true)
            && d.get_temp::<M3eFontPairing>(pairing_id) == Some(pairing)
    });
    if already {
        return false;
    }
    ctx.set_fonts(build_m3e_font_definitions(all_bold, pairing));
    ctx.data_mut(|d| {
        d.insert_temp(cache_id, (UiFontFamily::Inter, all_bold));
        d.insert_temp(m3e_id, true);
        d.insert_temp(pairing_id, pairing);
    });
    true
}

/// Installs the Classic definitions when switching UI families or changing the Classic font.
pub fn install_fonts(ctx: &egui::Context, family: UiFontFamily, all_bold: bool) -> bool {
    let cache_id = egui::Id::new("bong_installed_font_family");
    let m3e_id = egui::Id::new("bong_installed_m3e_fonts");
    let pairing_id = egui::Id::new("bong_installed_m3e_pairing");
    let key = (family, all_bold);
    let already_installed = ctx.data(|d| {
        d.get_temp::<(UiFontFamily, bool)>(cache_id) == Some(key)
            && d.get_temp::<bool>(m3e_id) != Some(true)
    });
    if already_installed {
        return false;
    }
    ctx.set_fonts(build_font_definitions(family, all_bold));
    ctx.data_mut(|d| {
        d.insert_temp(cache_id, key);
        d.remove_temp::<bool>(m3e_id);
        d.remove_temp::<M3eFontPairing>(pairing_id);
    });
    tracing::info!(
        "Installed 5-weight Vietnamese font family: {} (all_bold={})",
        family.display_name(),
        all_bold
    );
    true
}

/// Clears the installed-font generation key so the next `install_fonts` forces `egui` to
/// re-emit its full font atlas texture (used after D3D11 device-lost recovery).
pub fn reset_font_cache(ctx: &egui::Context) {
    let cache_id = egui::Id::new("bong_installed_font_family");
    let m3e_id = egui::Id::new("bong_installed_m3e_fonts");
    let pairing_id = egui::Id::new("bong_installed_m3e_pairing");
    ctx.data_mut(|d| {
        d.remove_temp::<(UiFontFamily, bool)>(cache_id);
        d.remove_temp::<bool>(m3e_id);
        d.remove_temp::<M3eFontPairing>(pairing_id);
    });
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn configure_vietnamese_fonts(ctx: &egui::Context) {
    install_fonts(ctx, UiFontFamily::Inter, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m3e_fonts_reinstall_after_switching_to_classic_with_the_same_base_font() {
        let ctx = egui::Context::default();
        let pairing = M3eFontPairing::Editorial;
        let display_family = FontFamily::Name("m3e_display".into());
        let classic_defs = build_font_definitions(UiFontFamily::Inter, false);
        let m3e_defs = build_m3e_font_definitions(false, pairing);
        assert_ne!(
            classic_defs.families.get(&display_family),
            m3e_defs.families.get(&display_family)
        );
        let assert_display_chain = |expected: &FontDefinitions| {
            let _ = ctx.run(Default::default(), |ctx| {
                ctx.fonts(|f| {
                    assert_eq!(
                        f.lock().fonts.definitions().families.get(&display_family),
                        expected.families.get(&display_family)
                    );
                });
            });
        };

        assert!(install_m3e_fonts(&ctx, false, pairing));
        assert_display_chain(&m3e_defs);
        assert!(install_fonts(&ctx, UiFontFamily::Inter, false));
        assert_display_chain(&classic_defs);
        assert!(install_m3e_fonts(&ctx, false, pairing));
        assert_display_chain(&m3e_defs);
        assert!(!install_m3e_fonts(&ctx, false, pairing));
    }

    #[test]
    fn font_registry_maps_display_to_bold_with_regular_fallback_chains() {
        assert_eq!(display_font_id(20.0), bold(20.0));
        for family in [UiFontFamily::Inter, UiFontFamily::SegoeUi] {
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
                let last_non_sys = list.iter().rfind(|k| !k.starts_with("sys_")).map(String::as_str);
                assert_eq!(last_non_sys, Some("inter_regular"));
            }
            if family == UiFontFamily::Inter {
                assert_eq!(
                    defs.families[&FontFamily::Name("display".into())][0],
                    "inter_extrabold"
                );
            }
            assert!(defs.families.contains_key(&FontFamily::Monospace));
            for (k, d) in &defs.font_data {
                assert!(
                    matches!(d.font, std::borrow::Cow::Borrowed(_)),
                    "font {k} must stay zero-copy Cow::Borrowed"
                );
            }
        }

        let bold_defs = build_font_definitions(UiFontFamily::Inter, true);
        assert_eq!(bold_defs.families[&FontFamily::Proportional][0], "inter_extrabold");
        for fam in ["light", "regular", "medium", "semibold"] {
            assert_eq!(
                bold_defs.families[&FontFamily::Name(fam.into())][0],
                "inter_extrabold",
                "all_bold must map {fam} to the bold face"
            );
        }
        for fam in ["bold", "display", "extrabold"] {
            assert_eq!(
                bold_defs.families[&FontFamily::Name(fam.into())][0],
                "inter_extrabold",
                "all_bold must keep {fam} on bold_chain (800)"
            );
        }
        assert_eq!(bold_defs.families[&FontFamily::Monospace][0], "bong_mono");

        let migrated: FontChoice =
            serde_json::from_str("\"plus-jakarta-sans\"").expect("alias deserializes");
        assert_eq!(migrated, FontChoice::Preset);

        let ctx = egui::Context::default();
        assert!(install_fonts(&ctx, UiFontFamily::Inter, false));
        assert!(!install_fonts(&ctx, UiFontFamily::Inter, false));
        assert!(install_fonts(&ctx, UiFontFamily::Inter, true));
        assert!(!install_fonts(&ctx, UiFontFamily::Inter, true));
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

    #[test]
    fn windows_system_fallback_fonts_append_strictly_after_primary_and_inter_chains() {
        let expected_sys: Vec<String> = load_windows_fallback_fonts()
            .iter()
            .map(|(k, _)| k.clone())
            .collect();

        for family in [UiFontFamily::Inter, UiFontFamily::SegoeUi] {
            for all_bold in [false, true] {
                let defs = build_font_definitions(family, all_bold);
                assert_eq!(
                    defs.families[&FontFamily::Name("icons".into())],
                    vec!["lucide".to_owned()],
                    "icons family must remain pure Lucide"
                );

                for fam in [
                    FontFamily::Proportional,
                    FontFamily::Name("regular".into()),
                    FontFamily::Name("light".into()),
                    FontFamily::Name("medium".into()),
                    FontFamily::Name("semibold".into()),
                    FontFamily::Name("bold".into()),
                    FontFamily::Name("display".into()),
                    FontFamily::Name("extrabold".into()),
                    FontFamily::Monospace,
                ] {
                    let chain = defs.families.get(&fam).expect("text family present");
                    let inter_idx = chain
                        .iter()
                        .rposition(|k| k == "inter_regular")
                        .expect("inter_regular present");
                    let first_sys_idx = chain.iter().position(|k| k.starts_with("sys_"));
                    if !expected_sys.is_empty() {
                        let sys_start = first_sys_idx.expect("sys_* fallbacks appended");
                        assert!(
                            sys_start > inter_idx,
                            "{family:?} all_bold={all_bold} {fam:?}: sys fallbacks must appear strictly after inter_regular"
                        );
                        assert_eq!(&chain[sys_start..], expected_sys.as_slice());
                    } else {
                        assert_eq!(first_sys_idx, None);
                    }
                }
            }
        }

        #[cfg(windows)]
        {
            let ctx = egui::Context::default();
            install_fonts(&ctx, UiFontFamily::Inter, false);
            let _ = ctx.run(Default::default(), |ctx| {
                ctx.fonts(|f| {
                    for ch in ['★', '𝐀', '🎵', '日'] {
                        assert!(
                            f.has_glyph(&regular(14.0), ch),
                            "fallback chain missing glyph '{ch}' (U+{:04X})",
                            ch as u32
                        );
                    }
                });
            });
        }
    }

    #[test]
    fn m3e_font_pairings_cover_vietnamese_stay_zero_copy_and_leave_classic_untouched() {
        let ctx = egui::Context::default();
        let classic_defs = build_font_definitions(UiFontFamily::Inter, false);
        assert!(classic_defs
            .families
            .contains_key(&FontFamily::Name("m3e_mono_bold".into())));
        let sample = "Đời Buồn Hàng đợi Không Trọng Lực Sống Chất Và Đẹp Trai ạ ộ ệ ư ơ ắ ằ ẳ ẵ ặ";
        let mut display_heads = std::collections::HashSet::new();

        for pairing in M3eFontPairing::ALL {
            assert!(install_m3e_fonts(&ctx, false, pairing));
            assert!(!install_m3e_fonts(&ctx, false, pairing));

            let defs = build_m3e_font_definitions(false, pairing);
            assert_eq!(
                defs.families[&FontFamily::Proportional],
                classic_defs.families[&FontFamily::Proportional]
            );
            for (k, d) in &defs.font_data {
                assert!(
                    matches!(d.font, std::borrow::Cow::Borrowed(_)),
                    "m3e font {k} must stay zero-copy Cow::Borrowed"
                );
            }
            let disp_chain = &defs.families[&FontFamily::Name("m3e_display".into())];
            assert!(disp_chain.iter().any(|k| k == "inter_regular"));
            display_heads.insert(disp_chain[0].clone());

            let _ = ctx.run(Default::default(), |ctx| {
                ctx.fonts(|f| {
                    for ch in sample.chars().filter(|c| !c.is_whitespace()) {
                        for (role_name, font_id) in [
                            ("m3e_display", m3e_display(22.0)),
                            ("m3e_semibold", m3e_semibold(16.0)),
                            ("m3e_medium", m3e_medium(14.0)),
                            ("m3e_body", m3e_body(14.0)),
                            ("m3e_mono_bold", m3e_mono_bold(13.0)),
                        ] {
                            assert!(
                                f.has_glyph(&font_id, ch),
                                "{pairing:?} {role_name} missing glyph '{ch}' (U+{:04X})",
                                ch as u32
                            );
                        }
                    }
                });
            });
        }
        #[cfg(windows)]
        assert_eq!(
            display_heads.len(),
            4,
            "expected all 4 M3E font pairings to have distinct primary display heads on Windows, got {display_heads:?}"
        );
        #[cfg(not(windows))]
        assert!(
            display_heads.len() >= 3,
            "expected distinct M3E display chains across pairings, got {display_heads:?}"
        );
    }

    #[test]
    fn editorial_preset_keeps_m3e_medium_non_italic_and_exposes_dedicated_italic() {
        let defs = build_m3e_font_definitions(false, M3eFontPairing::Editorial);
        let medium_head = &defs.families[&FontFamily::Name("m3e_medium".into())][0];
        let display_head = &defs.families[&FontFamily::Name("m3e_display".into())][0];
        let italic_head = &defs.families[&FontFamily::Name("m3e_italic".into())][0];
        assert_eq!(medium_head, "gsf_medium");
        assert_ne!(medium_head, "gsf_italic");
        assert_eq!(display_head, "gsf_display_slant");
        assert_eq!(italic_head, "gsf_italic");
        assert_eq!(m3e_italic(14.0), FontId::new(14.0, FontFamily::Name("m3e_italic".into())));
    }

    #[test]
    fn dedicated_display_tall_and_slant_axes_are_registered_across_all_pairings() {
        let ctx = egui::Context::default();
        for pairing in M3eFontPairing::ALL {
            let defs = build_m3e_font_definitions(false, pairing);
            for (fam, head) in [
                ("m3e_display_tall", "gsf_display_tall"),
                ("m3e_display_slant", "gsf_display_slant"),
                ("m3e_display_round", "gsf_display_round"),
                ("m3e_display_wide", "gsf_display_wide"),
                ("m3e_display_ultra_tall", "gsf_display_ultra_tall"),
                ("m3e_display_tall_thin", "gsf_display_tall_thin"),
                ("m3e_display_black_round", "gsf_display_black_round"),
                ("m3e_display_light", "gsf_display_light"),
                ("m3e_display_slant_bold", "gsf_display_slant_bold"),
            ] {
                assert_eq!(
                    defs.families[&FontFamily::Name(fam.into())][0],
                    head
                );
            }
        }
        let _ = ctx.run(Default::default(), |ctx| {
            assert_eq!(
                font_display_tall_thin(ctx, 24.0),
                FontId::proportional(24.0)
            );
        });
        install_m3e_fonts(&ctx, false, M3eFontPairing::Rounded);
        let _ = ctx.run(Default::default(), |ctx| {
            assert_eq!(font_display_round(ctx, 24.0), m3e_display_round(24.0));
            assert_eq!(font_display_tall(ctx, 24.0), m3e_display_tall(24.0));
            assert_eq!(font_display_slant(ctx, 24.0), m3e_display_slant(24.0));
            assert_eq!(font_display_wide(ctx, 24.0), m3e_display_wide(24.0));
            assert_eq!(
                font_display_ultra_tall(ctx, 24.0),
                m3e_display_ultra_tall(24.0)
            );
            assert_eq!(
                font_display_tall_thin(ctx, 24.0).family,
                FontFamily::Name("m3e_display_tall_thin".into())
            );
            assert_eq!(
                font_display_black_round(ctx, 24.0),
                m3e_display_black_round(24.0)
            );
            assert_eq!(font_display_light(ctx, 24.0), m3e_display_light(24.0));
            assert_eq!(font_display_slant_bold(ctx, 24.0), m3e_display_slant_bold(24.0));
        });
    }

    fn sfnt_has_table(bytes: &[u8], tag: &[u8; 4]) -> bool {
        if bytes.len() < 12 {
            return false;
        }
        let num_tables = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
        for i in 0..num_tables {
            let off = 12 + i * 16;
            if off + 4 <= bytes.len() && &bytes[off..off + 4] == tag {
                return true;
            }
        }
        false
    }

    #[test]
    fn baked_google_sans_fonts_are_static_have_valid_space_advance_and_full_vietnamese_nfc() {
        let viet_nfc = concat!(
            "aàáảãạăằắẳẵặâầấẩẫậ",
            "eèéẻẽẹêềếểễệ",
            "iìíỉĩị",
            "oòóỏõọôồốổỗộơờớởỡợ",
            "uùúủũụưừứửữự",
            "yỳýỷỹỵ",
            "đ"
        );
        let all_baked = [
            ("GoogleSansFlex-Body", GSF_BODY, true),
            ("GoogleSansFlex-Medium", GSF_MEDIUM, true),
            ("GoogleSansFlex-SemiBold", GSF_SEMIBOLD, true),
            ("GoogleSansFlex-Italic", GSF_ITALIC, true),
            ("GoogleSansFlex-DisplayRound", GSF_DISPLAY_ROUND, true),
            ("GoogleSansFlex-DisplayTall", GSF_DISPLAY_TALL, false),
            ("GoogleSansFlex-DisplaySlant", GSF_DISPLAY_SLANT, true),
            ("GoogleSansFlex-DisplayWide", GSF_DISPLAY_WIDE, true),
            (
                "GoogleSansFlex-DisplayUltraTall",
                GSF_DISPLAY_ULTRA_TALL,
                true,
            ),
            (
                "GoogleSansFlex-DisplayTallThin",
                GSF_DISPLAY_TALL_THIN,
                true,
            ),
            (
                "GoogleSansFlex-DisplayBlackRound",
                GSF_DISPLAY_BLACK_ROUND,
                true,
            ),
            ("GoogleSansFlex-DisplayLight", GSF_DISPLAY_LIGHT, true),
            ("GoogleSansFlex-DisplaySlantBold", GSF_DISPLAY_SLANT_BOLD, true),
            ("GoogleSansCode-Medium", GSC_MEDIUM, true),
            ("GoogleSansCode-Bold", GSC_BOLD, true),
        ];

        for (name, bytes, check_wide_space) in all_baked {
            assert!(
                !sfnt_has_table(bytes, b"fvar"),
                "{name} must strip variable fvar table"
            );
            assert!(
                !sfnt_has_table(bytes, b"gvar"),
                "{name} must strip variable gvar table"
            );

            // Test each baked font in isolation (no Inter fallback) so U+0020 and Vietnamese
            // coverage are guaranteed directly in the baked font itself.
            let mut single = FontDefinitions::empty();
            single
                .font_data
                .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
            single
                .families
                .insert(FontFamily::Proportional, vec![name.to_owned()]);
            let ctx = egui::Context::default();
            ctx.set_fonts(single);
            let font_sz = 24.0;
            let _ = ctx.run(Default::default(), |ctx| {
                ctx.fonts(|f| {
                    let fid = FontId::new(font_sz, FontFamily::Proportional);
                    let space_em = f.glyph_width(&fid, ' ') / font_sz;
                    let min_space = if check_wide_space { 0.22 } else { 0.18 };
                    assert!(
                        space_em >= min_space,
                        "{name} U+0020 advance width {space_em:.4} em < {min_space} em"
                    );
                    for ch in viet_nfc
                        .chars()
                        .chain(viet_nfc.chars().flat_map(char::to_uppercase))
                    {
                        assert!(
                            f.has_glyph(&fid, ch),
                            "{name} missing Vietnamese NFC glyph '{ch}' (U+{:04X})",
                            ch as u32
                        );
                        let advance = f.glyph_width(&fid, ch);
                        assert!(
                            advance.is_finite() && advance > 0.0,
                            "{name} invalid advance for '{ch}'"
                        );
                    }
                });
            });
        }
    }
}
