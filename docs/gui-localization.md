# GUI Localization Notes

MaperLur's GUI is currently Chinese-first because the first hands-on testing is
for Chinese Windows users.

## Encoding

- Rust source files must stay UTF-8.
- If PowerShell prints Chinese strings as mojibake, verify with `cargo check`
  before assuming the source file is damaged. The console code page can display
  UTF-8 text incorrectly even when Rust compiles it correctly.

## Font Loading

The egui default font does not contain Chinese glyphs. The GUI installs a CJK
font at startup through `crates/maperlur-gui/src/gui_fonts.rs`.

Current Windows fallback order:

1. DengXian: `C:\Windows\Fonts\Deng.ttf`
2. SimHei: `C:\Windows\Fonts\simhei.ttf`
3. FangSong: `C:\Windows\Fonts\simfang.ttf`
4. KaiTi: `C:\Windows\Fonts\simkai.ttf`
5. Microsoft YaHei: `C:\Windows\Fonts\msyh.ttc`
6. SimSun: `C:\Windows\Fonts\simsun.ttc`

Prefer single `.ttf` files before `.ttc` font collections. Some egui/font
stacks are more predictable with a single TrueType face, so this avoids a
class of Chinese glyph fallback failures that look like mojibake in the app.

Keep font loading in `gui_fonts.rs`; do not duplicate font setup in UI views.

## Text Policy

- User-facing controls should be Chinese.
- Diagnostic protocol names, command names, environment variables, and copied
  Windows API terms may stay English when that makes logs easier to search.
- Keep machine-readable labels in `maperlur-core` stable; translate them at the
  GUI edge when needed.
- Put reusable Chinese labels and summaries in
  `crates/maperlur-gui/src/gui_text.rs` instead of scattering helper functions
  through `main.rs`.
- Keep layout-specific one-off labels near the view code until they become
  shared or need runtime language switching.

## Future i18n Shape

If English/Chinese switching is needed later, add a small text catalog module
instead of spreading conditional strings through `main.rs`.
