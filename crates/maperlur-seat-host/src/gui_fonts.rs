use std::{fs, path::Path};

use eframe::egui::{self, FontData, FontFamily};

pub fn install_chinese_fonts(ctx: &egui::Context) {
    let Some((font_name, font_data)) = load_chinese_font() else {
        return;
    };

    let mut fonts = egui::FontDefinitions::default();
    fonts
        .font_data
        .insert(font_name.clone(), FontData::from_owned(font_data).into());

    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, font_name.clone());
    }

    ctx.set_fonts(fonts);
}

fn load_chinese_font() -> Option<(String, Vec<u8>)> {
    chinese_font_candidates().iter().find_map(|(name, path)| {
        fs::read(Path::new(path))
            .ok()
            .map(|data| ((*name).to_string(), data))
    })
}

fn chinese_font_candidates() -> &'static [(&'static str, &'static str)] {
    &[
        ("maperlur-dengxian", "C:\\Windows\\Fonts\\Deng.ttf"),
        ("maperlur-simhei", "C:\\Windows\\Fonts\\simhei.ttf"),
        ("maperlur-simfang", "C:\\Windows\\Fonts\\simfang.ttf"),
        ("maperlur-simkai", "C:\\Windows\\Fonts\\simkai.ttf"),
        ("maperlur-msyh", "C:\\Windows\\Fonts\\msyh.ttc"),
        ("maperlur-simsun", "C:\\Windows\\Fonts\\simsun.ttc"),
    ]
}

#[cfg(test)]
mod tests {
    use super::chinese_font_candidates;

    #[test]
    fn chinese_font_candidates_prefer_single_ttf_font() {
        let candidates = chinese_font_candidates();

        assert_eq!(candidates[0].0, "maperlur-dengxian");
        assert!(
            candidates[0].1.ends_with(".ttf"),
            "prefer a single TrueType font before .ttc font collections"
        );
        assert!(
            candidates
                .iter()
                .any(|(_name, path)| path.ends_with(".ttc"))
        );
    }
}
