//! Oscillator strip (`OSC 1` - `OSC 4`) builder in compact 3-column layout.

use std::sync::Arc;

use jishyn_dsp::mod_matrix::ModDestination;
use jishyn_dsp::WavetableBank;
use nih_plug::prelude::{FloatParam, GuiContext};
use nih_plug_vizia::vizia::prelude::*;

use super::controls::{
    build_categorized_enum_dropdown, build_flex_knob_cell_mod_dim, build_inline_pill_cell,
    build_inline_pill_cell_mod, build_pitch_tuning_group, build_ratio_tuning_row,
    build_wavetable_dropdown, step_wavetable, ArrowButton, ArrowDir, EnumDropdownCategory,
};
use super::mod_bar::ModUiState;
use super::scope::WavetableScope;
use super::tokens;
use super::widgets::LedToggleSwitch;
use super::UiData;
use crate::{JishynPluginParams, OscPluginParams, PitchModeParam, WarpModeParam};

fn osc0_enabled(p: &JishynPluginParams) -> bool {
    p.oscs[0].enabled.value()
}
fn osc1_enabled(p: &JishynPluginParams) -> bool {
    p.oscs[1].enabled.value()
}
fn osc2_enabled(p: &JishynPluginParams) -> bool {
    p.oscs[2].enabled.value()
}
fn osc3_enabled(p: &JishynPluginParams) -> bool {
    p.oscs[3].enabled.value()
}

#[inline]
pub(super) fn osc_enabled_fn(osc_idx: usize) -> fn(&JishynPluginParams) -> bool {
    match osc_idx {
        0 => osc0_enabled,
        1 => osc1_enabled,
        2 => osc2_enabled,
        _ => osc3_enabled,
    }
}

const WARP_ITEMS: &[(&str, WarpModeParam)] = &[
    ("Off", WarpModeParam::None),
    ("B-", WarpModeParam::BendMinus),
    ("B+", WarpModeParam::BendPlus),
    ("SP", WarpModeParam::Spectrum),
    ("FM 1", WarpModeParam::Fm1),
    ("FM 2", WarpModeParam::Fm2),
    ("FM 3", WarpModeParam::Fm3),
    ("FM 4", WarpModeParam::Fm4),
    ("RM 1", WarpModeParam::Rm1),
    ("RM 2", WarpModeParam::Rm2),
    ("RM 3", WarpModeParam::Rm3),
    ("RM 4", WarpModeParam::Rm4),
    ("Soft", WarpModeParam::SoftClip),
    ("Hard", WarpModeParam::HardClip),
    ("Tube", WarpModeParam::Tube),
    ("Diode", WarpModeParam::Diode),
    ("L-Fold", WarpModeParam::LinearFold),
    ("S-Fold", WarpModeParam::SineFold),
    ("Crush", WarpModeParam::Bitcrush),
];

const WARP_ROOT_ITEMS: &[(&str, WarpModeParam)] = &[("Off", WarpModeParam::None)];

const WARP_CATEGORIES: &[EnumDropdownCategory<WarpModeParam>] = &[
    EnumDropdownCategory {
        name: "Warp",
        items: &[
            ("Bend-", WarpModeParam::BendMinus),
            ("Bend+", WarpModeParam::BendPlus),
            ("Spectrum", WarpModeParam::Spectrum),
        ],
    },
    EnumDropdownCategory {
        name: "FM",
        items: &[
            ("FM 1", WarpModeParam::Fm1),
            ("FM 2", WarpModeParam::Fm2),
            ("FM 3", WarpModeParam::Fm3),
            ("FM 4", WarpModeParam::Fm4),
        ],
    },
    EnumDropdownCategory {
        name: "RM",
        items: &[
            ("RM 1", WarpModeParam::Rm1),
            ("RM 2", WarpModeParam::Rm2),
            ("RM 3", WarpModeParam::Rm3),
            ("RM 4", WarpModeParam::Rm4),
        ],
    },
    EnumDropdownCategory {
        name: "Shape",
        items: &[
            ("Soft Clip", WarpModeParam::SoftClip),
            ("Hard Clip", WarpModeParam::HardClip),
            ("Tube", WarpModeParam::Tube),
            ("Diode", WarpModeParam::Diode),
            ("Linear Fold", WarpModeParam::LinearFold),
            ("Sine Fold", WarpModeParam::SineFold),
            ("Bitcrush", WarpModeParam::Bitcrush),
        ],
    },
];

pub(super) fn build_osc_panel(
    cx: &mut Context,
    osc_idx: usize,
    bank: Arc<WavetableBank>,
    params: Arc<JishynPluginParams>,
    gui_context: Arc<dyn GuiContext>,
    mod_ui: Arc<ModUiState>,
) {

    let osc_label = match osc_idx {
        0 => "OSC 1",
        1 => "OSC 2",
        2 => "OSC 3",
        _ => "OSC 4",
    };

    #[inline]
    fn get_osc(p: &Arc<JishynPluginParams>, idx: usize) -> &OscPluginParams {
        &p.oscs[idx]
    }

    let osc_check = osc_enabled_fn(osc_idx);
    let p_dim = params.clone();
    let p_dock = params.clone();
    let m_dock = mod_ui.clone();

    VStack::new(cx, move |cx| {
        // Header row: Power + [< Wavetable >] filling the full header bar
        let p_hdr = params.clone();
        let g_hdr = gui_context.clone();
        let b_hdr = bank.clone();
        let m_hdr = mod_ui.clone();
        HStack::new(cx, move |cx| {
            LedToggleSwitch::new(
                cx,
                UiData::params,
                move |p| &get_osc(p, osc_idx).enabled,
                osc_label,
                osc_label,
            )
            .width(Pixels(tokens::OSC_LED_W))
            .height(Pixels(tokens::HEADER_STRIP_H));

            let p_prev = p_hdr.clone();
            let g_prev = g_hdr.clone();
            let m_prev = m_hdr.clone();
            let b_prev = b_hdr.clone();
            ArrowButton::new(
                cx,
                move |_| step_wavetable(&p_prev, &g_prev, &m_prev, &b_prev, osc_idx, -1),
                ArrowDir::Left,
            )
            .class("wt-step-btn")
            .class("wt-step-label")
            .width(Pixels(tokens::STEP_BTN_W))
            .height(Pixels(tokens::HEADER_STRIP_H));

            build_wavetable_dropdown(
                cx,
                osc_idx,
                b_hdr.clone(),
                p_hdr.clone(),
                g_hdr.clone(),
                m_hdr.clone(),
            )
            .width(Stretch(1.0))
            .height(Pixels(tokens::HEADER_STRIP_H));

            let p_next = p_hdr;
            let g_next = g_hdr;
            let m_next = m_hdr;
            let b_next = b_hdr;
            ArrowButton::new(
                cx,
                move |_| step_wavetable(&p_next, &g_next, &m_next, &b_next, osc_idx, 1),
                ArrowDir::Right,
            )
            .class("wt-step-btn")
            .class("wt-step-label")
            .width(Pixels(tokens::STEP_BTN_W))
            .height(Pixels(tokens::HEADER_STRIP_H));
        })
        .col_between(Pixels(tokens::SPACE_XS))
        .width(Stretch(1.0))
        .height(Pixels(tokens::HEADER_STRIP_H));

        // Row 2: [OCT | SEMI | FINE] (or [RATIO | HZ] in Ratio mode) + [RETRIG]
        HStack::new(cx, {
            let p_row2 = params.clone();
            let u_row2 = mod_ui.clone();
            move |cx| {
                let p_mode = p_row2.clone();
                let u_mode = u_row2.clone();
                HStack::new(cx, move |cx| {
                    Binding::new(
                        cx,
                        UiData::mod_ui_rev.map(move |_| {
                            p_mode.oscs[osc_idx].pitch_mode.value() == PitchModeParam::Ratio
                        }),
                        move |cx, is_ratio_lens| {
                            let mod_cell = u_mode.clone();
                            if !is_ratio_lens.get(cx) {
                                build_pitch_tuning_group(
                                    cx,
                                    osc_idx,
                                    UiData::params,
                                    move |p| &get_osc(p, osc_idx).pitch,
                                    ModDestination::osc_pitch(osc_idx),
                                    mod_cell,
                                    0,
                                );
                            } else {
                                build_ratio_tuning_row(
                                    cx,
                                    osc_idx,
                                    UiData::params,
                                    move |p| &get_osc(p, osc_idx).ratio,
                                    move |p| &get_osc(p, osc_idx).hz_offset,
                                    ModDestination::osc_ratio(osc_idx),
                                    ModDestination::osc_hz_offset(osc_idx),
                                    mod_cell,
                                    0,
                                );
                            }
                        },
                    );
                })
                .width(Stretch(3.0))
                .height(Stretch(1.0));

                LedToggleSwitch::new(
                    cx,
                    UiData::params,
                    move |p| &get_osc(p, osc_idx).retrig,
                    "RETRIG",
                    "RETRIG",
                )
                .width(Stretch(1.0))
                .height(Stretch(1.0));
            }
        })
        .col_between(Pixels(tokens::SPACE_XS))
        .width(Stretch(1.0))
        .height(Pixels(tokens::PILL_H));

        // Row 3: [WavetableScope] | [WT POS | WARP1+dd | WARP2+dd | LEVEL]
        HStack::new(cx, move |cx| {
            WavetableScope::new(cx, osc_idx, bank, params.clone(), mod_ui.clone())
                .width(Pixels(tokens::OSC_SCOPE_W))
                .height(Stretch(1.0));

            let p_right = params;
            let ui_right = mod_ui;
            let gui_right = gui_context;
            VStack::new(cx, move |cx| {
                let add_knob = |cx: &mut Context,
                                field: fn(&OscPluginParams) -> &FloatParam,
                                title: &'static str,
                                dest: ModDestination,
                                p_k: Arc<JishynPluginParams>,
                                ui_k: Arc<ModUiState>| {
                    VStack::new(cx, move |cx| {
                        build_flex_knob_cell_mod_dim(
                            cx,
                            UiData::params,
                            move |p| field(&p.oscs[osc_idx]),
                            title,
                            false,
                            tokens::KNOB_OSC,
                            dest,
                            ui_k,
                            0,
                            p_k,
                            osc_check,
                        );
                    })
                    .width(Stretch(1.0))
                    .height(Auto);
                };

                // Row 1: WT POS | WARP1 | WARP2 | LEVEL
                let p_r1 = p_right.clone();
                let u_r1 = ui_right.clone();
                HStack::new(cx, move |cx| {
                    add_knob(
                        cx,
                        |o| &o.wt_pos,
                        "WT POS",
                        ModDestination::osc_wt_pos(osc_idx),
                        p_r1.clone(),
                        u_r1.clone(),
                    );
                    add_knob(
                        cx,
                        |o| &o.warp1_amount,
                        "WARP1",
                        ModDestination::osc_warp(osc_idx),
                        p_r1.clone(),
                        u_r1.clone(),
                    );
                    add_knob(
                        cx,
                        |o| &o.warp2_amount,
                        "WARP2",
                        ModDestination::osc_mod_depth(osc_idx),
                        p_r1.clone(),
                        u_r1.clone(),
                    );
                    add_knob(
                        cx,
                        |o| &o.level,
                        "LEVEL",
                        ModDestination::osc_level(osc_idx),
                        p_r1,
                        u_r1,
                    );
                })
                .col_between(Pixels(tokens::SPACE_XS))
                .width(Stretch(1.0))
                .height(Auto);

                // Row 2: [spacer] | WARP1 dropdown | WARP2 dropdown | [spacer]
                HStack::new(cx, move |cx| {
                    Element::new(cx)
                        .width(Stretch(1.0))
                        .height(Pixels(tokens::PILL_H));

                    build_categorized_enum_dropdown(
                        cx,
                        p_right.clone(),
                        gui_right.clone(),
                        move |p| &get_osc(p, osc_idx).warp1_mode,
                        WARP_ITEMS,
                        WARP_ROOT_ITEMS,
                        WARP_CATEGORIES,
                    )
                    .width(Stretch(1.0))
                    .height(Pixels(tokens::PILL_H));

                    build_categorized_enum_dropdown(
                        cx,
                        p_right,
                        gui_right,
                        move |p| &get_osc(p, osc_idx).warp2_mode,
                        WARP_ITEMS,
                        WARP_ROOT_ITEMS,
                        WARP_CATEGORIES,
                    )
                    .width(Stretch(1.0))
                    .height(Pixels(tokens::PILL_H));

                    Element::new(cx)
                        .width(Stretch(1.0))
                        .height(Pixels(tokens::PILL_H));
                })
                .col_between(Pixels(tokens::SPACE_XS))
                .width(Stretch(1.0))
                .height(Pixels(tokens::PILL_H));
            })
            .row_between(Pixels(tokens::SPACE_XS))
            .child_top(Stretch(1.0))
            .child_bottom(Stretch(1.0))
            .width(Stretch(1.0))
            .height(Stretch(1.0));
        })
        .col_between(Pixels(tokens::SPACE_MD))
        .width(Stretch(1.0))
        .height(Stretch(1.0));

        // Row 4: [PHS] [UNI] [DET] [SPREAD] (wider SPREAD, equal remaining share on PHS/UNI/DET)
        HStack::new(cx, move |cx| {
            build_inline_pill_cell_mod(
                cx,
                UiData::params,
                move |p| &get_osc(p, osc_idx).phase,
                "PHS",
                360,
                0.94,
                ModDestination::osc_phase(osc_idx),
                m_dock.clone(),
                0,
            )
            .class("stk-pill")
            .height(Pixels(tokens::PILL_H));

            build_inline_pill_cell(
                cx,
                UiData::params,
                move |p| &get_osc(p, osc_idx).unison,
                "UNI",
                8,
                0.94,
            )
            .class("stk-pill")
            .height(Pixels(tokens::PILL_H));

            let p_det_dim = p_dock.clone();
            build_inline_pill_cell_mod(
                cx,
                UiData::params,
                move |p| &get_osc(p, osc_idx).detune,
                "DET",
                100,
                0.94,
                ModDestination::osc_detune(osc_idx),
                m_dock.clone(),
                0,
            )
            .class("stk-pill")
            .height(Pixels(tokens::PILL_H))
            .toggle_class(
                "pill-dimmed",
                UiData::mod_ui_rev.map(move |_| p_det_dim.oscs[osc_idx].unison.value() <= 1),
            );

            build_inline_pill_cell_mod(
                cx,
                UiData::params,
                move |p| &get_osc(p, osc_idx).spread,
                "SPREAD",
                100,
                1.18,
                ModDestination::osc_spread(osc_idx),
                m_dock,
                0,
            )
            .class("stk-pill")
            .height(Pixels(tokens::PILL_H))
            .toggle_class(
                "pill-dimmed",
                UiData::mod_ui_rev.map(move |_| p_dock.oscs[osc_idx].unison.value() <= 1),
            );
        })
        .col_between(Pixels(tokens::SPACE_XS))
        .width(Stretch(1.0))
        .height(Pixels(tokens::PILL_H));
    })
    .class("hardware-module")
    .toggle_class(
        "module-disabled",
        UiData::mod_ui_rev.map(move |_| !osc_check(&p_dim)),
    )
    .row_between(Pixels(tokens::SPACE_XS))
    .width(Stretch(1.0))
    .height(Stretch(1.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warp_dropdown_categories_match_warp_items_exactly() {
        use nih_plug::prelude::Enum;

        let mut flat: Vec<WarpModeParam> = WARP_ITEMS.iter().map(|&(_, v)| v).collect();
        let mut categorized: Vec<WarpModeParam> =
            WARP_ROOT_ITEMS.iter().map(|&(_, v)| v).collect();
        for cat in WARP_CATEGORIES {
            categorized.extend(cat.items.iter().map(|&(_, v)| v));
        }
        assert_eq!(flat.len(), WarpModeParam::variants().len());
        assert_eq!(flat.len(), categorized.len());
        flat.sort_by_key(|v| *v as usize);
        categorized.sort_by_key(|v| *v as usize);
        assert_eq!(flat, categorized);
    }
}
