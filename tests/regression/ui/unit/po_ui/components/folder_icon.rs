use super::{
    FOLDER_HOME_GRID_SIZE, FOLDER_MINI_SIZE, FOLDER_TILE_SIZE, FolderIcon, FolderStyle, FolderTone,
};
use crate::theme;
use core::prelude::v1::test;

#[test]
fn all_four_folder_variants_resolve_clean_palettes_across_all_skins() {
    for (skin_id, _) in theme::pack_choices() {
        for dark in [false, true] {
            let t = theme::pack_theme(skin_id, dark);
            for tone in [FolderTone::Blue, FolderTone::Gray] {
                for lit in [false, true] {
                    let pal = t.folder_palette(tone, lit);
                    assert!(pal.back.a > 0.99);
                    assert!(pal.front.a > 0.99);
                    assert!(pal.outline.a > 0.99);
                    assert_ne!(
                        pal.back, pal.front,
                        "back and front layers must separate for {tone:?} in {skin_id} (dark={dark})"
                    );
                    if tone == FolderTone::Blue {
                        // Blue folders must stay genuinely sky-blue across every skin
                        // (including monochrome `github` and sepia `newspaper`).
                        assert!(
                            pal.front.b > pal.front.r + 0.15 && pal.back.b > pal.back.r + 0.15,
                            "Blue folder must remain clearly blue in {skin_id} (dark={dark}): back={:?}, front={:?}",
                            pal.back,
                            pal.front
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn skeuomorphic_and_outline_presets_preserve_optical_proportions() {
    let tile = FolderIcon::blue().tile();
    assert_eq!(tile.style, FolderStyle::Skeuomorphic);
    assert_eq!(tile.tone, FolderTone::Blue);
    assert_eq!(tile.size, FOLDER_TILE_SIZE);
    assert!((tile.size.0 / tile.size.1 - (4. / 3.)).abs() < 1e-4);

    let mini = FolderIcon::blue().mini();
    assert_eq!(mini.size, FOLDER_MINI_SIZE);
    assert!((mini.size.0 / mini.size.1 - (4. / 3.)).abs() < 1e-4);

    let home = FolderIcon::gray().home_grid();
    assert_eq!(home.tone, FolderTone::Gray);
    assert_eq!(home.size, FOLDER_HOME_GRID_SIZE);

    let outline_blue = FolderIcon::outline_blue("default");
    assert_eq!(outline_blue.style, FolderStyle::Outline);
    assert_eq!(outline_blue.tone, FolderTone::Blue);

    let outline_gray = FolderIcon::outline_gray("default");
    assert_eq!(outline_gray.style, FolderStyle::Outline);
    assert_eq!(outline_gray.tone, FolderTone::Gray);
}
