//! Zero-allocation preset dirty-state tracking via FNV-1a state fingerprinting.
//!
//! Stores the active session baseline hash on [`JSynPluginParams`] so closing and
//! reopening the editor still detects edits made via DAW host UI or automation.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use nih_plug::prelude::{ParamPtr, Params};

use crate::JSynPluginParams;

pub(crate) struct PresetDirtyTracker {
    params: Arc<JSynPluginParams>,
    param_ptrs: Vec<ParamPtr>,
    poll_counter: AtomicU8,
}

impl PresetDirtyTracker {
    pub fn new(params: Arc<JSynPluginParams>) -> Self {
        let param_ptrs = Params::param_map(params.as_ref())
            .into_iter()
            .map(|(_, ptr, _)| ptr)
            .collect();
        Self {
            params,
            param_ptrs,
            poll_counter: AtomicU8::new(0),
        }
    }

    pub fn compute_patch_state_hash(&self) -> u64 {
        const FNV_OFFSET: u64 = 0xcbf29ce484222325;
        const FNV_PRIME: u64 = 0x100000001b3;
        #[inline]
        fn mix_u64(h: &mut u64, v: u64) {
            *h ^= v;
            *h = h.wrapping_mul(FNV_PRIME);
        }
        #[inline]
        fn mix_f32(h: &mut u64, v: f32) {
            let bits = if v == 0.0 { 0 } else { v.to_bits() };
            mix_u64(h, bits as u64);
        }
        #[inline]
        fn mix_str(h: &mut u64, s: &str) {
            mix_u64(h, s.len() as u64);
            for &b in s.as_bytes() {
                mix_u64(h, b as u64);
            }
        }

        let mut h = FNV_OFFSET;
        for &ptr in &self.param_ptrs {
            // SAFETY: `ptr` comes from `self.params.param_map()` on a live `JSynPluginParams`.
            let norm = unsafe { ptr.unmodulated_normalized_value() };
            mix_f32(&mut h, norm);
        }
        let mat = self.params.mod_matrix.snapshot();
        for slot in &mat.slots {
            mix_u64(&mut h, slot.source as u64);
            mix_u64(&mut h, slot.destination.index() as u64);
            mix_f32(&mut h, slot.depth);
            mix_u64(&mut h, slot.bipolar as u64);
            mix_u64(&mut h, slot.enabled as u64);
            mix_u64(&mut h, slot.bypassed as u64);
            mix_u64(&mut h, slot.aux_source as u64);
            mix_f32(&mut h, slot.curve);
        }
        let seqs = self.params.modseq_steps.snapshot();
        for row in &seqs.seqs {
            for step in row {
                mix_f32(&mut h, step.start_level);
                mix_f32(&mut h, step.end_level);
                mix_f32(&mut h, step.tension);
                mix_u64(&mut h, step.shape as u64);
                mix_u64(&mut h, step.span as u64);
            }
        }
        for curve in &seqs.msegs {
            mix_u64(&mut h, curve.num_nodes as u64);
            for node in &curve.nodes[..curve.num_nodes.min(curve.nodes.len())] {
                mix_f32(&mut h, node.time_x);
                mix_f32(&mut h, node.level_y);
                mix_f32(&mut h, node.tension);
            }
        }
        let order = self.params.reconciled_fx_rack_order();
        for lane in &order.lanes {
            for &slot in lane {
                mix_u64(&mut h, slot as u64);
            }
        }
        if let Ok(guard) = self.params.macro_names.lock() {
            for name in guard.iter() {
                mix_str(&mut h, name);
            }
        }
        if let Ok(guard) = self.params.wavetable_paths.lock() {
            for path in guard.iter() {
                mix_str(&mut h, path);
            }
        }
        h
    }

    pub fn capture_baseline(&self) {
        let hash = self.compute_patch_state_hash();
        self.params
            .preset_baseline_hash
            .store(hash, Ordering::Release);
        self.params
            .preset_has_baseline
            .store(true, Ordering::Release);
        self.poll_counter.store(0, Ordering::Relaxed);
        if let Ok(mut guard) = self.params.preset_dirty.lock() {
            *guard = false;
        }
    }

    pub fn clear_baseline(&self) {
        self.params
            .preset_has_baseline
            .store(false, Ordering::Release);
        self.poll_counter.store(0, Ordering::Relaxed);
        if let Ok(mut guard) = self.params.preset_dirty.lock() {
            *guard = false;
        }
    }

    /// Reconciles preset dirty state when an editor window opens:
    /// - If a session baseline already exists on [`JSynPluginParams`], compares the live state
    ///   against it so edits made while the editor was closed mark the preset dirty immediately.
    /// - Otherwise (fresh DAW session load on a clean named preset), captures the initial baseline.
    pub fn sync_on_editor_open(&self) -> (String, bool) {
        let (name, dirty) = crate::presets::read_persisted_preset_state(&self.params);
        if !dirty && name != "INIT" {
            if self.params.preset_has_baseline.load(Ordering::Acquire) {
                let _ = self.check_dirty_now();
            } else {
                self.capture_baseline();
            }
        }
        crate::presets::read_persisted_preset_state(&self.params)
    }

    pub fn check_dirty_now(&self) -> bool {
        if !self.params.preset_has_baseline.load(Ordering::Acquire) {
            return false;
        }
        let is_init = self
            .params
            .current_preset_name
            .lock()
            .map(|g| g.as_str() == "INIT")
            .unwrap_or(true);
        if is_init {
            return false;
        }
        let already_dirty = self.params.preset_dirty.lock().map(|g| *g).unwrap_or(false);
        if already_dirty {
            return false;
        }
        let baseline = self.params.preset_baseline_hash.load(Ordering::Acquire);
        if self.compute_patch_state_hash() != baseline {
            if let Ok(mut guard) = self.params.preset_dirty.lock() {
                *guard = true;
            }
            return true;
        }
        false
    }

    pub fn poll_frame(&self) -> bool {
        if !self.params.preset_has_baseline.load(Ordering::Acquire) {
            return false;
        }
        let tick = self.poll_counter.fetch_add(1, Ordering::Relaxed);
        if !tick.is_multiple_of(6) {
            return false;
        }
        self.check_dirty_now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_dirty_detection_tracks_changes_on_named_preset_only() {
        let params = Arc::new(JSynPluginParams::default());
        let tracker = PresetDirtyTracker::new(params.clone());

        // INIT never becomes dirty.
        crate::presets::set_persisted_preset_state(&params, "INIT", false);
        tracker.capture_baseline();
        {
            let mut guard = params.macro_names.lock().unwrap();
            guard[0] = "CHANGED".to_string();
        }
        assert!(!tracker.check_dirty_now());
        assert_eq!(
            crate::presets::read_persisted_preset_state(&params),
            ("INIT".to_string(), false)
        );

        // Named preset starts clean after baseline capture.
        crate::presets::set_persisted_preset_state(&params, "My Bass", false);
        tracker.capture_baseline();
        assert!(!tracker.check_dirty_now());
        assert_eq!(
            crate::presets::format_preset_display_name("My Bass", false),
            "My Bass"
        );

        // Editing mod matrix marks the named preset dirty once.
        let mut mat = params.mod_matrix.snapshot();
        mat.slots[0].depth = 0.42;
        mat.slots[0].enabled = true;
        params.mod_matrix.store_value(mat);

        assert!(tracker.check_dirty_now());
        assert!(!tracker.check_dirty_now(), "should not re-fire once dirty");
        let (name, dirty) = crate::presets::read_persisted_preset_state(&params);
        assert_eq!(name, "My Bass");
        assert!(dirty);
        assert_eq!(
            crate::presets::format_preset_display_name(&name, dirty),
            "My Bass *"
        );

        // Re-capturing baseline (e.g. Save) or resetting to INIT clears dirty.
        tracker.capture_baseline();
        assert_eq!(
            crate::presets::read_persisted_preset_state(&params),
            ("My Bass".to_string(), false)
        );
        crate::presets::set_persisted_preset_state(&params, "INIT", false);
        tracker.clear_baseline();
        assert_eq!(
            crate::presets::read_persisted_preset_state(&params),
            ("INIT".to_string(), false)
        );
    }

    #[test]
    fn baseline_persists_across_editor_reopen_and_detects_host_edits() {
        let params = Arc::new(JSynPluginParams::default());
        crate::presets::set_persisted_preset_state(&params, "Lead", false);

        // First editor session captures baseline on open.
        {
            let tracker = PresetDirtyTracker::new(params.clone());
            assert_eq!(tracker.sync_on_editor_open(), ("Lead".to_string(), false));
        }

        // Reopening without edits stays clean.
        {
            let tracker = PresetDirtyTracker::new(params.clone());
            assert_eq!(tracker.sync_on_editor_open(), ("Lead".to_string(), false));
        }

        // Host/automation edit while editor is closed.
        {
            let mut guard = params.macro_names.lock().unwrap();
            guard[1] = "AUTOMATED".to_string();
        }

        // Reopening detects the edit against the session baseline on JSynPluginParams.
        {
            let tracker = PresetDirtyTracker::new(params.clone());
            assert_eq!(tracker.sync_on_editor_open(), ("Lead".to_string(), true));
        }
    }

    #[test]
    fn in_place_host_state_restore_invalidates_stale_baseline() {
        use nih_plug::params::persist::PersistentField;

        let params = Arc::new(JSynPluginParams::default());
        crate::presets::set_persisted_preset_state(&params, "Preset A", false);
        let tracker = PresetDirtyTracker::new(params.clone());
        assert_eq!(
            tracker.sync_on_editor_open(),
            ("Preset A".to_string(), false)
        );
        assert!(params.preset_has_baseline.load(Ordering::Acquire));

        // Simulate in-place DAW setState restoring a different clean preset ("Preset B").
        {
            let mut guard = params.macro_names.lock().unwrap();
            guard[0] = "PRESET B MACRO".to_string();
        }
        params.current_preset_name.set("Preset B".to_string());
        params.preset_dirty.set(false);

        assert!(!params.preset_has_baseline.load(Ordering::Acquire));
        assert!(
            !tracker.check_dirty_now(),
            "stale Preset A baseline must not falsely mark Preset B dirty"
        );

        // Reopening captures Preset B's baseline cleanly; subsequent edits mark Preset B dirty.
        let reopened = PresetDirtyTracker::new(params.clone());
        assert_eq!(
            reopened.sync_on_editor_open(),
            ("Preset B".to_string(), false)
        );
        {
            let mut guard = params.macro_names.lock().unwrap();
            guard[0] = "EDITED B".to_string();
        }
        assert!(reopened.check_dirty_now());
        assert_eq!(
            crate::presets::read_persisted_preset_state(&params),
            ("Preset B".to_string(), true)
        );
    }
}
