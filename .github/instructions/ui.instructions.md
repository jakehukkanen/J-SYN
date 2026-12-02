---
applyTo: "crates/jishyn/src/editor/**,crates/jishyn-ui/**,crates/plugins/**"
---

# Vizia UI & FX Unit Review Checklist

1. **Zero `cx.add_timer(...)` Rule:** Never call `cx.add_timer(...)` in `crates/jishyn/src/editor/` or `crates/jishyn-ui/` (`vizia_baseview` never calls `cx.process_timers()`, so timers silently never tick in DAWs) — extend `mount_ui_frame_sync` (`FrameSyncView` + `FrameSyncToken` `Binding`) in `mod_bar.rs`.
2. **Drag Safety:** Never emit `UiEvent::ModUiChanged` / `UiKitEvent::ModUiChanged` during continuous pointer drags inside a `mod_ui_rev` `Binding`; use `ModValChanged` so `cx.capture()` widgets survive drags.
3. **ScrollView & Overlay Rules:**
   - Never use `.z_index(...)` inside a `ScrollView` or anywhere under `crates/jishyn/src/editor/fx_rack/` (place top-level `SelfDirected` overlays at `crates/jishyn/src/editor/` root).
   - Never apply `.hoverable(false)` to a container holding interactive overlay buttons/dropdowns.
   - Set `.min_height(Percentage(100.0))` on `ScrollView` inner content stacks when a trailing `Stretch(1.0)` drop/insert zone must span remaining viewport height.
   - Compute floating menu/popover clamping heights deterministically from shared layout constants + safety cushion (never stale magic numbers) and cover with a bounds unit test.
   - Follow `docs/FX_UNIT_SPEC.md` for constant-height tabbed FX Units (`FX_UNIT_W = 200 px`) and equidistant `2x2` / `3-over-2` knob grids using `jishyn_ui::tokens::*`.
4. **Vector Buttons, `femtovg` Text & CSS Hygiene:**
   - Use `ArrowButton`, `CrossButton`, `CollapseButton`, or `VectorArrow::caret` instead of Unicode arrows or child views inside `vizia::Button`.
   - Always bind a `FontId` via `jishyn_ui::shell::ensure_canvas_bold_font` before calling `canvas.fill_text(...)` (otherwise `femtovg` silently returns `NoFontFound`).
   - Pair any CSS `opacity < 1.0` modifier class with an explicit `opacity: 1;` base rule and/or reactive `.opacity(...)` in Rust to avoid Vizia's sticky opacity bug.
   - Give bold uppercase single-line headers `>= 18 px` height (or `Auto`) so Plus Jakarta Sans Bold ascenders never clip against `bounds.y`.
   - Avoid unsupported Vizia CSS selectors (especially `:focus-within`).
5. **Theme Compliance:** All `femtovg` colors in `draw()` must flow through `theme::current_palette(cx)` (no unmapped hex or hardcoded RGB palette literals outside `theme.rs`).
6. **Naming:** Always use `FX Unit` (`fx_unit` / `FX_UNIT_*`), never `snapin`, and avoid third-party synth/plugin brand names in comments or docs.
