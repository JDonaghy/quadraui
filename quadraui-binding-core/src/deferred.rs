//! Host calls a binding queues from inside an event handler and applies
//! once the handler has returned.
//!
//! A binding's handler runs while the engine and backend are borrowed for
//! dispatch, so an overlay, window, tray or platform-service call made
//! from inside it cannot run immediately. The binding pushes a
//! [`DeferredAction`] instead and, after dispatch, hands each one to
//! [`apply_deferred_action`] with the live backend. The binding only maps
//! a [`DeferredError`] onto its own exception type; the action vocabulary
//! and what each action does live here, once, for every binding.

use std::cell::RefCell;
use std::path::PathBuf;

use serde::Deserialize;
use std::time::Duration;

use quadraui::{
    Backend, Completions, ContextMenuItem, ContextMenuPlacement, Float, FloatMeasure, ImageSource,
    MessageDialogOptions, Notification, Point, PointerShape, Rect, RichTextPopup, Theme, Toast,
    ToastCorner, Tooltip, WidgetId,
};

use crate::engine::{DialogContentSize, InteractionEngine};
use crate::host::{menu_for_surface, with_tray, with_window, BindingHost};
use crate::layout::StyleOverride;
use crate::services::{
    add_recent_document, begin_drag_out, clear_recent_documents, end_power_save_block,
    remove_as_default_protocol_client, set_as_default_protocol_client, set_dock_menu,
    set_jump_list, set_login_item, update_apply_on_quit, ServiceError,
};
use crate::wire::{
    decode_layout_dialog, decode_layout_node_with_styles, decode_popover, StyleContext,
};
use crate::DecodeError;

/// One queued host call. Each variant carries exactly the arguments the
/// matching immediate call takes, already validated and converted at
/// queue time, except [`Self::Popover`]/[`Self::LayoutDialog`]: resolving
/// their `"content"` subtree's `"class"` keys needs the live backend's
/// theme, so they keep the raw descriptor and [`apply_deferred_action`]
/// decodes it for real against that theme. A binding's own `show_overlay`
/// can still validate the raw descriptor's shape synchronously before
/// queuing either variant, via [`validate_content_bearing_overlay`], so a
/// malformed one is reported from the call that produced it rather than
/// from the later flush.
pub enum DeferredAction {
    MessageDialog(MessageDialogOptions),
    ContextMenu(Vec<ContextMenuItem>, ContextMenuAnchor),
    Toast(Toast, ToastCorner),
    Tooltip(Tooltip, Rect),
    Completions(Completions, Point),
    Float(Float, FloatMeasure),
    RichTextPopup(RichTextPopup, Point),
    Popover(serde_json::Value, FloatMeasure),
    LayoutDialog(serde_json::Value, DialogContentSize),
    /// A fresh content subtree for the open layout dialog, decoded like
    /// `LayoutDialog`'s `"content"`. A render pass applies it at once via
    /// [`apply_pending_layout_dialog_content`].
    SetLayoutDialogContent(serde_json::Value),
    /// A fresh content subtree for the open popover, decoded like
    /// `Popover`'s own `"content"`. A render pass applies it at once via
    /// [`apply_pending_layout_dialog_content`], the same as
    /// [`Self::SetLayoutDialogContent`].
    SetPopoverContent(serde_json::Value),
    /// One of the overlay sentinels (`"context_menu"`, `"message_dialog"`,
    /// `"tooltip"`, `"completions"`, `"float"`/`"popover"`,
    /// `"layout_dialog"`, `"rich_text_popup"`) or a toast id.
    DismissOverlay(String),
    Notification(Notification),
    OpenPath(PathBuf),
    RevealInFileManager(PathBuf),
    MoveToTrash(PathBuf),
    RestoreFromTrash(PathBuf),
    /// `(path, handler_id)` — see
    /// [`quadraui::PlatformServices::open_with`]'s doc. `handler_id` is a
    /// [`quadraui::backend::HandlerApp::id`], typically one `list_handlers`/
    /// `choose_handler` already reported.
    OpenWith(PathBuf, String),
    /// `argv[0]` with `argv[1..]` as its arguments — see
    /// [`quadraui::PlatformServices::run_in_terminal`]'s doc.
    RunInTerminal(Vec<String>),
    Title(String),
    DocumentEdited(bool),
    RepresentedFilename(Option<PathBuf>),
    /// Shows or hides the window's native chrome —
    /// [`quadraui::WindowControl::set_decorated`]. `true` shows it (the
    /// default), `false` hides it so a host painting its own title bar
    /// doesn't get two stacked on top of each other.
    SetDecorated(bool),
    /// Minimizes (iconifies) the window — [`quadraui::WindowControl::minimize`].
    Minimize,
    /// Toggles the window between maximized and restored. Not a
    /// [`quadraui::WindowControl`] method — [`quadraui::Backend::toggle_window_maximize`]
    /// lives on `Backend` directly, so this applies it the same way.
    ToggleMaximize,
    /// Begins an OS-native window drag-to-move gesture —
    /// [`quadraui::Backend::begin_window_drag`].
    BeginWindowDrag,
    /// Begins an OS-native window resize gesture from the given edge —
    /// [`quadraui::Backend::begin_window_resize`].
    BeginWindowResize(quadraui::ResizeEdge),
    TrayIcon(ImageSource),
    TrayTooltip(String),
    TrayMenu(Vec<ContextMenuItem>),
    Cursor(PointerShape),
    /// `(field, value)` pairs already validated against `Theme`'s fields,
    /// merged over the backend's current theme.
    Theme(Vec<(String, serde_json::Value)>),
    ApplyUpdateOnQuit(u64),
    EndPowerSaveBlock(u64),
    SetLoginItem {
        enabled: bool,
        open_hidden: bool,
        args: Vec<String>,
    },
    SetAsDefaultProtocolClient(String),
    RemoveAsDefaultProtocolClient(String),
    BeginDragOut {
        files: Vec<String>,
        text: Option<String>,
    },
    AddRecentDocument(PathBuf),
    ClearRecentDocuments,
    SetDockMenu(serde_json::Value),
    SetJumpList(serde_json::Value),
    ActivateTab(WidgetId, usize),
    // Boxed: `StyleOverride` covers every `Theme`/`Style` token, so storing
    // it inline would dominate the enum's size.
    DefineStyle(String, Box<StyleOverride>),
    /// Moves keyboard focus to the named widget -- [`Backend::set_focus`]'s
    /// live-session-safe counterpart for a binding's own scripted handler,
    /// which only ever sees the event, never the `&mut dyn Backend` a
    /// Rust `AppLogic::handle` gets directly. Queuing it here and applying
    /// it from [`apply_deferred_action`], right after the handler returns
    /// but with the same `backend` still in scope, is what lets
    /// application script code move focus (not just respond to a click/Tab
    /// the runtime's own routing already handles) during a live
    /// `startTui`/`startNative`/`run_tui`/`run_native` session, where the
    /// binding's own event-push entry point is unavailable.
    SetFocus(WidgetId),
}

/// The `"context_menu"` `show_overlay` descriptor: the menu's items.
#[derive(serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ContextMenuOverlayDescriptor {
    pub items: Vec<ContextMenuItem>,
}

/// Where a `"context_menu"` overlay opens: a point (right-click), or a
/// trigger rect it opens against, flipping when there's no room
/// ([`crate::engine::InteractionEngine::open_context_menu_at`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ContextMenuAnchor {
    Point(Point),
    Rect(Rect, ContextMenuPlacement),
}

/// The `"message_dialog"` `show_overlay` descriptor. `severity` is
/// `"info"`, `"question"`, `"warning"` or `"error"`.
#[derive(serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MessageDialogOverlayDescriptor {
    pub title: String,
    pub body: String,
    pub buttons: Vec<quadraui::DialogButton>,
    #[serde(default)]
    pub severity: Option<String>,
}

/// The `"corner"` key a `"toast"` `show_overlay` descriptor carries beside
/// the [`Toast`] fields: `"bottom_right"`, `"bottom_left"`, `"top_right"`
/// or `"top_left"`.
#[derive(serde::Deserialize)]
struct ToastCornerField {
    #[serde(default)]
    corner: Option<String>,
}

/// Every `kind` [`decode_overlay`] accepts.
pub const OVERLAY_KINDS: [&str; 9] = [
    "context_menu",
    "message_dialog",
    "toast",
    "tooltip",
    "completions",
    "float",
    "rich_text_popup",
    "popover",
    "layout_dialog",
];

/// Decodes one `show_overlay(kind, descriptor, anchor)` call into the
/// [`DeferredAction`] that opens it, plus the id the overlay is dismissed
/// by: the descriptor's own id, the popover/layout-dialog chrome id, or
/// `kind` itself for `"context_menu"`/`"message_dialog"`.
///
/// `anchor` is positional: `[x, y, _, _]` for `"completions"` and
/// `"rich_text_popup"`; `[x, y, width, height]` for `"tooltip"` and for
/// `"context_menu"` ([`ContextMenuAnchor::Rect`] when `width` and
/// `height` are both positive, [`ContextMenuAnchor::Point`] otherwise);
/// `[width, height, _, _]` for `"float"`, `"popover"` and
/// `"layout_dialog"` (optional for the last). `"message_dialog"` and
/// `"toast"` ignore it. A binding whose anchor is an object converts it
/// with [`overlay_anchor_from_value`]. Errors carry `what: ` as prefix.
pub fn decode_overlay(
    what: &str,
    kind: &str,
    descriptor: &serde_json::Value,
    anchor: Option<[f32; 4]>,
) -> Result<(DeferredAction, String), String> {
    fn parse<T: serde::de::DeserializeOwned>(
        what: &str,
        value: &serde_json::Value,
    ) -> Result<T, String> {
        T::deserialize(value).map_err(|err| format!("{what}: {err}"))
    }
    let need_anchor = || anchor.ok_or_else(|| format!("{what}: {kind:?} overlay needs an anchor"));
    let peek_chrome_id = |chrome_key: &str| {
        descriptor
            .get(chrome_key)
            .and_then(|chrome| chrome.get("id"))
            .and_then(|id| id.as_str())
            .map(str::to_string)
            .ok_or_else(|| format!("{what}: missing {chrome_key:?}.\"id\" string"))
    };
    match kind {
        "context_menu" => {
            let parsed: ContextMenuOverlayDescriptor = parse(what, descriptor)?;
            let [x, y, width, height] = need_anchor()?;
            let anchor = if width > 0.0 && height > 0.0 {
                ContextMenuAnchor::Rect(Rect::new(x, y, width, height), ContextMenuPlacement::Below)
            } else {
                ContextMenuAnchor::Point(Point::new(x, y))
            };
            Ok((
                DeferredAction::ContextMenu(parsed.items, anchor),
                kind.to_string(),
            ))
        }
        "message_dialog" => {
            let parsed: MessageDialogOverlayDescriptor = parse(what, descriptor)?;
            let severity = parsed
                .severity
                .map(|s| crate::dialog_severity(&s).map_err(|err| format!("{what}: {err}")))
                .transpose()?;
            let opts = crate::message_dialog_options_from_buttons(
                parsed.title,
                parsed.body,
                parsed.buttons,
                severity,
            )
            .map_err(|err| format!("{what}: {err}"))?;
            Ok((DeferredAction::MessageDialog(opts), kind.to_string()))
        }
        "toast" => {
            let toast: Toast = parse(what, descriptor)?;
            let corner: ToastCornerField = parse(what, descriptor)?;
            let corner = corner
                .corner
                .map(|c| crate::toast_corner(&c).map_err(|err| format!("{what}: {err}")))
                .transpose()?
                .unwrap_or_default();
            let id = toast.id.to_string();
            Ok((DeferredAction::Toast(toast, corner), id))
        }
        "tooltip" => {
            let tooltip: Tooltip = parse(what, descriptor)?;
            let [x, y, width, height] = need_anchor()?;
            let id = tooltip.id.to_string();
            Ok((
                DeferredAction::Tooltip(tooltip, Rect::new(x, y, width, height)),
                id,
            ))
        }
        "completions" => {
            let completions: Completions = parse(what, descriptor)?;
            let [x, y, ..] = need_anchor()?;
            let id = completions.id.to_string();
            Ok((
                DeferredAction::Completions(completions, Point::new(x, y)),
                id,
            ))
        }
        "float" => {
            let float: Float = parse(what, descriptor)?;
            let [width, height, ..] = need_anchor()?;
            let id = float.id.to_string();
            Ok((
                DeferredAction::Float(float, FloatMeasure::new(width, height)),
                id,
            ))
        }
        "rich_text_popup" => {
            let popup: RichTextPopup = parse(what, descriptor)?;
            let [x, y, ..] = need_anchor()?;
            let id = popup.id.to_string();
            Ok((DeferredAction::RichTextPopup(popup, Point::new(x, y)), id))
        }
        "popover" => {
            let [width, height, ..] = need_anchor()?;
            let id = peek_chrome_id("float")?;
            Ok((
                DeferredAction::Popover(descriptor.clone(), FloatMeasure::new(width, height)),
                id,
            ))
        }
        "layout_dialog" => {
            let size = match anchor {
                Some([width, height, ..]) => DialogContentSize {
                    width: Some(width),
                    height: Some(height),
                },
                None => DialogContentSize::default(),
            };
            let id = peek_chrome_id("dialog")?;
            Ok((DeferredAction::LayoutDialog(descriptor.clone(), size), id))
        }
        other => Err(format!(
            "{what}: unknown overlay kind {other:?}; expected one of {}",
            OVERLAY_KINDS
                .iter()
                .map(|kind| format!("{kind:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// Decodes a `"popover"`/`"layout_dialog"` descriptor's `"float"`/`"dialog"`
/// chrome and `"content"` subtree against a throwaway default [`Theme`] and
/// empty [`crate::layout::StyleSets`], discarding the result -- lets a
/// binding's own `show_overlay` surface report a malformed descriptor (a
/// missing required field, a wrong type, an unknown key) synchronously,
/// from the call that produced it, through the exact same typed
/// [`DecodeError`] its render-callback decode already maps to an exception
/// subclass, rather than only once [`apply_deferred_action`] redoes this
/// same decode against the live backend's theme once the queued action
/// flushes. A no-op for any other `kind` -- every other overlay kind's own
/// [`decode_overlay`] arm already decodes and validates its descriptor in
/// full, with no live-backend dependency to defer.
///
/// Safe to run twice: resolving a `"class"` name never fails a decode
/// either way (an unknown one just falls back to no override, the same
/// `StyleSets::resolve` behavior [`crate::wire::decode_layout_node`]'s own
/// throwaway context already relies on), so this pass fails exactly when
/// the later one would, and otherwise its decoded value is simply dropped.
pub fn validate_content_bearing_overlay(
    what: &str,
    kind: &str,
    descriptor: &serde_json::Value,
) -> Result<(), DecodeError> {
    let sets = crate::layout::StyleSets::new();
    let theme = Theme::default();
    let styles = StyleContext::new(&sets, &theme);
    let diagnostics = crate::wire::DecodeDiagnostics::warn();
    match kind {
        "popover" => decode_popover(what, descriptor, styles, &diagnostics).map(drop),
        "layout_dialog" => decode_layout_dialog(what, descriptor, styles, &diagnostics).map(drop),
        _ => Ok(()),
    }
}

/// Converts an object-shaped `show_overlay` anchor into [`decode_overlay`]'s
/// positional one, reading the shape `kind` expects: `{x, y}` for
/// `"completions"`/`"rich_text_popup"`, `{x, y, width, height}` for
/// `"tooltip"`, either for `"context_menu"`, `{width, height}` for
/// `"float"`/`"popover"`/`"layout_dialog"`. `"message_dialog"`, `"toast"`
/// and an unknown kind yield `[0.0; 4]`; [`decode_overlay`] reports it.
pub fn overlay_anchor_from_value(
    what: &str,
    kind: &str,
    anchor: &serde_json::Value,
) -> Result<[f32; 4], String> {
    #[derive(serde::Deserialize)]
    struct Size {
        width: f32,
        height: f32,
    }
    let err = |err: serde_json::Error| format!("{what}: {err}");
    match kind {
        // `{x, y, width, height}` is a trigger rect; `{x, y}` falls through.
        "context_menu" if Rect::deserialize(anchor).is_ok() => {
            let rect = Rect::deserialize(anchor).map_err(err)?;
            Ok([rect.x, rect.y, rect.width, rect.height])
        }
        "context_menu" | "completions" | "rich_text_popup" => {
            let point = Point::deserialize(anchor).map_err(err)?;
            Ok([point.x, point.y, 0.0, 0.0])
        }
        "tooltip" => {
            let rect = Rect::deserialize(anchor).map_err(err)?;
            Ok([rect.x, rect.y, rect.width, rect.height])
        }
        "float" | "popover" | "layout_dialog" => {
            let size = Size::deserialize(anchor).map_err(err)?;
            Ok([size.width, size.height, 0.0, 0.0])
        }
        _ => Ok([0.0; 4]),
    }
}

/// Why [`apply_deferred_action`] could not complete an action. `op` names
/// the host call, for the binding's error message.
#[derive(Debug)]
pub enum DeferredError {
    /// A popover or layout-dialog descriptor failed to decode.
    Decode(DecodeError),
    /// A backend window, tray or platform-service call failed.
    Backend {
        op: &'static str,
        error: quadraui::BackendError,
    },
    /// A [`crate::services`] helper failed.
    Service {
        op: &'static str,
        error: ServiceError,
    },
}

fn backend_call(
    op: &'static str,
    result: quadraui::ServiceResult<()>,
) -> Result<(), DeferredError> {
    result.map_err(|error| DeferredError::Backend { op, error })
}

fn service_call(op: &'static str, result: Result<(), ServiceError>) -> Result<(), DeferredError> {
    result.map_err(|error| DeferredError::Service { op, error })
}

/// Applies one queued action against the live `backend`. `what` labels a
/// decode error from a [`DeferredAction::Popover`]/
/// [`DeferredAction::LayoutDialog`] descriptor (the binding's own name for
/// its `show_overlay` call).
pub fn apply_deferred_action(
    action: DeferredAction,
    backend: &mut dyn Backend,
    engine: &mut InteractionEngine,
    host: &mut BindingHost,
    what: &str,
) -> Result<(), DeferredError> {
    let is_popover = matches!(action, DeferredAction::SetPopoverContent(_));
    match action {
        DeferredAction::MessageDialog(opts) => {
            engine.open_message_dialog(opts, backend);
        }
        DeferredAction::ContextMenu(items, ContextMenuAnchor::Point(at)) => {
            engine.open_context_menu(items, at, backend)
        }
        DeferredAction::ContextMenu(items, ContextMenuAnchor::Rect(rect, placement)) => {
            engine.open_context_menu_at(items, rect, placement, backend)
        }
        DeferredAction::Toast(toast, corner) => {
            engine.show_toast(toast, corner);
        }
        DeferredAction::Tooltip(tooltip, anchor) => {
            engine.show_tooltip(tooltip, anchor);
        }
        DeferredAction::Completions(completions, cursor) => {
            engine.show_completions(completions, cursor);
        }
        DeferredAction::Float(float, measure) => {
            engine.show_float(float, measure, backend);
        }
        DeferredAction::RichTextPopup(popup, anchor) => {
            engine.show_rich_text_popup(popup, anchor);
        }
        DeferredAction::Popover(value, measure) => {
            let decoded = {
                let theme = backend.theme();
                let styles = StyleContext::new(&host.style_sets, &theme);
                decode_popover(what, &value, styles, &host.wire_diagnostics)
            }
            .map_err(DeferredError::Decode)?;
            engine.show_popover_layout(decoded.chrome, measure, decoded.content, backend);
        }
        DeferredAction::LayoutDialog(value, size) => {
            let decoded = {
                let theme = backend.theme();
                let styles = StyleContext::new(&host.style_sets, &theme);
                decode_layout_dialog(what, &value, styles, &host.wire_diagnostics)
            }
            .map_err(DeferredError::Decode)?;
            engine.open_layout_dialog(decoded.chrome, decoded.content, size, backend);
        }
        DeferredAction::SetLayoutDialogContent(value)
        | DeferredAction::SetPopoverContent(value) => {
            let content = {
                let theme = backend.theme();
                let styles = StyleContext::new(&host.style_sets, &theme);
                decode_layout_node_with_styles(what, &value, styles, &host.wire_diagnostics)
            }
            .map_err(DeferredError::Decode)?;
            if is_popover {
                engine.set_popover_content(content);
            } else {
                engine.set_layout_dialog_content(content);
            }
        }
        DeferredAction::DismissOverlay(id) => match id.as_str() {
            "context_menu" => {
                engine.dismiss_context_menu(backend);
            }
            "message_dialog" => {
                engine.close_message_dialog(backend);
            }
            "tooltip" => {
                engine.hide_tooltip();
            }
            "completions" => {
                engine.dismiss_completions();
            }
            // A popover is a float this engine paints content into, so
            // either sentinel closes it.
            "float" | "popover" => {
                engine.dismiss_float(backend);
            }
            "layout_dialog" => {
                engine.close_layout_dialog(backend);
            }
            "rich_text_popup" => {
                engine.dismiss_rich_text_popup();
            }
            toast_id => {
                engine.dismiss_toast(WidgetId::new(toast_id));
            }
        },
        DeferredAction::Notification(notification) => backend_call(
            "send_notification",
            backend.services().send_notification(notification),
        )?,
        DeferredAction::OpenPath(path) => {
            backend_call("open_path", backend.services().open_path(&path))?
        }
        DeferredAction::RevealInFileManager(path) => backend_call(
            "reveal_in_file_manager",
            backend.services().reveal_in_file_manager(&path),
        )?,
        DeferredAction::MoveToTrash(path) => {
            backend_call("move_to_trash", backend.services().move_to_trash(&path))?
        }
        DeferredAction::RestoreFromTrash(path) => backend_call(
            "restore_from_trash",
            backend.services().restore_from_trash(&path),
        )?,
        DeferredAction::OpenWith(path, handler_id) => backend_call(
            "open_with",
            backend.services().open_with(&path, &handler_id),
        )?,
        DeferredAction::RunInTerminal(argv) => {
            backend_call("run_in_terminal", backend.services().run_in_terminal(&argv))?
        }
        DeferredAction::Title(title) => {
            backend_call("set_title", with_window(backend, |w| w.set_title(&title)))?
        }
        DeferredAction::DocumentEdited(edited) => backend_call(
            "set_document_edited",
            with_window(backend, |w| w.set_document_edited(edited)),
        )?,
        DeferredAction::RepresentedFilename(path) => backend_call(
            "set_represented_filename",
            with_window(backend, |w| w.set_represented_filename(path.as_deref())),
        )?,
        DeferredAction::SetDecorated(decorated) => backend_call(
            "set_decorated",
            with_window(backend, |w| w.set_decorated(decorated)),
        )?,
        DeferredAction::Minimize => {
            backend_call("minimize", with_window(backend, |w| w.minimize()))?
        }
        DeferredAction::ToggleMaximize => {
            backend.toggle_window_maximize();
        }
        DeferredAction::BeginWindowDrag => {
            backend.begin_window_drag();
        }
        DeferredAction::BeginWindowResize(edge) => {
            backend.begin_window_resize(edge);
        }
        DeferredAction::TrayIcon(icon) => {
            backend_call("set_tray_icon", with_tray(backend, |t| t.set_icon(icon)))?
        }
        DeferredAction::TrayTooltip(tooltip) => backend_call(
            "set_tray_tooltip",
            with_tray(backend, |t| t.set_tooltip(&tooltip)),
        )?,
        DeferredAction::TrayMenu(items) => {
            let menu = menu_for_surface(WidgetId::new("qui-tray-menu"), items);
            backend_call("set_tray_menu", with_tray(backend, |t| t.set_menu(&menu)))?
        }
        DeferredAction::Cursor(shape) => {
            backend.set_cursor(shape);
        }
        DeferredAction::Theme(overrides) => {
            let mut value =
                serde_json::to_value(backend.theme()).expect("Theme serializes to a JSON object");
            let obj = value
                .as_object_mut()
                .expect("Theme serializes to a JSON object");
            for (key, json) in overrides {
                obj.insert(key, json);
            }
            let theme: Theme = serde_json::from_value(value)
                .expect("theme overrides are validated when they are queued");
            backend.set_theme(theme);
        }
        DeferredAction::ApplyUpdateOnQuit(handle) => service_call(
            "apply_on_quit",
            update_apply_on_quit(backend.services(), handle),
        )?,
        DeferredAction::EndPowerSaveBlock(handle) => service_call(
            "end_power_save_block",
            end_power_save_block(backend.services(), handle),
        )?,
        DeferredAction::SetLoginItem {
            enabled,
            open_hidden,
            args,
        } => service_call(
            "set_login_item",
            set_login_item(backend.services(), enabled, open_hidden, args),
        )?,
        DeferredAction::SetAsDefaultProtocolClient(scheme) => service_call(
            "set_as_default_protocol_client",
            set_as_default_protocol_client(backend.services(), &scheme),
        )?,
        DeferredAction::RemoveAsDefaultProtocolClient(scheme) => service_call(
            "remove_as_default_protocol_client",
            remove_as_default_protocol_client(backend.services(), &scheme),
        )?,
        DeferredAction::BeginDragOut { files, text } => service_call(
            "begin_drag_out",
            begin_drag_out(backend.services(), files, text),
        )?,
        DeferredAction::AddRecentDocument(path) => service_call(
            "add_recent_document",
            add_recent_document(backend.services(), &path.to_string_lossy()),
        )?,
        DeferredAction::ClearRecentDocuments => service_call(
            "clear_recent_documents",
            clear_recent_documents(backend.services()),
        )?,
        DeferredAction::SetDockMenu(items) => {
            service_call("set_dock_menu", set_dock_menu(backend.services(), items))?
        }
        DeferredAction::SetJumpList(items) => {
            service_call("set_jump_list", set_jump_list(backend.services(), items))?
        }
        DeferredAction::ActivateTab(id, index) => {
            engine.activate_tab(id, index);
        }
        DeferredAction::DefineStyle(name, overrides) => {
            host.style_sets.define(name, *overrides);
            backend.request_frame_in(Duration::ZERO);
        }
        DeferredAction::SetFocus(id) => {
            // `Backend::set_focus`'s bool return reports whether this
            // changed anything -- there is no caller left by the time
            // this queued action applies to report that to. An `id` that
            // isn't actually a tab stop this frame takes effect
            // immediately but is corrected back to "nothing focused" by
            // `FocusTree::sync` on the next render, the same way focus
            // on a widget that was removed from the tree is.
            backend.set_focus(Some(id));
        }
    }
    Ok(())
}

/// Removes every queued [`DeferredAction::SetLayoutDialogContent`] and
/// [`DeferredAction::SetPopoverContent`] from `queue` (other actions stay
/// queued) and applies each now, so a render pass paints the dialog or
/// popover content it just produced in the same frame. Matched actions
/// are removed even when one fails to decode.
pub fn apply_pending_layout_dialog_content(
    queue: &RefCell<std::collections::VecDeque<DeferredAction>>,
    engine: &InteractionEngine,
    host: &BindingHost,
    theme: &Theme,
    what: &str,
) -> Result<(), DeferredError> {
    let queued = std::mem::take(&mut *queue.borrow_mut());
    let (pending, rest): (std::collections::VecDeque<_>, _) = queued.into_iter().partition(|a| {
        matches!(
            a,
            DeferredAction::SetLayoutDialogContent(_) | DeferredAction::SetPopoverContent(_)
        )
    });
    *queue.borrow_mut() = rest;
    for action in pending {
        let (DeferredAction::SetLayoutDialogContent(value)
        | DeferredAction::SetPopoverContent(value)) = &action
        else {
            continue;
        };
        let styles = StyleContext::new(&host.style_sets, theme);
        let content = decode_layout_node_with_styles(what, value, styles, &host.wire_diagnostics)
            .map_err(DeferredError::Decode)?;
        if matches!(action, DeferredAction::SetPopoverContent(_)) {
            engine.set_popover_content(content);
        } else {
            engine.set_layout_dialog_content(content);
        }
    }
    Ok(())
}

#[cfg(feature = "tui")]
#[cfg(test)]
mod tests {
    use super::*;
    use quadraui::tui::TuiBackend;
    use quadraui::{ContextMenu, ContextMenuGlyphs, DrawsPrimitives};

    fn backend() -> TuiBackend {
        TuiBackend::new()
    }

    /// The border ring width the widget contract's own [`ContextMenu`]
    /// layout resolves on `backend` — the same query
    /// `ContextMenuController` makes internally — rather than a value
    /// copied from it, so a change to the real inset shows up here
    /// instead of drifting silently out of sync with this assertion.
    fn painted_border_inset(backend: &dyn Backend) -> f32 {
        let probe = ContextMenu {
            id: WidgetId::new("probe-context-menu-border-inset"),
            items: Vec::new(),
            selected_idx: 0,
            bg: None,
            placement: ContextMenuPlacement::AnchorPoint,
            glyphs: ContextMenuGlyphs::default(),
        };
        backend
            .layout_primitive(Rect::new(0.0, 0.0, 0.0, 0.0), &probe)
            .border_inset
    }

    #[test]
    fn a_failing_backend_call_reports_its_op() {
        let mut backend = backend();
        let mut engine = InteractionEngine::default();
        let mut host = BindingHost::default();
        let err = apply_deferred_action(
            DeferredAction::TrayTooltip("t".into()),
            &mut backend,
            &mut engine,
            &mut host,
            "test",
        )
        .expect_err("the TUI backend has no tray");
        assert!(matches!(
            err,
            DeferredError::Backend {
                op: "set_tray_tooltip",
                ..
            }
        ));
    }

    #[test]
    fn a_failing_service_helper_reports_its_op() {
        let mut backend = backend();
        let mut engine = InteractionEngine::default();
        let mut host = BindingHost::default();
        let err = apply_deferred_action(
            DeferredAction::ClearRecentDocuments,
            &mut backend,
            &mut engine,
            &mut host,
            "test",
        )
        .expect_err("the headless backend has no recent-documents service");
        assert!(matches!(
            err,
            DeferredError::Service {
                op: "clear_recent_documents",
                ..
            }
        ));
    }

    #[test]
    fn a_malformed_popover_is_a_decode_error() {
        let mut backend = backend();
        let mut engine = InteractionEngine::default();
        let mut host = BindingHost::default();
        let err = apply_deferred_action(
            DeferredAction::Popover(
                serde_json::json!({"float": {}}),
                FloatMeasure::new(10.0, 4.0),
            ),
            &mut backend,
            &mut engine,
            &mut host,
            "show_overlay",
        )
        .expect_err("a popover without content does not decode");
        assert!(matches!(err, DeferredError::Decode(_)));
    }

    /// A popover's `"float"` chrome missing a required field fails
    /// [`validate_content_bearing_overlay`] with the exact typed
    /// [`DecodeError`] [`apply_deferred_action`] would raise later -- the
    /// call a binding's own `show_overlay` makes before ever queuing a
    /// [`DeferredAction`], so a malformed descriptor is reported from the
    /// call that produced it, through its own typed exception mapping,
    /// rather than only once a later, unrelated flush applies the action.
    #[test]
    fn a_malformed_popover_fails_validation_before_queuing() {
        let popover = serde_json::json!({
            "float": {"id": "p"},
            "content": {"id": "x", "text_display": {"id": "x", "lines": []}},
        });
        let err = validate_content_bearing_overlay("showOverlay", "popover", &popover)
            .err()
            .expect("a float chrome with no anchor does not decode");
        assert!(err.to_string().contains("anchor"), "{err}");
    }

    /// Same as [`a_malformed_popover_fails_validation_before_queuing`] for
    /// `"layout_dialog"`'s own `"dialog"` chrome key -- a dialog needs no
    /// `"anchor"`, so this exercises a different required field
    /// (`"content"` itself, missing here) through the same early-validation
    /// path, and lands on [`DecodeError::MissingField`] rather than
    /// [`DecodeError::Borrow`].
    #[test]
    fn a_malformed_layout_dialog_fails_validation_before_queuing() {
        let dialog = serde_json::json!({"dialog": {"id": "d", "title": "Dialog"}});
        let err = validate_content_bearing_overlay("showOverlay", "layout_dialog", &dialog)
            .err()
            .expect("a layout dialog with no content does not decode");
        assert!(matches!(err, DecodeError::MissingField { .. }), "{err:?}");
    }

    /// A no-op for any kind that is not content-bearing -- its own
    /// [`decode_overlay`] arm already validates in full, with no live
    /// theme to defer.
    #[test]
    fn validate_content_bearing_overlay_is_a_noop_for_every_other_kind() {
        validate_content_bearing_overlay("showOverlay", "toast", &serde_json::json!({}))
            .expect("not a content-bearing overlay kind");
    }

    #[test]
    fn decode_overlay_returns_each_kinds_dismiss_id() {
        let menu = serde_json::json!({"items": []});
        let (action, id) = decode_overlay("t", "context_menu", &menu, Some([1.0, 2.0, 0.0, 0.0]))
            .expect("decodes");
        assert!(matches!(
            action,
            DeferredAction::ContextMenu(_, ContextMenuAnchor::Point(p)) if p == Point::new(1.0, 2.0)
        ));
        assert_eq!(id, "context_menu");

        let tip = serde_json::json!({"id": "tip:1", "text": "hi"});
        let (action, id) =
            decode_overlay("t", "tooltip", &tip, Some([1.0, 2.0, 3.0, 4.0])).expect("decodes");
        assert!(
            matches!(action, DeferredAction::Tooltip(_, r) if r == Rect::new(1.0, 2.0, 3.0, 4.0))
        );
        assert_eq!(id, "tip:1");

        let popover = serde_json::json!({
            "float": {
                "id": "pop:1",
                "anchor": {
                    "rect": {"x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0},
                    "preferred": "Bottom",
                    "margin": 0.0,
                },
            },
            "content": {"id": "a", "button": {"id": "a", "label": "A"}},
        });
        let (_, id) =
            decode_overlay("t", "popover", &popover, Some([10.0, 4.0, 0.0, 0.0])).expect("decodes");
        assert_eq!(id, "pop:1");
    }

    #[test]
    fn decode_overlay_rejects_an_unknown_kind_and_a_missing_anchor() {
        let err = decode_overlay("show_overlay", "nope", &serde_json::json!({}), None)
            .err()
            .expect("unknown kind");
        assert!(
            err.starts_with("show_overlay: unknown overlay kind \"nope\""),
            "{err}"
        );
        let tip = serde_json::json!({"id": "tip:1", "text": "hi"});
        let err = decode_overlay("show_overlay", "tooltip", &tip, None)
            .err()
            .expect("tooltip needs an anchor");
        assert!(err.contains("needs an anchor"), "{err}");
    }

    #[test]
    fn overlay_anchor_from_value_reads_the_shape_each_kind_expects() {
        let point = serde_json::json!({"x": 3.0, "y": 4.0});
        assert_eq!(
            overlay_anchor_from_value("t", "completions", &point),
            Ok([3.0, 4.0, 0.0, 0.0])
        );
        let size = serde_json::json!({"width": 20.0, "height": 6.0});
        assert_eq!(
            overlay_anchor_from_value("t", "float", &size),
            Ok([20.0, 6.0, 0.0, 0.0])
        );
        assert!(overlay_anchor_from_value("t", "float", &point).is_err());

        // A `"context_menu"` anchor keeps accepting a plain `{x, y}`
        // point, unchanged.
        assert_eq!(
            overlay_anchor_from_value("t", "context_menu", &point),
            Ok([3.0, 4.0, 0.0, 0.0])
        );
        // ... and now also accepts `{x, y, width, height}` -- a trigger
        // rect, read through the same positional slots.
        let rect = serde_json::json!({"x": 1.0, "y": 2.0, "width": 10.0, "height": 1.0});
        assert_eq!(
            overlay_anchor_from_value("t", "context_menu", &rect),
            Ok([1.0, 2.0, 10.0, 1.0])
        );
    }

    /// [`decode_overlay`]'s `"context_menu"` arm: a positive `width`/
    /// `height` in the anchor decodes a [`ContextMenuAnchor::Rect`] with
    /// [`ContextMenuPlacement::Below`]; a zero-size (or absent) anchor
    /// keeps decoding a plain [`ContextMenuAnchor::Point`], the
    /// pre-existing behaviour.
    #[test]
    fn decode_overlay_context_menu_reads_a_rect_anchor_defaulting_to_below() {
        let items = serde_json::json!({"items": []});
        let (action, _) = decode_overlay("t", "context_menu", &items, Some([1.0, 2.0, 10.0, 1.0]))
            .expect("decodes");
        assert!(matches!(
            action,
            DeferredAction::ContextMenu(
                _,
                ContextMenuAnchor::Rect(rect, ContextMenuPlacement::Below)
            ) if rect == Rect::new(1.0, 2.0, 10.0, 1.0)
        ));

        // Zero-size anchor: still a point, same as before this kind
        // accepted a rect at all.
        let (action, _) = decode_overlay("t", "context_menu", &items, Some([1.0, 2.0, 0.0, 0.0]))
            .expect("decodes");
        assert!(matches!(
            action,
            DeferredAction::ContextMenu(_, ContextMenuAnchor::Point(p)) if p == Point::new(1.0, 2.0)
        ));
    }

    /// End-to-end through [`apply_deferred_action`]: a rect-anchored
    /// `"context_menu"` with room below the trigger opens with its top at
    /// the trigger's bottom edge; the same trigger near the bottom of the
    /// viewport, with no room underneath, auto-flips above so the menu's
    /// bottom sits at the trigger's top edge instead -- the menu's painted
    /// box (border ring included) never overlaps the trigger's bounds either way,
    /// unlike a point anchor, which opens the menu at the click point
    /// with no relation to any particular trigger's bounds at all.
    #[test]
    fn apply_deferred_action_context_menu_rect_anchor_opens_below_or_flips_above() {
        // The modal stack records the items box; TUI paints a border ring
        // around it, and that painted edge is what must clear the trigger.
        let items =
            serde_json::json!({"items": [{"id": "a", "label": {"spans": [{"text": "A"}]}}]});

        let mut engine = InteractionEngine::default();
        let mut host = BindingHost::default();
        {
            let mut backend = backend();
            let border_inset = painted_border_inset(&backend);
            let trigger = Rect::new(2.0, 2.0, 10.0, 1.0);
            let (action, _) = decode_overlay(
                "t",
                "context_menu",
                &items,
                Some([trigger.x, trigger.y, trigger.width, trigger.height]),
            )
            .expect("decodes");
            apply_deferred_action(action, &mut backend, &mut engine, &mut host, "t")
                .expect("opening a context menu cannot fail");
            let bounds = backend
                .modal_stack_handle()
                .borrow()
                .top()
                .map(|e| e.bounds)
                .expect("the menu is open");
            assert_eq!(
                bounds.y - border_inset,
                trigger.y + trigger.height,
                "painted ring of {bounds:?} should sit flush below the trigger"
            );
        }

        let mut backend2 = backend();
        let border_inset = painted_border_inset(&backend2);
        let vp = backend2.viewport();
        let trigger = Rect::new(2.0, vp.height - 1.0, 10.0, 1.0);
        let (action, _) = decode_overlay(
            "t",
            "context_menu",
            &items,
            Some([trigger.x, trigger.y, trigger.width, trigger.height]),
        )
        .expect("decodes");
        apply_deferred_action(action, &mut backend2, &mut engine, &mut host, "t")
            .expect("opening a context menu cannot fail");
        let bounds = backend2
            .modal_stack_handle()
            .borrow()
            .top()
            .map(|e| e.bounds)
            .expect("the menu is open");
        assert!(
            bounds.y + bounds.height + border_inset <= trigger.y,
            "painted ring of {bounds:?} should sit above trigger {trigger:?}"
        );
    }

    #[test]
    fn a_defined_style_is_registered_on_the_host() {
        let mut backend = backend();
        let mut engine = InteractionEngine::default();
        let mut host = BindingHost::default();
        apply_deferred_action(
            DeferredAction::DefineStyle("accent".into(), Box::default()),
            &mut backend,
            &mut engine,
            &mut host,
            "test",
        )
        .expect("defining a style cannot fail");
        assert!(host
            .style_sets
            .get("accent", &quadraui::Theme::default())
            .is_some());
    }

    #[test]
    fn set_focus_moves_focus_on_the_backend() {
        let mut backend = backend();
        let mut engine = InteractionEngine::default();
        let mut host = BindingHost::default();
        assert_eq!(backend.focus_tree().focused(), None);
        apply_deferred_action(
            DeferredAction::SetFocus(WidgetId::new("tree")),
            &mut backend,
            &mut engine,
            &mut host,
            "test",
        )
        .expect("moving focus cannot fail");
        assert_eq!(
            backend.focus_tree().focused(),
            Some(&(WidgetId::new("tree"), None))
        );
    }
}
