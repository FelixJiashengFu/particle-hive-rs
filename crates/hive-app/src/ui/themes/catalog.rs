use crate::ui::i18n::Msg;
use hive_gpu::BackdropPattern;

use super::{accent, glow, pattern, t, Accent, ThemeGroup, ThemePreset};

use BackdropPattern as P;
use ThemeGroup as G;

/// The built-in themes, in picker order. The first is the default.
pub const THEMES: &[ThemePreset] = &[
    // Studio: made for particles on a dark stage.
    accent(
        glow(
            t(
                "studio_navy",
                Msg::ThemeStudioNavyName,
                Msg::ThemeStudioNavyDesc,
                G::Studio,
                true,
                [0x131B2B, 0x0D1320, 0x080B10],
            ),
            0x296B9E,
            0.22,
        ),
        Accent::Blue,
    ),
    t(
        "graphite",
        Msg::ThemeGraphiteName,
        Msg::ThemeGraphiteDesc,
        G::Studio,
        true,
        [0x222327, 0x18191C, 0x0F1012],
    ),
    accent(
        glow(
            t(
                "abyss",
                Msg::ThemeAbyssName,
                Msg::ThemeAbyssDesc,
                G::Studio,
                true,
                [0x0B2C3A, 0x06192A, 0x020A10],
            ),
            0x1E8FA0,
            0.25,
        ),
        Accent::Jade,
    ),
    accent(
        pattern(
            glow(
                t(
                    "nebula",
                    Msg::ThemeNebulaName,
                    Msg::ThemeNebulaDesc,
                    G::Studio,
                    true,
                    [0x26133D, 0x140A24, 0x07040F],
                ),
                0x9A3FA8,
                0.25,
            ),
            P::StarrySky,
            0xE8DDFF,
            0.75,
        ),
        Accent::Violet,
    ),
    accent(
        pattern(
            t(
                "blueprint",
                Msg::ThemeBlueprintName,
                Msg::ThemeBlueprintDesc,
                G::Studio,
                true,
                [0x14507F, 0x0E3A66, 0x0A2A4D],
            ),
            P::Grid,
            0x8DBDE6,
            0.32,
        ),
        Accent::Amber,
    ),
    t(
        "lab_white",
        Msg::ThemeLabWhiteName,
        Msg::ThemeLabWhiteDesc,
        G::Studio,
        false,
        [0xF7F9FC, 0xEEF2F7, 0xE2E8EF],
    ),
    // Yejian PDF: solid.
    accent(
        t(
            "rice_paper",
            Msg::ThemeRicePaperName,
            Msg::ThemeRicePaperDesc,
            G::Solid,
            false,
            [0xF3EFE6, 0xF3EFE6, 0xF3EFE6],
        ),
        Accent::Vermilion,
    ),
    t(
        "snow_white",
        Msg::ThemeSnowWhiteName,
        Msg::ThemeSnowWhiteDesc,
        G::Solid,
        false,
        [0xF6F7F9, 0xF6F7F9, 0xF6F7F9],
    ),
    accent(
        t(
            "cyan_mist",
            Msg::ThemeCyanMistName,
            Msg::ThemeCyanMistDesc,
            G::Solid,
            false,
            [0xE5ECEA, 0xE5ECEA, 0xE5ECEA],
        ),
        Accent::Jade,
    ),
    accent(
        t(
            "sand_beige",
            Msg::ThemeSandBeigeName,
            Msg::ThemeSandBeigeDesc,
            G::Solid,
            false,
            [0xEAE1D0, 0xEAE1D0, 0xEAE1D0],
        ),
        Accent::Amber,
    ),
    accent(
        t(
            "ink_night",
            Msg::ThemeInkNightName,
            Msg::ThemeInkNightDesc,
            G::Solid,
            true,
            [0x12151B, 0x12151B, 0x12151B],
        ),
        Accent::Vermilion,
    ),
    t(
        "pine_soot",
        Msg::ThemePineSootName,
        Msg::ThemePineSootDesc,
        G::Solid,
        true,
        [0x1E2126, 0x1E2126, 0x1E2126],
    ),
    // Yejian PDF: gradient.
    accent(
        t(
            "dawn",
            Msg::ThemeDawnName,
            Msg::ThemeDawnDesc,
            G::Gradient,
            false,
            [0xFBF7F0, 0xF5E4D3, 0xE7D8DE],
        ),
        Accent::Rose,
    ),
    accent(
        t(
            "dusk_cloud",
            Msg::ThemeDuskCloudName,
            Msg::ThemeDuskCloudDesc,
            G::Gradient,
            true,
            [0x1A1D2C, 0x2E2A42, 0x473644],
        ),
        Accent::Violet,
    ),
    accent(
        t(
            "distant_mountain",
            Msg::ThemeDistantMountainName,
            Msg::ThemeDistantMountainDesc,
            G::Gradient,
            false,
            [0xEEF3F1, 0xD3DFDC, 0xB4C6C5],
        ),
        Accent::Jade,
    ),
    t(
        "sea_salt",
        Msg::ThemeSeaSaltName,
        Msg::ThemeSeaSaltDesc,
        G::Gradient,
        false,
        [0xF4FAFC, 0xDDECF2, 0xC9E0EA],
    ),
    glow(
        t(
            "night_voyage",
            Msg::ThemeNightVoyageName,
            Msg::ThemeNightVoyageDesc,
            G::Gradient,
            true,
            [0x08101C, 0x102238, 0x17304A],
        ),
        0x2F6FA8,
        0.16,
    ),
    accent(
        glow(
            t(
                "aurora",
                Msg::ThemeAuroraName,
                Msg::ThemeAuroraDesc,
                G::Gradient,
                true,
                [0x0A121D, 0x12313A, 0x1B243A],
            ),
            0x3FBF9F,
            0.2,
        ),
        Accent::Jade,
    ),
    // Yejian PDF: texture.
    accent(
        pattern(
            t(
                "linen",
                Msg::ThemeLinenName,
                Msg::ThemeLinenDesc,
                G::Texture,
                false,
                [0xEAE4D7, 0xE6DFD0, 0xDDD5C4],
            ),
            P::Linen,
            0xD3C9B5,
            0.55,
        ),
        Accent::Amber,
    ),
    pattern(
        t(
            "paper_grain",
            Msg::ThemePaperGrainName,
            Msg::ThemePaperGrainDesc,
            G::Texture,
            false,
            [0xEFE9DC, 0xEBE4D5, 0xE3DBC9],
        ),
        P::PaperGrain,
        0xDCD2BE,
        0.6,
    ),
    pattern(
        t(
            "marble",
            Msg::ThemeMarbleName,
            Msg::ThemeMarbleDesc,
            G::Texture,
            false,
            [0xE8EAEC, 0xDEE1E5, 0xCFD4D9],
        ),
        P::Marble,
        0xA9B1BA,
        0.4,
    ),
    accent(
        pattern(
            t(
                "wood_desk",
                Msg::ThemeWoodDeskName,
                Msg::ThemeWoodDeskDesc,
                G::Texture,
                true,
                [0x2B211A, 0x33271E, 0x3A2C22],
            ),
            P::WoodDesk,
            0x4E3A2A,
            0.7,
        ),
        Accent::Amber,
    ),
    pattern(
        t(
            "terrazzo",
            Msg::ThemeTerrazzoName,
            Msg::ThemeTerrazzoDesc,
            G::Texture,
            false,
            [0xE7E4DF, 0xDCD8D0, 0xC8C2B8],
        ),
        P::Terrazzo,
        0xA79E90,
        0.7,
    ),
    pattern(
        t(
            "charcoal",
            Msg::ThemeCharcoalName,
            Msg::ThemeCharcoalDesc,
            G::Texture,
            true,
            [0x191A1D, 0x1E2024, 0x24262B],
        ),
        P::Charcoal,
        0x30333A,
        0.8,
    ),
    // Yejian PDF: atmosphere.
    accent(
        pattern(
            t(
                "starry_sky",
                Msg::ThemeStarrySkyName,
                Msg::ThemeStarrySkyDesc,
                G::Atmosphere,
                true,
                [0x0C1220, 0x121C33, 0x1B2947],
            ),
            P::StarrySky,
            0xDDE6FF,
            0.9,
        ),
        Accent::Blue,
    ),
    accent(
        pattern(
            t(
                "candlelight",
                Msg::ThemeCandlelightName,
                Msg::ThemeCandlelightDesc,
                G::Atmosphere,
                true,
                [0x1E1612, 0x2E2118, 0x4A311E],
            ),
            P::Candlelight,
            0x9A6334,
            0.7,
        ),
        Accent::Amber,
    ),
    pattern(
        t(
            "rain_window",
            Msg::ThemeRainWindowName,
            Msg::ThemeRainWindowDesc,
            G::Atmosphere,
            true,
            [0x17212B, 0x1F2E3B, 0x2B3E4F],
        ),
        P::RainWindow,
        0x8FA6BA,
        0.35,
    ),
    accent(
        pattern(
            t(
                "tundra",
                Msg::ThemeTundraName,
                Msg::ThemeTundraDesc,
                G::Atmosphere,
                true,
                [0x182220, 0x20302C, 0x2B3D38],
            ),
            P::Tundra,
            0x5E7A70,
            0.6,
        ),
        Accent::Jade,
    ),
    accent(
        pattern(
            t(
                "sunset",
                Msg::ThemeSunsetName,
                Msg::ThemeSunsetDesc,
                G::Atmosphere,
                true,
                [0x281D27, 0x4B2A33, 0x7A4236],
            ),
            P::Sunset,
            0xE8925A,
            0.7,
        ),
        Accent::Vermilion,
    ),
    pattern(
        t(
            "blank_space",
            Msg::ThemeBlankSpaceName,
            Msg::ThemeBlankSpaceDesc,
            G::Atmosphere,
            false,
            [0xF2F1EE, 0xEEEDE9, 0xE5E3DD],
        ),
        P::BlankSpace,
        0xD6D3CB,
        0.6,
    ),
];

pub fn find_theme(id: &str) -> Option<&'static ThemePreset> {
    THEMES.iter().find(|t| t.id == id)
}
