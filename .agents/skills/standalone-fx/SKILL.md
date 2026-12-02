---
name: standalone-fx
description: >-
  Extract or redesign a JISHYN FX effect as a standalone VST3/CLAP plugin in
  crates/plugins/ with a shared variable-height FX Unit view in crates/jishyn-ui/.
  Use when spinning out a new standalone FX plugin or iterating on an FX Unit's UX.
---

# Standalone FX Plugin & Shared FX Unit Workflow

1. **Branch & Read Reference:**
   - Create `feat/standalone-<fx>` off `main`.
   - Read `AGENTS.md`, `docs/FX_UNIT_SPEC.md`, `crates/jishyn-ui/src/tokens.rs`, and reference plugins (`crates/plugins/j-flanger/`, `crates/plugins/j-mbdist/`).
2. **Build Shared FX Unit UI (`crates/jishyn-ui/src/fx_units/`):**
   - Implement the reusable variable-height FX Unit view (`FX_UNIT_W = 200 px` card width; `224 px` standalone window via `standalone_shell.rs`) using `KNOB_FX_UNIT_2X2 = 46 px` equidistant `2×2` knob grids (`docs/FX_UNIT_SPEC.md` §4).
   - Place any shared `nih_plug::Enum` parameter types and dropdown item tables in `crates/jishyn-ui/src/fx_units/params.rs` (re-exported in `jishyn/src/params/` to preserve preset compatibility).
   - Never call slot cards `snapin`; always use `fx_unit` / `FX Unit`. Never use `.z_index(...)` inside a `ScrollView`.
3. **Wire Standalone Plugin (`crates/plugins/j-<fx>/`):**
   - Expose DSP structs/methods from `jishyn-dsp`, wrap `build_standalone_fx_shell` + the shared `jishyn-ui` FX Unit view, and register the crate in root `Cargo.toml`.
4. **Visual & Build Verification Gate:**
   - **On Linux/NixOS (standard):** Build/test inside the Ubuntu 22.04 Podman container (`./scripts/dev-container.sh check` and `./scripts/dev-container.sh bundle --all`) and capture/inspect GUI screenshots via `pluginchamber` in Podman (`./scripts/dev-container.sh chamber-run` or `chamber-mcp` loading `/jishyn-target/bundled/j-<fx>.clap` and `jishyn.clap`).
   - **On macOS:** Render PNG previews via the CGL headless preview harness (`preview_j_<fx>` / `preview_jishyn`) for every tab, and run `cargo test --offline --workspace` and `cargo xtask bundle-all --release --offline` with zero project compiler warnings.
5. **Ship:**
   - Update `docs/USER_GUIDE.md` if controls/UX changed, commit, push `feat/standalone-<fx>`, and open a PR targeting `main`.
