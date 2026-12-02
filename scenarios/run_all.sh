#!/usr/bin/env bash
# Runs all JISHYN pluginchamber scenarios against BOTH .clap and .vst3 builds
# using an isolated temporary HOME so user configs under ~/.config/jishyn/ are untouched.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PLUGINCHAMBER_BIN="${PLUGINCHAMBER_BIN:-pluginchamber}"

SCENARIOS=(
    "scenarios/daw_automation_dimming.toml"
    "scenarios/mpe_pitch_bend_scope.toml"
    "scenarios/modseq_drag_to_knob.toml"
    "scenarios/ui_lint_scale.toml"
    "scenarios/pr43_custom_wavetable_sync.toml"
    "scenarios/pr43_standalone_scale_sync.toml"
    "scenarios/preset_name_dirty.toml"
    "scenarios/preset_rapid_switch_robustness.toml"
    "scenarios/snapping_basic_shapes.toml"
)

TMP_ROOT="$(mktemp -d)"
trap 'rm -rf "${TMP_ROOT}"' EXIT

TMP_HOME="${TMP_ROOT}/home"
WT_DIR="${TMP_ROOT}/wavetables"
PRESETS_DIR="${TMP_ROOT}/presets"
mkdir -p "${TMP_HOME}/.config/jishyn" "${WT_DIR}" "${PRESETS_DIR}"

cat > "${PRESETS_DIR}/Test Preset.json" <<'JSON'
{
  "version": 2,
  "name": "Test Preset"
}
JSON

cat > "${PRESETS_DIR}/Heavy Rack Preset.json" <<JSON
{
  "version": 2,
  "name": "Heavy Rack Preset",
  "enum_names": {
    "wt_select_1": "Custom .WAV",
    "fx_type_1": "OTT",
    "fx_type_2": "Reverb",
    "bus_b_fx_type_1": "Distortion",
    "bus_c_fx_type_1": "Limiter"
  },
  "plain_params": {
    "fx_stack_1": 2.0,
    "fx_stack_2": 2.0,
    "fx_p4_2": 0.35
  },
  "wavetable_paths": ["${WT_DIR}/test_fixture.wav", "", "", ""]
}
JSON

printf '{ corrupt json fixture' > "${PRESETS_DIR}/Corrupt Preset.json"

# Generate a deterministic 2048-sample single-cycle sawtooth WAV fixture (no binary committed to git).
python3 - "${WT_DIR}/test_fixture.wav" <<'PY'
import struct, sys, wave
n = 2048
samples = [int(((2.0 * i / n) - 1.0) * 30000.0) for i in range(n)]
with wave.open(sys.argv[1], "wb") as wf:
    wf.setnchannels(1)
    wf.setsampwidth(2)
    wf.setframerate(44100)
    wf.writeframes(struct.pack(f"<{n}h", *samples))
PY

cat > "${TMP_HOME}/.config/jishyn/config.json" <<JSON
{
  "presets_dir": "${PRESETS_DIR}",
  "wavetables_dir": "${WT_DIR}",
  "theme": "Studio Amber",
  "ui_scale": 100,
  "gear_radius": 0.32
}
JSON

cat > "${TMP_HOME}/.config/jishyn/standalone-fx.json" <<'JSON'
{
  "theme": "Studio Amber",
  "ui_scale": 150
}
JSON

cd "${REPO_ROOT}"

for fmt in clap vst3; do
    fmt_upper="$(printf '%s' "${fmt}" | tr '[:lower:]' '[:upper:]')"
    echo "=== Running JISHYN pluginchamber scenarios (${fmt_upper}) ==="
    for scen in "${SCENARIOS[@]}"; do
        if [[ "${fmt}" == "clap" ]]; then
            target_scen="${scen}"
        else
            target_scen="${TMP_ROOT}/$(basename "${scen}" .toml)_vst3.toml"
            sed -e 's/jishyn\.clap/jishyn.vst3/g' -e 's/j-ott\.clap/j-ott.vst3/g' "${scen}" > "${target_scen}"
        fi
        echo "--> [${fmt}] ${scen}"
        HOME="${TMP_HOME}" "${PLUGINCHAMBER_BIN}" run "${target_scen}"
    done
done

echo "All JISHYN CLAP and VST3 scenarios passed!"
