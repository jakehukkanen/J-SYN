//! Live single-cycle wavetable preview canvas (`WavetableScope`) plus re-exports
//! of shared scope primitives and `MasterMeter` from `jishyn-ui`.

use std::sync::Arc;

use jishyn_dsp::mod_matrix::ModDestination;
use jishyn_dsp::{EngineMode, WarpMode, WavetableBank};
use nih_plug::prelude::Param;
use nih_plug_vizia::vizia::prelude::*;
use nih_plug_vizia::vizia::vg;
use nih_plug_vizia::widgets::RawParamEvent;

pub(crate) use jishyn_ui::scopes::{
    filter_db_to_raw_y, filter_freq_to_norm, paint_filter_freq_grid, paint_filter_response_curve,
    paint_scope_bg, paint_scope_border, scope_trace_rgb, MasterMeter,
};

use super::mod_bar::ModUiState;
use super::theme;
use super::UiData;
use crate::{JishynPluginParams, OscPluginParams};

/// Live single-cycle wavetable preview canvas per oscillator,
/// applying `Phase` and serial `WARP1 -> WARP2` (including simulated `FM` / `RM` taps).
pub struct WavetableScope {
    osc_idx: usize,
    bank: Arc<WavetableBank>,
    params: Arc<JishynPluginParams>,
    mod_ui: Arc<ModUiState>,
}

#[inline]
fn osc_preview_signature(osc: &OscPluginParams) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut mix = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x100000001b3);
    };
    mix(osc.wt_pos.modulated_normalized_value().to_bits() as u64);
    mix(osc.level.value().to_bits() as u64);
    mix(osc.wt_select.value() as u64);
    mix(osc.phase.value().to_bits() as u64);
    mix(osc.warp1_mode.value() as u64);
    mix(osc.warp1_amount.value().to_bits() as u64);
    mix(osc.warp2_mode.value() as u64);
    mix(osc.warp2_amount.value().to_bits() as u64);
    mix(osc.pitch.value().to_bits() as u64);
    h
}

impl WavetableScope {
    pub fn new(
        cx: &mut Context,
        osc_idx: usize,
        bank: Arc<WavetableBank>,
        params: Arc<JishynPluginParams>,
        mod_ui: Arc<ModUiState>,
    ) -> Handle<'_, Self> {
        Self {
            osc_idx,
            bank,
            params,
            mod_ui,
        }
        .build(cx, move |cx| {
            let scope_lens = UiData::params.map(move |p| {
                let osc = &p.oscs[osc_idx];
                let mod1_sig = WarpMode::from(osc.warp1_mode.value())
                    .mod_source_osc_index()
                    .map(|m_idx| osc_preview_signature(&p.oscs[m_idx]));
                let mod2_sig = WarpMode::from(osc.warp2_mode.value())
                    .mod_source_osc_index()
                    .map(|m_idx| osc_preview_signature(&p.oscs[m_idx]));
                (osc_preview_signature(osc), mod1_sig, mod2_sig)
            });
            Binding::new(cx, scope_lens, |cx, _| {
                cx.needs_redraw();
                Element::new(cx).hoverable(false);
            });
        })
    }

    #[cfg(feature = "ui-inspector")]
    #[inline]
    pub(crate) fn inspector_osc_idx(&self) -> usize {
        self.osc_idx
    }
}

impl View for WavetableScope {
    fn element(&self) -> Option<&'static str> {
        Some("wavetable-scope")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|raw_param_event, _| {
            if let RawParamEvent::ParametersChanged = raw_param_event {
                cx.needs_redraw();
            }
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &mut Canvas) {
        let bounds = cx.bounds();
        if bounds.w <= 4.0 || bounds.h <= 4.0 {
            return;
        }

        let dpx = cx.scale_factor();
        let radius = 4.0 * dpx;
        let osc = &self.params.oscs[self.osc_idx];
        let enabled = self.params.oscs[self.osc_idx].enabled.value();

        let pal = theme::current_palette(cx);
        paint_scope_bg(canvas, bounds, radius, &pal, enabled);

        let mid_y = bounds.y + bounds.h * 0.5;
        let mut zero_line = vg::Path::new();
        zero_line.move_to(bounds.x + 3.0 * dpx, mid_y);
        zero_line.line_to(bounds.x + bounds.w - 3.0 * dpx, mid_y);
        let mut zero_paint = vg::Paint::color(if enabled {
            theme::vg_color(&pal.scope_grid, 180)
        } else {
            theme::vg_color(&pal.scope_grid, 90)
        });
        zero_paint.set_line_width(1.0 * dpx);
        canvas.stroke_path(&zero_line, &zero_paint);

        let choice = osc.wt_select.value();
        let custom_guard;
        let wt: &jishyn_dsp::Wavetable = match choice.factory_preset() {
            Some(preset) => self.bank.factory_table(preset),
            None => {
                custom_guard = self.bank.osc_tables[self.osc_idx].load();
                &custom_guard
            }
        };
        let tel = &self.mod_ui.telemetry;
        let wt_pos = (osc.wt_pos.value()
            + tel.dest_offset(ModDestination::osc_wt_pos(self.osc_idx)))
        .clamp(0.0, 1.0);
        let phase_offset = ((osc.phase.value() / 360.0)
            + tel.dest_offset(ModDestination::osc_phase(self.osc_idx)))
        .rem_euclid(1.0);
        let warp1_mode = WarpMode::from(osc.warp1_mode.value());
        let warp1_amount = (osc.warp1_amount.value()
            + tel.dest_offset(ModDestination::osc_warp(self.osc_idx)))
        .clamp(0.0, 1.0);
        let warp2_mode = WarpMode::from(osc.warp2_mode.value());
        let warp2_amount = (osc.warp2_amount.value()
            + tel.dest_offset(ModDestination::osc_mod_depth(self.osc_idx)))
        .clamp(0.0, 1.0);

        struct SlotModPreview<'a> {
            wt: &'a jishyn_dsp::Wavetable,
            wt_pos: f32,
            phase_off: f32,
            ratio: f32,
            w1_mode: WarpMode,
            w1_amt: f32,
            w2_mode: WarpMode,
            w2_amt: f32,
        }

        impl<'a> SlotModPreview<'a> {
            #[inline]
            fn sample(&self, base_p: f32) -> f32 {
                let mod_p = (base_p * self.ratio + self.phase_off).rem_euclid(1.0);
                let mut sig = jishyn_dsp::sample_with_dual_warp(
                    self.wt,
                    self.wt_pos,
                    mod_p,
                    0.0,
                    self.w1_mode,
                    self.w1_amt,
                    0.0,
                    self.w2_mode,
                    self.w2_amt,
                    0.0,
                    EngineMode::Vintage2007,
                );
                if self.w1_mode.is_shape() {
                    sig = jishyn_dsp::evaluate_osc_shape(self.w1_mode, sig, self.w1_amt);
                }
                if self.w2_mode.is_shape() {
                    sig = jishyn_dsp::evaluate_osc_shape(self.w2_mode, sig, self.w2_amt);
                }
                sig
            }
        }

        let car_semi =
            osc.pitch.value() + tel.dest_offset(ModDestination::osc_pitch(self.osc_idx)) * 96.0;
        let mut mod1_guard = None;
        let mut mod2_guard = None;
        let resolve_slot_mod = |mode: WarpMode, amt: f32| {
            let m_idx = mode.mod_source_osc_index().filter(|_| amt > 1e-4)?;
            let m_osc = &self.params.oscs[m_idx];
            let m_semi =
                m_osc.pitch.value() + tel.dest_offset(ModDestination::osc_pitch(m_idx)) * 96.0;
            let ratio = 2.0_f32.powf((m_semi - car_semi) / 12.0).clamp(0.25, 8.0);
            let m_phase_off = ((m_osc.phase.value() / 360.0)
                + tel.dest_offset(ModDestination::osc_phase(m_idx)))
            .rem_euclid(1.0);
            let m_wt_pos = (m_osc.wt_pos.value()
                + tel.dest_offset(ModDestination::osc_wt_pos(m_idx)))
            .clamp(0.0, 1.0);
            let m_w1_mode = WarpMode::from(m_osc.warp1_mode.value());
            let m_w1_amt = (m_osc.warp1_amount.value()
                + tel.dest_offset(ModDestination::osc_warp(m_idx)))
            .clamp(0.0, 1.0);
            let m_w2_mode = WarpMode::from(m_osc.warp2_mode.value());
            let m_w2_amt = (m_osc.warp2_amount.value()
                + tel.dest_offset(ModDestination::osc_mod_depth(m_idx)))
            .clamp(0.0, 1.0);
            Some((
                m_idx,
                m_wt_pos,
                m_phase_off,
                ratio,
                m_w1_mode,
                m_w1_amt,
                m_w2_mode,
                m_w2_amt,
            ))
        };

        let mod1_preview = resolve_slot_mod(warp1_mode, warp1_amount).map(
            |(m_idx, wt_pos, phase_off, ratio, w1_mode, w1_amt, w2_mode, w2_amt)| {
                let wt: &jishyn_dsp::Wavetable =
                    match self.params.oscs[m_idx].wt_select.value().factory_preset() {
                        Some(preset) => self.bank.factory_table(preset),
                        None => mod1_guard.insert(self.bank.osc_tables[m_idx].load()),
                    };
                SlotModPreview {
                    wt,
                    wt_pos,
                    phase_off,
                    ratio,
                    w1_mode,
                    w1_amt,
                    w2_mode,
                    w2_amt,
                }
            },
        );
        let mod2_preview = resolve_slot_mod(warp2_mode, warp2_amount).map(
            |(m_idx, wt_pos, phase_off, ratio, w1_mode, w1_amt, w2_mode, w2_amt)| {
                let wt: &jishyn_dsp::Wavetable =
                    match self.params.oscs[m_idx].wt_select.value().factory_preset() {
                        Some(preset) => self.bank.factory_table(preset),
                        None => mod2_guard.insert(self.bank.osc_tables[m_idx].load()),
                    };
                SlotModPreview {
                    wt,
                    wt_pos,
                    phase_off,
                    ratio,
                    w1_mode,
                    w1_amt,
                    w2_mode,
                    w2_amt,
                }
            },
        );

        const PREVIEW_PTS: usize = 128;
        let mut pts = [0.0_f32; PREVIEW_PTS];
        for (i, pt) in pts.iter_mut().enumerate() {
            let base_p = i as f32 / (PREVIEW_PTS - 1) as f32;
            let car_p = (base_p + phase_offset).rem_euclid(1.0);
            let mod1_sig = mod1_preview.as_ref().map_or(0.0, |m| m.sample(base_p));
            let mod2_sig = mod2_preview.as_ref().map_or(0.0, |m| m.sample(base_p));
            let fm1 = if warp1_mode.is_fm() {
                mod1_sig * warp1_amount
            } else {
                0.0
            };
            let fm2 = if warp2_mode.is_fm() {
                mod2_sig * warp2_amount
            } else {
                0.0
            };
            let mut sig = jishyn_dsp::sample_with_dual_warp(
                wt,
                wt_pos,
                car_p,
                0.0,
                warp1_mode,
                warp1_amount,
                fm1,
                warp2_mode,
                warp2_amount,
                fm2,
                EngineMode::Vintage2007,
            );
            for (mode, amt, mod_sig) in [
                (warp1_mode, warp1_amount, mod1_sig),
                (warp2_mode, warp2_amount, mod2_sig),
            ] {
                if mode.is_rm() {
                    sig *= (1.0 - amt) + amt * mod_sig;
                } else if mode.is_shape() {
                    sig = jishyn_dsp::evaluate_osc_shape(mode, sig, amt);
                }
            }
            *pt = sig;
        }

        let pad_x = 4.0 * dpx;
        let pad_y = 4.0 * dpx;
        let inner_w = (bounds.w - 2.0 * pad_x).max(1.0);
        let half_h = ((bounds.h - 2.0 * pad_y) * 0.45).max(1.0);

        let mut wave = vg::Path::new();
        for (i, &s) in pts.iter().enumerate() {
            let x = bounds.x + pad_x + (i as f32 / (PREVIEW_PTS - 1) as f32) * inner_w;
            let y = mid_y - s.clamp(-1.05, 1.05) * half_h;
            if i == 0 {
                wave.move_to(x, y);
            } else {
                wave.line_to(x, y);
            }
        }

        let mut wave_paint = vg::Paint::color(if enabled {
            theme::vg_color(&pal.scope_trace, 240)
        } else {
            theme::vg_color(&pal.text_dim, 95)
        });
        wave_paint.set_line_width(1.6 * dpx);
        canvas.stroke_path(&wave, &wave_paint);

        paint_scope_border(canvas, bounds, dpx, radius, &pal, enabled);
    }
}
