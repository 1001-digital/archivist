use rune::{Color, oklch, oklch_mapped};
use rune_kit_core::{Kit, KitEnv, PaletteFocus, PaletteSeed, StateColors};

// Tailwind CSS v4, https://tailwindcss.com/docs/colors. Preserve the published
// OKLCH lightness and let Rune gamut-map chromatic colors for the sRGB window.
pub(super) fn kit(env: &KitEnv) -> Kit {
    let neutral = |l| oklch(l, 0., 0.);
    let n50 = neutral(0.985);
    let n100 = neutral(0.970);
    let n200 = neutral(0.922);
    let n300 = neutral(0.870);
    let n400 = neutral(0.708);
    let n500 = neutral(0.556);
    let n600 = neutral(0.439);
    let n700 = neutral(0.371);
    let n800 = neutral(0.269);
    let n900 = neutral(0.205);
    let n950 = neutral(0.145);
    let pair = |light, dark| if env.dark { dark } else { light };
    // Step farther from the background for increased contrast.
    let [blue, emerald, amber, red] = match (env.dark, env.increased_contrast) {
        (false, false) => [
            oklch_mapped(0.488, 0.243, 264.376), // Blue 700
            oklch_mapped(0.508, 0.118, 165.612), // Emerald 700
            oklch_mapped(0.473, 0.137, 46.201),  // Amber 800
            oklch_mapped(0.505, 0.213, 27.518),  // Red 700
        ],
        (true, false) => [
            oklch_mapped(0.707, 0.165, 254.624), // Blue 400
            oklch_mapped(0.765, 0.177, 163.223), // Emerald 400
            oklch_mapped(0.828, 0.189, 84.429),  // Amber 400
            oklch_mapped(0.704, 0.191, 22.216),  // Red 400
        ],
        (false, true) => [
            oklch_mapped(0.424, 0.199, 265.638), // Blue 800
            oklch_mapped(0.378, 0.077, 168.940), // Emerald 900
            oklch_mapped(0.414, 0.112, 45.904),  // Amber 900
            oklch_mapped(0.444, 0.177, 26.899),  // Red 800
        ],
        (true, true) => [
            oklch_mapped(0.809, 0.105, 251.813), // Blue 300
            oklch_mapped(0.845, 0.143, 164.978), // Emerald 300
            oklch_mapped(0.879, 0.169, 91.605),  // Amber 300
            oklch_mapped(0.808, 0.114, 19.571),  // Red 300
        ],
    };
    let seed = PaletteSeed {
        bg: pair(n50, n900),
        fg: pair(n900, n50),
        accent: blue,
    };
    let mut k = Kit::from_palette_focus(seed, PaletteFocus::Accent);
    let c = &mut k.c;
    c.layer_01 = pair(n100, n800);
    c.layer_02 = pair(n200, n700);
    c.layer_03 = pair(n300, n600);
    c.layer_04 = n500;
    c.surface_weak = c.layer_01;
    c.surface_base = c.layer_01;
    c.surface_raised = pair(Color::WHITE, n800);
    c.surface_raised_base = c.surface_raised;
    c.surface_raised_hover = c.layer_02;
    c.bg_button_neutral = c.surface_raised;
    c.text_muted = pair(n600, n400);
    c.icon_muted = c.text_muted;
    c.text_weak = c.text_muted;
    c.text_faint = pair(n500, n400);
    c.icon_faint = c.text_faint;
    c.border_base = pair(n200, n700);
    c.border_muted = c.border_base;
    c.border_strong = pair(n300, n600);
    c.knob = Color::WHITE;
    c.knob_on = pair(Color::WHITE, n950);

    // Rune's Submit variant shares its surface with submit icon buttons.
    c.bg_icon_button_contrast = blue;
    c.submit_fg = pair(Color::WHITE, n950);
    c.submit_icon = c.submit_fg;
    c.submit_highlight = Color::TRANSPARENT;
    c.submit_hover = pair(Color::BLACK, Color::WHITE).alpha(0.10);
    c.contrast_pressed = pair(Color::BLACK, Color::WHITE).alpha(0.18);

    let state = |fg: Color| StateColors {
        fg,
        icon: fg,
        bg: c.page.mix(fg, 0.10),
        border: c.page.mix(fg, 0.35),
    };
    c.info = state(blue);
    c.success = state(emerald);
    c.warning = state(amber);
    c.danger = state(red);
    k
}
