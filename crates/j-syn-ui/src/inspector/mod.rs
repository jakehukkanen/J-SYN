//! Opt-in Tier 1 `pluginchamber` UI Inspector client and Vizia entity-tree walker.
//!
//! Compiled completely out of default/release builds (`#[cfg(feature = "ui-inspector")]`).
//! When `PLUGINCHAMBER_INSPECTOR_SOCK` is set and an editor opens inside an X11 parent window,
//! connects to the host's Unix domain socket, sends `Hello`, and services pull-on-demand
//! `DumpTree` requests on the 60 Hz UI frame sync tick.

use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nih_plug::prelude::{Editor, GuiContext, ParentWindowHandle};

mod transport;
mod tree;

pub use transport::InspectorClient;
pub use tree::{CustomClassifier, CustomNodeInfo, dump_vizia_tree};

/// Wraps a `nih-plug` [`Editor`] to capture the host-provided X11 `parent_window_id`
/// in [`Editor::spawn`] before the Vizia UI tree is built.
struct InspectorEditorWrapper {
    inner: Box<dyn Editor>,
    parent_window_id: Arc<AtomicU32>,
}

impl Editor for InspectorEditorWrapper {
    fn spawn(
        &self,
        parent: ParentWindowHandle,
        context: Arc<dyn GuiContext>,
    ) -> Box<dyn Any + Send> {
        let win_id = match parent {
            ParentWindowHandle::X11Window(id) => id,
            _ => 0,
        };
        self.parent_window_id.store(win_id, Ordering::Release);
        self.inner.spawn(parent, context)
    }

    fn size(&self) -> (u32, u32) {
        self.inner.size()
    }

    fn set_scale_factor(&self, factor: f32) -> bool {
        self.inner.set_scale_factor(factor)
    }

    fn param_value_changed(&self, id: &str, normalized_value: f32) {
        self.inner.param_value_changed(id, normalized_value);
    }

    fn param_modulation_changed(&self, id: &str, modulation_offset: f32) {
        self.inner.param_modulation_changed(id, modulation_offset);
    }

    fn param_values_changed(&self) {
        self.inner.param_values_changed();
    }
}

/// Wraps an optional Vizia editor so its X11 `parent_window_id` is captured into `parent_window_id`.
pub fn wrap_editor(
    editor: Option<Box<dyn Editor>>,
    parent_window_id: Arc<AtomicU32>,
) -> Option<Box<dyn Editor>> {
    editor.map(|inner| {
        Box::new(InspectorEditorWrapper {
            inner,
            parent_window_id,
        }) as Box<dyn Editor>
    })
}
