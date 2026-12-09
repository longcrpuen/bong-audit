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

static INTER_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
static INTER_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/Inter-Medium.ttf");
static INTER_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
static INTER_BOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-Bold.ttf");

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

/// Builds 4-weight Vietnamese-safe `FontDefinitions` (`Proportional` 400, `"medium"` 500,
/// `"semibold"` 600, `"bold"` 700, `"display"` 700 + `Monospace`) with `bong_regular` fallback chains.
pub fn build_font_definitions(family: UiFontFamily) -> FontDefinitions {
    let (r, m, s, b) = match family {
        UiFontFamily::Inter => (INTER_REGULAR, INTER_MEDIUM, INTER_SEMIBOLD, INTER_BOLD),
        UiFontFamily::PlusJakartaSans => (PJS_REGULAR, PJS_MEDIUM, PJS_SEMIBOLD, PJS_BOLD),
    };

    let mut fonts = FontDefinitions::empty();
    let regular_key = "bong_regular".to_owned();
    let medium_key = "bong_medium".to_owned();
    let semibold_key = "bong_semibold".to_owned();
    let bold_key = "bong_bold".to_owned();
    let mono_key = "bong_mono".to_owned();

    fonts
        .font_data
        .insert(regular_key.clone(), Arc::new(FontData::from_static(r)));
    fonts
        .font_data
        .insert(medium_key.clone(), Arc::new(FontData::from_static(m)));
    fonts
        .font_data
        .insert(semibold_key.clone(), Arc::new(FontData::from_static(s)));
    fonts
        .font_data
        .insert(bold_key.clone(), Arc::new(FontData::from_static(b)));
    fonts.font_data.insert(
        mono_key.clone(),
        Arc::new(FontData::from_static(JETBRAINS_MONO)),
    );

    fonts
        .families
        .insert(FontFamily::Proportional, vec![regular_key.clone()]);
    fonts
        .families
        .insert(FontFamily::Name("medium".into()), vec![medium_key, regular_key.clone()]);
    fonts.families.insert(
        FontFamily::Name("semibold".into()),
        vec![semibold_key, regular_key.clone()],
    );
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), vec![bold_key.clone(), regular_key.clone()]);
    fonts
        .families
        .insert(FontFamily::Name("display".into()), vec![bold_key, regular_key.clone()]);
    fonts
        .families
        .insert(FontFamily::Monospace, vec![mono_key, regular_key]);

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
    tracing::info!("Installed 4-weight Vietnamese font family: {}", family.display_name());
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
            for fam in ["medium", "semibold", "bold", "display"] {
                let list = defs
                    .families
                    .get(&FontFamily::Name(fam.into()))
                    .expect("weight family present");
                assert_eq!(list.len(), 2, "{fam} must include weight + regular fallback");
                assert_eq!(list[1], "bong_regular");
            }
            assert_eq!(defs.families[&FontFamily::Name("display".into())][0], "bong_bold");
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
}
