//! Opt-in Tier 1 `pluginchamber` UI Inspector client and Vizia entity-tree walker.
//!
//! Compiled completely out of default/release builds (`#[cfg(feature = "ui-inspector")]`).
//! When `PLUGINCHAMBER_INSPECTOR_SOCK` is set and an editor opens inside an X11 parent window,
//! connects to the host's Unix domain socket, sends `Hello`, and services pull-on-demand
//! `DumpTree` requests on the 60 Hz UI frame sync tick.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nih_plug::prelude::{Editor, GuiContext, ParamPtr, ParentWindowHandle};
use nih_plug_vizia::vizia::backend::BackendContext;
use nih_plug_vizia::vizia::prelude::*;
use pluginchamber_inspector_protocol::{PROTOCOL_VERSION, Rect, UiNode, UiTreeSnapshot};

use crate::controls::{ArrowButton, CrossButton, ScrollDropdown};
use crate::scopes::{FxSlotVisualizer, MasterMeter, MultibandXoverDragOverlay};
use crate::shell::UiShellState;
use crate::widgets::{
    LedToggleSwitch, ParamStepPill, PitchDragBox, PitchGroupModOverlay, RatioDragBox, RotaryKnob,
};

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

#[cfg(unix)]
mod transport {
    use std::io::{ErrorKind, Read, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
    use std::time::Duration;

    use pluginchamber_inspector_protocol::{
        HostMessage, INSPECTOR_SOCK_ENV, PROTOCOL_VERSION, PluginMessage, UiTreeSnapshot,
        decode_ndjson, encode_ndjson,
    };

    const MAX_LINE_BYTES: usize = 1024 * 1024;

    /// Non-blocking pull-on-demand Unix domain socket client for the Tier 1 UI Inspector.
    pub struct InspectorClient {
        plugin_id: String,
        parent_window_id: Arc<AtomicU32>,
        stream: Option<UnixStream>,
        buf: Vec<u8>,
        connect_attempted: bool,
        pending_requests: Vec<u64>,
        req_tick: AtomicU64,
    }

    impl InspectorClient {
        pub fn new(plugin_id: impl Into<String>, parent_window_id: Arc<AtomicU32>) -> Self {
            Self {
                plugin_id: plugin_id.into(),
                parent_window_id,
                stream: None,
                buf: Vec::with_capacity(512),
                connect_attempted: false,
                pending_requests: Vec::new(),
                req_tick: AtomicU64::new(0),
            }
        }

        #[inline]
        pub fn parent_window_id(&self) -> u32 {
            self.parent_window_id.load(Ordering::Acquire)
        }

        fn attach_stream(&mut self, mut stream: UnixStream, win_id: u32) -> bool {
            let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
            let Ok(hello) = encode_ndjson(&PluginMessage::Hello {
                protocol_version: PROTOCOL_VERSION,
                parent_window_id: win_id,
                plugin_id: self.plugin_id.clone(),
            }) else {
                return false;
            };
            if stream.write_all(hello.as_bytes()).is_err() || stream.flush().is_err() {
                return false;
            }
            if stream.set_nonblocking(true).is_err() {
                return false;
            }
            self.stream = Some(stream);
            true
        }

        fn ensure_connected(&mut self) {
            if self.stream.is_some() || self.connect_attempted {
                return;
            }
            let Ok(sock_path) = std::env::var(INSPECTOR_SOCK_ENV) else {
                self.connect_attempted = true;
                return;
            };
            if sock_path.trim().is_empty() {
                self.connect_attempted = true;
                return;
            }
            let win_id = self.parent_window_id.load(Ordering::Acquire);
            if win_id == 0 {
                // Wait until `InspectorEditorWrapper::spawn` records the X11 parent window ID.
                return;
            }
            self.connect_attempted = true;

            let Ok(stream) = UnixStream::connect(&sock_path) else {
                return;
            };
            let _ = self.attach_stream(stream, win_id);
        }

        #[cfg(test)]
        pub(super) fn attach_test_stream(&mut self, stream: UnixStream) -> bool {
            self.connect_attempted = true;
            let win_id = self.parent_window_id.load(Ordering::Acquire);
            self.attach_stream(stream, win_id)
        }

        /// Polls the socket without blocking; increments and returns the request tick only when
        /// one or more `DumpTree` requests arrive.
        pub fn poll_requests(&mut self) -> u64 {
            self.ensure_connected();
            let Some(stream) = self.stream.as_mut() else {
                return self.req_tick.load(Ordering::Relaxed);
            };

            let mut tmp = [0u8; 1024];
            let mut disconnected = false;
            loop {
                match stream.read(&mut tmp) {
                    Ok(0) => {
                        disconnected = true;
                        break;
                    }
                    Ok(n) => {
                        if self.buf.len().saturating_add(n) > MAX_LINE_BYTES {
                            self.buf.clear();
                            disconnected = true;
                            break;
                        }
                        self.buf.extend_from_slice(&tmp[..n]);
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if disconnected {
                self.stream = None;
            }

            let mut received = 0usize;
            while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = self.buf.drain(..=pos).collect();
                if let Ok(line) = String::from_utf8(line_bytes) {
                    if let Ok(HostMessage::DumpTree { request_id }) = decode_ndjson(&line) {
                        self.pending_requests.push(request_id);
                        received += 1;
                    }
                }
            }

            if received > 0 {
                self.req_tick.fetch_add(1, Ordering::Relaxed) + 1
            } else {
                self.req_tick.load(Ordering::Relaxed)
            }
        }

        pub fn take_pending_requests(&mut self) -> Vec<u64> {
            std::mem::take(&mut self.pending_requests)
        }

        pub fn send_snapshot(&mut self, request_id: u64, snapshot: UiTreeSnapshot) {
            let Some(stream) = self.stream.as_mut() else {
                return;
            };
            let Ok(line) = encode_ndjson(&PluginMessage::TreeSnapshot {
                request_id,
                snapshot,
            }) else {
                return;
            };
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            let ok = stream.write_all(line.as_bytes()).is_ok() && stream.flush().is_ok();
            let _ = stream.set_nonblocking(true);
            if !ok {
                self.stream = None;
            }
        }

        pub fn send_error(&mut self, request_id: u64, message: String) {
            let Some(stream) = self.stream.as_mut() else {
                return;
            };
            let Ok(line) = encode_ndjson(&PluginMessage::Error {
                request_id,
                message,
            }) else {
                return;
            };
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
            let ok = stream.write_all(line.as_bytes()).is_ok() && stream.flush().is_ok();
            let _ = stream.set_nonblocking(true);
            if !ok {
                self.stream = None;
            }
        }
    }
}

#[cfg(not(unix))]
mod transport {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use pluginchamber_inspector_protocol::UiTreeSnapshot;

    pub struct InspectorClient {
        parent_window_id: Arc<AtomicU32>,
    }

    impl InspectorClient {
        pub fn new(_plugin_id: impl Into<String>, parent_window_id: Arc<AtomicU32>) -> Self {
            Self { parent_window_id }
        }

        pub fn parent_window_id(&self) -> u32 {
            self.parent_window_id.load(Ordering::Acquire)
        }

        pub fn poll_requests(&mut self) -> u64 {
            0
        }

        pub fn take_pending_requests(&mut self) -> Vec<u64> {
            Vec::new()
        }

        pub fn send_snapshot(&mut self, _request_id: u64, _snapshot: UiTreeSnapshot) {}

        pub fn send_error(&mut self, _request_id: u64, _message: String) {}
    }
}

pub use transport::InspectorClient;

/// Plugin-specific classification override returned by a [`CustomClassifier`] callback.
#[derive(Debug, Clone)]
pub struct CustomNodeInfo {
    pub id: Option<String>,
    pub role: &'static str,
    pub text: Option<String>,
    pub param_id: Option<String>,
    pub enabled: bool,
    pub opacity: f32,
    pub visible_override: Option<bool>,
    pub lint_ignore: bool,
    pub z_index: i32,
}

impl Default for CustomNodeInfo {
    fn default() -> Self {
        Self {
            id: None,
            role: "panel",
            text: None,
            param_id: None,
            enabled: true,
            opacity: 1.0,
            visible_override: None,
            lint_ignore: false,
            z_index: 0,
        }
    }
}

pub type CustomClassifier<'a> = &'a dyn Fn(&EventContext<'_>, Entity) -> Option<CustomNodeInfo>;

#[inline]
fn intersect_bbox(a: BoundingBox, b: BoundingBox) -> BoundingBox {
    let x1 = a.left().max(b.left());
    let y1 = a.top().max(b.top());
    let x2 = a.right().min(b.right());
    let y2 = a.bottom().min(b.bottom());
    if x2 > x1 && y2 > y1 {
        BoundingBox::from_min_max(x1, y1, x2, y2)
    } else {
        BoundingBox::default()
    }
}

#[inline]
fn bbox_has_area(b: BoundingBox) -> bool {
    b.w > 0.5 && b.h > 0.5
}

#[inline]
fn to_rect(b: BoundingBox) -> Rect {
    Rect::new(b.x, b.y, b.w, b.h)
}

#[inline]
fn to_logical_rect(b: BoundingBox, scale: f32) -> Rect {
    Rect::new(b.x / scale, b.y / scale, b.w / scale, b.h / scale)
}

#[inline]
fn is_interactive_role(role: &str) -> bool {
    matches!(
        role,
        "knob" | "button" | "slider" | "dropdown" | "toggle" | "checkbox" | "input" | "tab"
    )
}

struct WalkItem {
    entity: Entity,
    parent: Option<Entity>,
    bounds: BoundingBox,
    clip: BoundingBox,
}

fn collect_tree_dfs(
    ecx: &mut EventContext<'_>,
    entity: Entity,
    parent: Option<Entity>,
    parent_clip: BoundingBox,
    out: &mut Vec<WalkItem>,
) {
    let (bounds, next_clip, children) = ecx.with_current(entity, |c| {
        let b = c.bounds();
        let clip_here = c.clip_region();
        let next_clip = intersect_bbox(parent_clip, clip_here);
        let mut kids = Vec::new();
        let mut i = 0usize;
        while let Some(ch) = c.nth_child(i) {
            kids.push(ch);
            i += 1;
        }
        (b, next_clip, kids)
    });

    out.push(WalkItem {
        entity,
        parent,
        bounds,
        clip: parent_clip,
    });

    for child in children {
        collect_tree_dfs(ecx, child, Some(entity), next_clip, out);
    }
}

/// Walks Vizia's live entity tree and produces a [`UiTreeSnapshot`] suitable for `pluginchamber`.
pub fn dump_vizia_tree(
    cx: &mut Context,
    plugin_id: &str,
    parent_window_id: u32,
    param_ids: &HashMap<ParamPtr, String>,
    classifier: CustomClassifier<'_>,
    extra_nodes: Vec<UiNode>,
) -> UiTreeSnapshot {
    let tooltip_visible = cx.data::<UiShellState>().is_some_and(|s| s.tooltip.visible);

    // Pass 1: collect DFS tree structure + physical bounds + propagated clip regions.
    let (scale, root_bounds, items) = {
        let mut ecx = EventContext::new(cx);
        let scale = ecx.scale_factor().max(0.01);
        let root_bounds = ecx.with_current(Entity::root(), |c| c.bounds());
        let mut items = Vec::with_capacity(512);
        collect_tree_dfs(&mut ecx, Entity::root(), None, root_bounds, &mut items);
        (scale, root_bounds, items)
    };

    // Pass 2: snapshot public `Style::name`, `Style::hidden`, and `Style::role` metadata via `BackendContext`.
    let (names, hidden_set, access_roles) = {
        let mut bcx = BackendContext::new(cx);
        let style = bcx.style();
        let mut names = HashMap::new();
        let mut hidden_set = HashSet::new();
        let mut access_roles = HashMap::new();
        for item in &items {
            if let Some(name) = style.name.get(item.entity) {
                if !name.is_empty() {
                    names.insert(item.entity, name.clone());
                }
            }
            if style.hidden.get(item.entity).copied().unwrap_or(false) {
                hidden_set.insert(item.entity);
            }
            if let Some(role) = style.role.get(item.entity) {
                access_roles.insert(item.entity, *role);
            }
        }
        (names, hidden_set, access_roles)
    };

    // Pass 3: classify each entity using `EventContext::get_view::<V>()` and build `UiNode`s.
    let mut nodes = Vec::with_capacity(items.len() + extra_nodes.len());
    let mut entity_node_id: HashMap<Entity, String> = HashMap::with_capacity(items.len());
    let mut entity_role: HashMap<Entity, &'static str> = HashMap::with_capacity(items.len());
    let mut entity_visible: HashMap<Entity, bool> = HashMap::with_capacity(items.len());
    let mut entity_lint_ignore: HashMap<Entity, bool> = HashMap::with_capacity(items.len());
    let mut used_ids: HashSet<String> = HashSet::with_capacity(items.len());

    {
        let mut ecx = EventContext::new(cx);
        for (seq, item) in items.iter().enumerate() {
            let entity = item.entity;
            let parent_visible = item
                .parent
                .and_then(|p| entity_visible.get(&p).copied())
                .unwrap_or(true);
            let parent_role = item
                .parent
                .and_then(|p| entity_role.get(&p).copied())
                .unwrap_or("panel");
            let parent_lint_ignore = item
                .parent
                .and_then(|p| entity_lint_ignore.get(&p).copied())
                .unwrap_or(false);
            let parent_id = item.parent.and_then(|p| entity_node_id.get(&p).cloned());

            let name_opt = names.get(&entity).cloned();
            let is_hidden = hidden_set.contains(&entity);
            let access_role = access_roles.get(&entity).copied();

            let (
                mut id_candidate,
                role,
                param_id,
                text,
                enabled,
                opacity,
                visible_override,
                mut lint_ignore,
                z_index,
            ) = ecx.with_current(entity, |c| {
                let disabled = c.is_disabled();
                if let Some(custom) = classifier(c, entity) {
                    return (
                        custom.id,
                        custom.role,
                        custom.param_id,
                        custom.text,
                        custom.enabled && !disabled,
                        custom.opacity,
                        custom.visible_override,
                        custom.lint_ignore,
                        custom.z_index,
                    );
                }

                if let Some(knob) = c.get_view::<RotaryKnob>() {
                    let pid = param_ids.get(&knob.inspector_param_ptr()).cloned();
                    let en = knob.inspector_enabled() && !disabled;
                    let op = if en { 1.0 } else { 0.38 };
                    return (
                        pid.clone(),
                        "knob",
                        pid,
                        Some(knob.inspector_text()),
                        en,
                        op,
                        None,
                        false,
                        0,
                    );
                }
                if let Some(sw) = c.get_view::<LedToggleSwitch>() {
                    let pid = param_ids.get(&sw.inspector_param_ptr()).cloned();
                    let txt = sw.inspector_text();
                    return (
                        pid.clone(),
                        "toggle",
                        pid,
                        (!txt.is_empty()).then_some(txt),
                        !disabled,
                        1.0,
                        None,
                        false,
                        0,
                    );
                }
                if let Some(pill) = c.get_view::<ParamStepPill>() {
                    let pid = param_ids.get(&pill.inspector_param_ptr()).cloned();
                    return (
                        pid.clone(),
                        "slider",
                        pid,
                        Some(pill.inspector_text()),
                        !disabled,
                        1.0,
                        None,
                        false,
                        0,
                    );
                }
                if let Some(pbox) = c.get_view::<PitchDragBox>() {
                    let pid = param_ids.get(&pbox.inspector_param_ptr()).cloned();
                    return (
                        None,
                        "slider",
                        pid,
                        Some(pbox.inspector_text()),
                        !disabled,
                        1.0,
                        None,
                        false,
                        0,
                    );
                }
                if let Some(rbox) = c.get_view::<RatioDragBox>() {
                    let pid = param_ids.get(&rbox.inspector_param_ptr()).cloned();
                    return (
                        pid.clone(),
                        "slider",
                        pid,
                        Some(rbox.inspector_text()),
                        !disabled,
                        1.0,
                        None,
                        false,
                        0,
                    );
                }
                if c.get_view::<ScrollDropdown>().is_some() {
                    return (
                        name_opt.clone(),
                        "dropdown",
                        None,
                        None,
                        !disabled,
                        1.0,
                        None,
                        false,
                        0,
                    );
                }
                if c.get_view::<Dropdown>().is_some() {
                    let role = if parent_role == "dropdown" {
                        "panel"
                    } else {
                        "dropdown"
                    };
                    return (
                        name_opt.clone(),
                        role,
                        None,
                        None,
                        !disabled,
                        1.0,
                        None,
                        parent_role == "dropdown",
                        0,
                    );
                }
                if access_role == Some(Role::Dialog) {
                    let open = c.data::<PopupData>().is_some_and(|pd| pd.is_open);
                    return (
                        None,
                        "popover",
                        None,
                        None,
                        open,
                        1.0,
                        Some(open),
                        true,
                        100,
                    );
                }
                if c.get_view::<Button>().is_some()
                    || c.get_view::<ArrowButton>().is_some()
                    || c.get_view::<CrossButton>().is_some()
                {
                    return (
                        name_opt.clone(),
                        "button",
                        None,
                        name_opt.clone(),
                        !disabled,
                        1.0,
                        None,
                        false,
                        0,
                    );
                }
                if access_role == Some(Role::TextField) {
                    return (
                        name_opt.clone(),
                        "input",
                        None,
                        name_opt.clone(),
                        !disabled,
                        1.0,
                        None,
                        false,
                        0,
                    );
                }
                if c.get_view::<MasterMeter>().is_some()
                    || c.get_view::<FxSlotVisualizer>().is_some()
                {
                    return (
                        name_opt.clone(),
                        "canvas",
                        None,
                        None,
                        !disabled,
                        1.0,
                        None,
                        false,
                        0,
                    );
                }
                if c.get_view::<PitchGroupModOverlay>().is_some()
                    || c.get_view::<MultibandXoverDragOverlay>().is_some()
                {
                    return (None, "overlay", None, None, true, 1.0, None, true, 1);
                }
                if name_opt.as_deref() == Some("tooltip") {
                    return (
                        name_opt.clone(),
                        "tooltip",
                        None,
                        None,
                        true,
                        1.0,
                        Some(tooltip_visible),
                        true,
                        300,
                    );
                }
                if c.get_view::<Label>().is_some() {
                    // Labels nested inside interactive controls (e.g., toggle/button/pill) share
                    // their parent's box and should not trigger sibling-overlap lints.
                    let ignore = is_interactive_role(parent_role)
                        || parent_lint_ignore
                        || (!tooltip_visible && name_opt.as_deref() == Some("knob-tooltip-text"));
                    return (
                        None,
                        "label",
                        None,
                        name_opt.clone(),
                        !disabled,
                        1.0,
                        None,
                        ignore,
                        0,
                    );
                }

                (
                    name_opt.clone(),
                    "panel",
                    None,
                    None,
                    !disabled,
                    1.0,
                    None,
                    parent_lint_ignore,
                    0,
                )
            });

            if parent_lint_ignore {
                lint_ignore = true;
            }

            let in_clip =
                bbox_has_area(item.bounds) && bbox_has_area(intersect_bbox(item.bounds, item.clip));
            let visible = match visible_override {
                Some(v) => parent_visible && v && bbox_has_area(item.bounds),
                None => parent_visible && !is_hidden && in_clip,
            };

            let id = if entity == Entity::root() {
                "root".to_string()
            } else {
                let base = id_candidate
                    .take()
                    .filter(|s| !s.is_empty() && !s.contains(' ') && s.len() <= 64)
                    .unwrap_or_else(|| format!("e_{seq}"));
                if used_ids.insert(base.clone()) {
                    base
                } else {
                    let unique = format!("{base}_{seq}");
                    used_ids.insert(unique.clone());
                    unique
                }
            };

            entity_node_id.insert(entity, id.clone());
            entity_role.insert(entity, role);
            entity_visible.insert(entity, visible);
            entity_lint_ignore.insert(entity, lint_ignore);

            // Auto-sized containers without children can report `f32::MAX` extents; report only the
            // visible (clipped) portion and keep them out of geometric lint checks.
            let degenerate = !(item.bounds.w.is_finite() && item.bounds.h.is_finite())
                || item.bounds.w > 1.0e5
                || item.bounds.h > 1.0e5;
            let report_bounds = if degenerate {
                intersect_bbox(item.bounds, item.clip)
            } else {
                item.bounds
            };
            nodes.push(UiNode {
                id,
                parent_id,
                role: role.to_string(),
                param_id,
                text,
                bounds_physical: to_rect(report_bounds),
                bounds_logical: to_logical_rect(report_bounds, scale),
                text_bounds_physical: None,
                visible,
                enabled,
                opacity,
                lint_ignore: lint_ignore || (degenerate && !is_interactive_role(role)),
                z_index,
            });
        }
    }

    nodes.extend(extra_nodes);

    UiTreeSnapshot {
        protocol_version: PROTOCOL_VERSION,
        plugin_id: plugin_id.to_string(),
        parent_window_id,
        scale_factor: scale as f64,
        window_size_physical: [
            root_bounds.w.round().max(0.0) as u32,
            root_bounds.h.round().max(0.0) as u32,
        ],
        window_size_logical: [root_bounds.w / scale, root_bounds.h / scale],
        nodes,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::time::{Duration, Instant};

    use pluginchamber_inspector_protocol::{
        HostMessage, PluginMessage, decode_ndjson, encode_ndjson,
    };

    #[test]
    fn inspector_client_ndjson_hello_and_dump_tree_roundtrip() {
        let (client_stream, mut server_stream) = UnixStream::pair().expect("create unix pair");
        server_stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();

        let win_id = Arc::new(AtomicU32::new(0x00A0_0042));
        let mut client = InspectorClient::new("com.jakehukkanen.j-syn", win_id);
        assert!(client.attach_test_stream(client_stream));
        assert_eq!(client.poll_requests(), 0);

        let mut reader = BufReader::new(server_stream.try_clone().unwrap());
        let mut hello_line = String::new();
        reader.read_line(&mut hello_line).unwrap();
        let hello: PluginMessage = decode_ndjson(&hello_line).unwrap();
        assert_eq!(
            hello,
            PluginMessage::Hello {
                protocol_version: PROTOCOL_VERSION,
                parent_window_id: 0x00A0_0042,
                plugin_id: "com.jakehukkanen.j-syn".into(),
            }
        );

        let req_line = encode_ndjson(&HostMessage::DumpTree { request_id: 99 }).unwrap();
        server_stream.write_all(req_line.as_bytes()).unwrap();
        server_stream.flush().unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut tick = 0;
        while tick == 0 && Instant::now() < deadline {
            tick = client.poll_requests();
            if tick == 0 {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(tick, 1);
        assert_eq!(client.take_pending_requests(), vec![99]);

        let snap = UiTreeSnapshot {
            protocol_version: PROTOCOL_VERSION,
            plugin_id: "com.jakehukkanen.j-syn".into(),
            parent_window_id: 0x00A0_0042,
            scale_factor: 1.0,
            window_size_physical: [1568, 882],
            window_size_logical: [1568.0, 882.0],
            nodes: Vec::new(),
        };
        client.send_snapshot(99, snap.clone());

        let mut resp_line = String::new();
        reader.read_line(&mut resp_line).unwrap();
        let resp: PluginMessage = decode_ndjson(&resp_line).unwrap();
        assert_eq!(
            resp,
            PluginMessage::TreeSnapshot {
                request_id: 99,
                snapshot: snap,
            }
        );
    }
}
