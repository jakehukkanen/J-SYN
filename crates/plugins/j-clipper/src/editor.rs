//! Standalone `J-Clipper` Vizia editor built directly on `jishyn-ui` shared FX Unit views.

use std::sync::Arc;

use jishyn_dsp::mod_matrix::{FxScopeRing, FX_SCOPE_LEN};
use jishyn_dsp::FxType;
use jishyn_ui::fx_units::{
    build_clipper_fx_unit_body, build_standalone_fx_shell, create_standalone_fx_editor,
    standalone_default_state, ClipperUnitParams, StandaloneFxHeaderSpec, StandaloneFxUiData,
};
use jishyn_ui::scopes::FxSlotScopeSnapshot;
use jishyn_ui::theme::ThemePalette;
use jishyn_ui::tokens;
use nih_plug::prelude::{BoolParam, Editor, FloatParam, GuiContext};
use nih_plug_vizia::vizia::prelude::*;
use nih_plug_vizia::ViziaState;

use crate::JClipperParams;

const HEADER_SPEC: StandaloneFxHeaderSpec = StandaloneFxHeaderSpec {
    header_title: "J-CLIPPER",
    card_title: "CLIPPER",
    fx_type: FxType::JSatClipper,
};

pub fn clipper_window_size() -> (u32, u32) {
    tokens::standalone_fx_window_size(FxType::JSatClipper)
}

pub fn default_state() -> Arc<ViziaState> {
    standalone_default_state(FxType::JSatClipper)
}

#[derive(Clone, Copy)]
struct StandaloneClipperParams;

impl ClipperUnitParams<JClipperParams> for StandaloneClipperParams {
    fn enabled<'a>(&self, p: &'a JClipperParams) -> &'a BoolParam {
        &p.enabled
    }
    fn pcm<'a>(&self, p: &'a JClipperParams) -> &'a BoolParam {
        &p.pcm
    }
    fn dc_block<'a>(&self, p: &'a JClipperParams) -> &'a BoolParam {
        &p.dc_block
    }
    fn param<'a>(&self, p: &'a JClipperParams, idx: usize) -> &'a FloatParam {
        match idx {
            0 => &p.drive,
            1 => &p.ceil,
            2 => &p.knee,
            _ => &p.mix,
        }
    }
}

pub fn build_clipper_ui(
    cx: &mut Context,
    params: Arc<JClipperParams>,
    gui_context: Arc<dyn GuiContext>,
    scope_ring: Arc<FxScopeRing>,
    initial_theme: ThemePalette,
    initial_scale_pct: u32,
    persist_settings: bool,
) {
    let p_body = params.clone();
    build_standalone_fx_shell(
        cx,
        HEADER_SPEC,
        params,
        |p| &p.enabled,
        Some(|p| &p.stack),
        initial_theme,
        initial_scale_pct,
        persist_settings,
        move |cx| {
            let p_scope = p_body.clone();
            let ring = scope_ring.clone();
            build_clipper_fx_unit_body(
                cx,
                StandaloneFxUiData::<JClipperParams>::params,
                p_body.clone(),
                gui_context.clone(),
                StandaloneClipperParams,
                None,
                move || {
                    let mut pre = [0.0_f32; FX_SCOPE_LEN];
                    let mut post = [0.0_f32; FX_SCOPE_LEN];
                    let act = ring.read_snapshot(&mut pre, &mut post);
                    FxSlotScopeSnapshot {
                        enabled: p_scope.enabled.value(),
                        fx_type: FxType::JSatClipper,
                        stack: p_scope.stack.value().clamp(1, 4) as u8,
                        eff_p: [
                            p_scope.drive.value(),
                            p_scope.ceil.value(),
                            p_scope.knee.value(),
                            p_scope.mix.value(),
                        ],
                        pre,
                        post,
                        activity: act,
                        ..FxSlotScopeSnapshot::default()
                    }
                },
                tokens::KNOB_FX_UNIT_2X2,
            );
        },
    );
}

pub fn create(
    params: Arc<JClipperParams>,
    editor_state: Arc<ViziaState>,
    scope_ring: Arc<FxScopeRing>,
) -> Option<Box<dyn Editor>> {
    create_standalone_fx_editor(editor_state, move |cx, gui_context, pal, scale_pct| {
        build_clipper_ui(
            cx,
            params.clone(),
            gui_context,
            scope_ring.clone(),
            pal,
            scale_pct,
            true,
        );
    })
}
