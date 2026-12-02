use gpui_kit::{
    App, Window,
    component::{Theme, ThemeMode},
};

use crate::preferences::Appearance;

pub fn apply(preference: Appearance, window: &mut Window, cx: &mut App) {
    let mode = match preference {
        Appearance::System => ThemeMode::from(window.appearance()),
        Appearance::Light => ThemeMode::Light,
        Appearance::Dark => ThemeMode::Dark,
    };
    // The kit's default themes are neutral. Keep selection neutral too, while
    // preserving semantic error and warning colors for accessibility.
    Theme::change(mode, Some(window), cx);
    Theme::update(cx, |theme| {
        theme.selection = gpui_kit::rgb(if mode.is_dark() { 0x515151 } else { 0xd0d0d0 }).into();
    });
}
