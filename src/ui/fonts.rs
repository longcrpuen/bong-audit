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
static PJS_REGULAR: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-Regular.ttf");
static PJS_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-Medium.ttf");
static PJS_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-SemiBold.ttf");
static PJS_BOLD: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-Bold.ttf");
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

#[cfg(windows)]
struct WindowsM3ePairingBytes {
    bahnschrift: Option<&'static [u8]>,
    cambria_bold: Option<&'static [u8]>,
    sitka_vf: Option<&'static [u8]>,
    cambria_ttc: Option<&'static [u8]>,
    georgia_bold: Option<&'static [u8]>,
    georgia_reg: Option<&'static [u8]>,
    consolas_bold: Option<&'static [u8]>,
    cascadia_mono: Option<&'static [u8]>,
}

#[cfg(windows)]
fn load_windows_m3e_pairing_fonts() -> &'static WindowsM3ePairingBytes {
    static PAIRING_FONTS: OnceLock<WindowsM3ePairingBytes> = OnceLock::new();
    PAIRING_FONTS.get_or_init(|| {
        let fonts_dir = windows_fonts_dir();
        let map_opt = |name: &str| map_file_readonly_static(&fonts_dir.join(name));
        WindowsM3ePairingBytes {
            bahnschrift: map_opt("bahnschrift.ttf"),
            cambria_bold: map_opt("cambriab.ttf"),
            sitka_vf: map_opt("SitkaVF.ttf"),
            cambria_ttc: map_opt("cambria.ttc"),
            georgia_bold: map_opt("georgiab.ttf"),
            georgia_reg: map_opt("georgia.ttf"),
            consolas_bold: map_opt("consolab.ttf"),
            cascadia_mono: map_opt("CascadiaMono.ttf"),
        }
    })
}

#[cfg(not(windows))]
struct WindowsM3ePairingBytes {
    bahnschrift: Option<&'static [u8]>,
    cambria_bold: Option<&'static [u8]>,
    sitka_vf: Option<&'static [u8]>,
    cambria_ttc: Option<&'static [u8]>,
    georgia_bold: Option<&'static [u8]>,
    georgia_reg: Option<&'static [u8]>,
    consolas_bold: Option<&'static [u8]>,
    cascadia_mono: Option<&'static [u8]>,
}

#[cfg(not(windows))]
fn load_windows_m3e_pairing_fonts() -> &'static WindowsM3ePairingBytes {
    &WindowsM3ePairingBytes {
        bahnschrift: None,
        cambria_bold: None,
        sitka_vf: None,
        cambria_ttc: None,
        georgia_bold: None,
        georgia_reg: None,
        consolas_bold: None,
        cascadia_mono: None,
    }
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
/// presets (`Rounded`, `Geometric`, `Editorial`, `Mono`), keeping Classic families untouched.
pub fn build_m3e_font_definitions(all_bold: bool, pairing: M3eFontPairing) -> FontDefinitions {
    let mut fonts = build_font_definitions(UiFontFamily::Inter, all_bold);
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

    let sys = load_windows_m3e_pairing_fonts();
    let mut insert_sys = |key: &str, bytes: Option<&'static [u8]>, ttc_idx: u32| -> Option<String> {
        bytes.map(|b| {
            let mut fd = FontData::from_static(b);
            fd.index = ttc_idx;
            fonts.font_data.insert(key.to_owned(), Arc::new(fd));
            key.to_owned()
        })
    };
    let bahnschrift = insert_sys("m3e_bahnschrift", sys.bahnschrift, 0);
    let cambria_b = insert_sys("m3e_cambria_bold", sys.cambria_bold, 0);
    let sitka_vf = insert_sys("m3e_sitka_vf", sys.sitka_vf, 0);
    let cambria_reg = insert_sys("m3e_cambria_reg", sys.cambria_ttc, 0);
    let g_bold = insert_sys("m3e_georgia_bold", sys.georgia_bold, 0);
    let g_reg = insert_sys("m3e_georgia_reg", sys.georgia_reg, 0);
    let c_bold = insert_sys("m3e_consolas_bold", sys.consolas_bold, 0);
    let cascadia_mono = insert_sys("m3e_cascadia_mono", sys.cascadia_mono, 0);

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

    let opt_push = |chain: &mut Vec<String>, opt: Option<String>| {
        if let Some(k) = opt {
            chain.push(k);
        }
    };

    let mut mono_bold_chain = Vec::new();
    opt_push(&mut mono_bold_chain, c_bold.clone());
    opt_push(&mut mono_bold_chain, cascadia_mono.clone());
    mono_bold_chain.push("bong_mono".to_owned());
    mono_bold_chain.push("inter_regular".to_owned());
    add_m3e_fam("m3e_mono_bold", mono_bold_chain);

    match pairing {
        M3eFontPairing::Rounded => {
            add_m3e_fam("m3e_body", vec![pjs_regular, "inter_regular".to_owned()]);
            add_m3e_fam(
                "m3e_medium",
                vec![pjs_medium, "inter_medium".to_owned(), "inter_regular".to_owned()],
            );
            add_m3e_fam(
                "m3e_semibold",
                vec![
                    pjs_semibold,
                    "inter_semibold".to_owned(),
                    "inter_regular".to_owned(),
                ],
            );
            add_m3e_fam(
                "m3e_display",
                vec![
                    pjs_bold,
                    "inter_extrabold".to_owned(),
                    "inter_regular".to_owned(),
                ],
            );
        }
        M3eFontPairing::Geometric => {
            let mut body_chain = Vec::new();
            opt_push(&mut body_chain, bahnschrift.clone());
            body_chain.push("inter_regular".to_owned());
            add_m3e_fam("m3e_body", body_chain);

            let mut med_chain = Vec::new();
            opt_push(&mut med_chain, bahnschrift.clone());
            med_chain.push("inter_medium".to_owned());
            med_chain.push("inter_regular".to_owned());
            add_m3e_fam("m3e_medium", med_chain);

            let mut sb_chain = Vec::new();
            opt_push(&mut sb_chain, bahnschrift.clone());
            sb_chain.push("inter_semibold".to_owned());
            sb_chain.push("inter_regular".to_owned());
            add_m3e_fam("m3e_semibold", sb_chain);

            let mut disp_chain = Vec::new();
            opt_push(&mut disp_chain, bahnschrift);
            disp_chain.push("inter_extrabold".to_owned());
            disp_chain.push("inter_regular".to_owned());
            add_m3e_fam("m3e_display", disp_chain);
        }
        M3eFontPairing::Editorial => {
            let mut body_chain = Vec::new();
            opt_push(&mut body_chain, sitka_vf.clone());
            opt_push(&mut body_chain, cambria_reg.clone());
            opt_push(&mut body_chain, g_reg.clone());
            body_chain.push(pjs_regular);
            body_chain.push("inter_regular".to_owned());
            add_m3e_fam("m3e_body", body_chain);

            let mut med_chain = Vec::new();
            opt_push(&mut med_chain, sitka_vf.clone());
            opt_push(&mut med_chain, cambria_reg);
            opt_push(&mut med_chain, g_reg);
            med_chain.push(pjs_medium);
            med_chain.push("inter_medium".to_owned());
            med_chain.push("inter_regular".to_owned());
            add_m3e_fam("m3e_medium", med_chain);

            let mut sb_chain = Vec::new();
            opt_push(&mut sb_chain, cambria_b.clone());
            opt_push(&mut sb_chain, sitka_vf.clone());
            opt_push(&mut sb_chain, g_bold.clone());
            sb_chain.push(pjs_semibold);
            sb_chain.push("inter_semibold".to_owned());
            sb_chain.push("inter_regular".to_owned());
            add_m3e_fam("m3e_semibold", sb_chain);

            let mut disp_chain = Vec::new();
            opt_push(&mut disp_chain, cambria_b);
            opt_push(&mut disp_chain, sitka_vf);
            opt_push(&mut disp_chain, g_bold);
            disp_chain.push(pjs_bold);
            disp_chain.push("inter_extrabold".to_owned());
            disp_chain.push("inter_regular".to_owned());
            add_m3e_fam("m3e_display", disp_chain);
        }
        M3eFontPairing::Mono => {
            let mut body_chain = Vec::new();
            opt_push(&mut body_chain, cascadia_mono.clone());
            body_chain.push("bong_mono".to_owned());
            body_chain.push("inter_regular".to_owned());
            add_m3e_fam("m3e_body", body_chain);

            let mut med_chain = Vec::new();
            opt_push(&mut med_chain, cascadia_mono.clone());
            med_chain.push("bong_mono".to_owned());
            med_chain.push("inter_medium".to_owned());
            med_chain.push("inter_regular".to_owned());
            add_m3e_fam("m3e_medium", med_chain);

            let mut sb_chain = Vec::new();
            opt_push(&mut sb_chain, c_bold.clone());
            opt_push(&mut sb_chain, cascadia_mono.clone());
            sb_chain.push("bong_mono".to_owned());
            sb_chain.push("inter_semibold".to_owned());
            sb_chain.push("inter_regular".to_owned());
            add_m3e_fam("m3e_semibold", sb_chain);

            let mut disp_chain = Vec::new();
            opt_push(&mut disp_chain, c_bold);
            opt_push(&mut disp_chain, cascadia_mono);
            disp_chain.push("bong_mono".to_owned());
            disp_chain.push("inter_extrabold".to_owned());
            disp_chain.push("inter_regular".to_owned());
            add_m3e_fam("m3e_display", disp_chain);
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
}
