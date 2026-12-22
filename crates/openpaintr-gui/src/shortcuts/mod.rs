mod dialog;
mod profiles;
mod resolve;
#[cfg(test)]
mod tests;

pub use dialog::ShortcutDialog;
pub use resolve::Shortcuts;

use std::collections::BTreeMap;

use eframe::egui::{self, Key, Modifiers};
use serde::{Deserialize, Serialize};

use crate::{
    i18n::{self, text as tr},
    mouse_shortcuts,
    operations::{OperationId, Registry, Text},
};

const FILE_NAME: &str = "shortcuts.json";
/// The name used beside the executable by earlier versions.
const LEGACY_FILE_NAME: &str = "atalhos.json";
const VERSION: u32 = 1;
const PAINT_NET: &str = "Paint.NET";
const ADOBE: &str = "Adobe";

/// Shared surface of the keyboard (`Command`) and mouse (`MouseAction`)
/// binding registries, used by generic profile code.
pub(super) trait BindableAction: Copy + 'static {
    const ALL: &'static [Self];
    fn id(self) -> &'static str;
    fn label_key(self) -> &'static str;
    fn defaults(self, base: Base) -> &'static [&'static str];
}

/// Declares a binding registry enum: each entry has a stable ID (as used in
/// `shortcuts.json`), a translation key and the Paint.NET / Adobe defaults.
macro_rules! bindable_actions {
    (
        $(#[$meta:meta])*
        $vis:vis enum $ty:ident {
            $($action:ident : $id:literal, $label:literal, [$($paint:literal),*], [$($adobe:literal),*];)*
        }
    ) => {
        $(#[$meta])*
        $vis enum $ty { $($action),* }

        impl $ty {
            pub const ALL: &[Self] = &[$(Self::$action),*];

            pub fn id(self) -> &'static str {
                match self { $(Self::$action => $id),* }
            }

            pub fn label(self) -> &'static str {
                $crate::i18n::text(self.label_key())
            }

            pub(super) fn label_key(self) -> &'static str {
                match self { $(Self::$action => $label),* }
            }

            pub(super) fn defaults(self, base: $crate::shortcuts::Base) -> &'static [&'static str] {
                use $crate::shortcuts::Base;
                match (self, base) {
                    $((Self::$action, Base::PaintNet) => &[$($paint),*],
                      (Self::$action, Base::Adobe) => &[$($adobe),*],)*
                }
            }
        }

        impl $crate::shortcuts::BindableAction for $ty {
            const ALL: &'static [Self] = Self::ALL;

            fn id(self) -> &'static str {
                Self::id(self)
            }

            fn label_key(self) -> &'static str {
                Self::label_key(self)
            }

            fn defaults(self, base: $crate::shortcuts::Base) -> &'static [&'static str] {
                Self::defaults(self, base)
            }
        }
    };
}
pub(super) use bindable_actions;

// New commands get a stable ID and entries here and in docs/shortcuts.schema.json.
// Empty defaults identify actions without a corresponding reference shortcut.
macro_rules! actions {
    ($($action:ident : $id:literal, $label:literal, [$($paint:literal),*], [$($adobe:literal),*];)*) => {
        bindable_actions! {
            #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
            pub enum Command {
                $($action : $id, $label, [$($paint),*], [$($adobe),*];)*
            }
        }
    };
}

actions! {
    Brush: "tool.brush", "brush", ["B"], ["B", "Shift+B"];
    Pencil: "tool.pencil", "pencil", ["P"], ["B", "Shift+B"];
    Bucket: "tool.bucket", "bucket", ["F"], ["G", "Shift+G"];
    Eraser: "tool.eraser", "eraser", ["E"], ["E"];
    Eyedropper: "tool.eyedropper", "eyedropper", ["K"], ["I"];
    CloneStamp: "tool.clone_stamp", "clone-stamp", ["L"], ["S"];
    Recolor: "tool.recolor", "recolor", ["R"], ["J"];
    Gradient: "tool.gradient", "gradient", ["G"], ["G", "Shift+G"];
    LineCurve: "tool.line_curve", "line-curve", ["O", "Shift+O"], ["U", "Shift+U"];
    Shape: "tool.shape", "shapes", ["O", "Shift+O"], ["U", "Shift+U"];
    Text: "tool.text", "text", ["T"], ["T"];
    Rectangle: "tool.rectangle_select", "rectangle-select", ["S", "Shift+S"], ["M", "Shift+M"];
    Lasso: "tool.lasso", "lasso", ["S", "Shift+S"], ["L"];
    Ellipse: "tool.ellipse_select", "ellipse-select", ["S", "Shift+S"], ["M", "Shift+M"];
    Wand: "tool.magic_wand", "magic-wand", ["S", "Shift+S"], ["W"];
    Pan: "tool.pan", "hand", ["H"], ["H"];
    Zoom: "tool.zoom", "zoom-tool", ["Z"], ["Z"];
    TemporaryPan: "tool.temporary_pan", "temporary-hand", ["Space"], ["Space"];
    BrushSmaller: "tool.brush_smaller", "brush-narrower", ["OpenBracket"], ["OpenBracket"];
    BrushLarger: "tool.brush_larger", "brush-wider", ["CloseBracket"], ["CloseBracket"];
    BrushSmallerFast: "tool.brush_smaller_fast", "brush-narrower-five", ["Ctrl+OpenBracket"], [];
    BrushLargerFast: "tool.brush_larger_fast", "brush-wider-five", ["Ctrl+CloseBracket"], [];
    New: "file.new", "new-image", ["Ctrl+N"], ["Ctrl+N"];
    Open: "file.open", "open", ["Ctrl+O"], ["Ctrl+O"];
    Save: "file.save", "save", ["Ctrl+S"], ["Ctrl+S"];
    SaveAs: "file.save_as", "save-as", ["Ctrl+Shift+S"], ["Ctrl+Shift+S"];
    Export: "file.export_png", "export-image", [], [];
    Print: "file.print", "print", ["Ctrl+P"], ["Ctrl+P"];
    Close: "file.close", "close-document", ["Ctrl+W", "Ctrl+F4"], ["Ctrl+W"];
    CloseAll: "file.close_all", "close-all", ["Ctrl+Shift+W"], ["Ctrl+Alt+W"];
    Exit: "file.exit", "exit", ["Ctrl+Q"], ["Ctrl+Q"];
    NextDocument: "view.next_document", "next-document", ["Ctrl+Tab", "Ctrl+PageDown"], ["Ctrl+Tab", "Ctrl+PageDown"];
    PrevDocument: "view.prev_document", "previous-document", ["Ctrl+Shift+Tab", "Ctrl+PageUp"], ["Ctrl+Shift+Tab", "Ctrl+PageUp"];
    Undo: "edit.undo", "undo", ["Ctrl+Z"], ["Ctrl+Z"];
    Redo: "edit.redo", "redo", ["Ctrl+Y"], ["Ctrl+Shift+Z"];
    Cut: "edit.cut", "cut", ["Ctrl+X", "Shift+Delete"], ["Ctrl+X", "F2"];
    Copy: "edit.copy", "copy", ["Ctrl+C", "Ctrl+Insert"], ["Ctrl+C", "F3"];
    CopyComposite: "edit.copy_composite", "copy-composite", ["Ctrl+Shift+C"], ["Ctrl+Shift+C"];
    Paste: "edit.paste", "paste", ["Ctrl+V", "Shift+Insert"], ["Ctrl+V", "F4"];
    PasteLayer: "edit.paste_layer", "paste-new-layer", ["Ctrl+Shift+V"], [];
    PasteImage: "edit.paste_image", "paste-new-image", ["Ctrl+Alt+V"], [];
    CopyMask: "selection.copy_mask", "copy-mask", ["Ctrl+Alt+Shift+C"], [];
    PasteMask: "selection.paste_mask", "paste-mask-replace", ["Ctrl+Alt+Shift+V"], [];
    SelectAll: "selection.all", "select-all", ["Ctrl+A"], ["Ctrl+A"];
    Deselect: "selection.clear", "deselect", ["Ctrl+D", "Enter"], ["Ctrl+D"];
    Invert: "selection.invert", "invert-selection", ["Ctrl+I"], ["Ctrl+Shift+I", "Shift+F7"];
    Fill: "selection.fill", "fill-current", ["Backspace"], ["Alt+Backspace"];
    Erase: "selection.erase", "erase-selection", ["Delete"], ["Delete"];
    MovePixels: "selection.move_pixels", "move-transform-pixels", ["M"], ["V"];
    MoveMask: "selection.move_mask", "move-transform-mask", ["M", "Shift+M"], [];
    ZoomIn: "view.zoom_in", "zoom-in", ["Ctrl+Plus", "Ctrl+Equals", "Ctrl+Shift+Plus"], ["Ctrl+Plus", "Ctrl+Equals", "Ctrl+Shift+Plus"];
    ZoomOut: "view.zoom_out", "zoom-out", ["Ctrl+Minus"], ["Ctrl+Minus"];
    Fit: "view.fit", "fit-window", ["Ctrl+B"], ["Ctrl+0"];
    FitSelection: "view.fit_selection", "fit-selection", ["Ctrl+Shift+B"], [];
    ActualSize: "view.actual_size", "actual-size", ["Ctrl+0"], ["Ctrl+1"];
    Fullscreen: "view.fullscreen", "full-screen", ["F11"], ["F11"];
    Grid: "view.pixel_grid", "pixel-grid", [], [];
    Rulers: "view.rulers", "rulers", [], ["Ctrl+R"];
    Crop: "image.crop", "crop-selection", ["Ctrl+Shift+X"], [];
    Resize: "image.resize", "resize-image", ["Ctrl+R"], ["Ctrl+Alt+I"];
    CanvasSize: "image.canvas_size", "canvas-size", ["Ctrl+Shift+R"], ["Ctrl+Alt+C"];
    FlipImageX: "image.flip_horizontal", "flip-image-horizontal", [], [];
    FlipImageY: "image.flip_vertical", "flip-image-vertical", [], [];
    RotateCw: "image.rotate_clockwise", "rotate-image-clockwise", ["Ctrl+H"], [];
    RotateCcw: "image.rotate_counterclockwise", "rotate-image-counterclockwise", ["Ctrl+G"], [];
    RotateHalf: "image.rotate_half", "rotate-image-half", [], [];
    Flatten: "image.flatten", "flatten", ["Ctrl+Shift+F"], [];
    ColorProfile: "image.color_profile", "color-profile", [], [];
    AddLayer: "layer.add", "add-layer", ["Ctrl+Shift+N"], ["Ctrl+Alt+Shift+N"];
    DeleteLayer: "layer.delete", "delete-layer", ["Ctrl+Shift+Delete"], [];
    InsertLayerInPanel: "layer.panel_insert", "layer-panel-insert", ["Insert"], ["Insert"];
    DeleteLayerInPanel: "layer.panel_delete", "layer-panel-delete", ["Delete"], ["Delete"];
    PanelGoUp: "layer.panel_go_up", "layer-panel-go-up", ["ArrowUp"], ["ArrowUp"];
    PanelGoDown: "layer.panel_go_down", "layer-panel-go-down", ["ArrowDown"], ["ArrowDown"];
    PanelGoTop: "layer.panel_go_top", "layer-panel-go-top", ["Home"], ["Home"];
    PanelGoBottom: "layer.panel_go_bottom", "layer-panel-go-bottom", ["End"], ["End"];
    PanelMoveUp: "layer.panel_move_up", "layer-panel-move-up", ["Ctrl+ArrowUp"], ["Ctrl+ArrowUp"];
    PanelMoveDown: "layer.panel_move_down", "layer-panel-move-down", ["Ctrl+ArrowDown"], ["Ctrl+ArrowDown"];
    PanelMoveTop: "layer.panel_move_top", "layer-panel-move-top", ["Ctrl+Shift+ArrowUp"], ["Ctrl+Shift+ArrowUp"];
    PanelMoveBottom: "layer.panel_move_bottom", "layer-panel-move-bottom", ["Ctrl+Shift+ArrowDown"], ["Ctrl+Shift+ArrowDown"];
    PanelToggleLayer: "layer.panel_toggle_visibility", "layer-panel-toggle-visibility", ["Space"], ["Space"];
    PanelProperties: "layer.panel_properties", "layer-panel-properties", ["Enter"], ["Enter"];
    PanelRename: "layer.panel_rename", "layer-panel-rename", ["F2"], ["F2"];
    PanelMenu: "layer.panel_menu", "layer-panel-menu", ["Shift+F10"], ["Shift+F10"];
    PanelRelease: "layer.panel_release", "layer-panel-release", ["Escape"], ["Escape"];
    FocusLayers: "layer.focus_panel", "focus-layers-panel", ["F7"], ["F7"];
    ToggleTools: "view.tools_panel", "tools-panel", ["F5"], [];
    ToggleHistory: "view.history_panel", "history-panel", ["F6"], [];
    RenameLayer: "layer.rename", "rename-layer", [], [];
    DuplicateLayer: "layer.duplicate", "duplicate-layer", ["Ctrl+Shift+D"], ["Ctrl+J"];
    MergeLayerDown: "layer.merge_down", "merge-layer-down", ["Ctrl+M"], ["Ctrl+E"];
    ImportLayer: "layer.import_file", "import-layer-file", [], [];
    LayerProperties: "layer.properties", "layer-properties", ["F4"], [];
    MoveLayerTop: "layer.move_top", "layer-to-top", [], ["Ctrl+Shift+CloseBracket"];
    MoveLayerUp: "layer.move_up", "layer-up", [], ["Ctrl+CloseBracket"];
    MoveLayerDown: "layer.move_down", "layer-down", [], ["Ctrl+OpenBracket"];
    MoveLayerBottom: "layer.move_bottom", "layer-to-bottom", [], ["Ctrl+Shift+OpenBracket"];
    GoTopLayer: "layer.go_top", "select-top-layer", ["Alt+Home"], ["Alt+Period"];
    GoUpLayer: "layer.go_up", "select-layer-above", ["Alt+PageUp"], ["Alt+CloseBracket"];
    GoDownLayer: "layer.go_down", "select-layer-below", ["Alt+PageDown"], ["Alt+OpenBracket"];
    GoBottomLayer: "layer.go_bottom", "select-bottom-layer", ["Alt+End"], ["Alt+Comma"];
    ToggleLayer: "layer.toggle_visibility", "toggle-layer-visibility", ["Ctrl+Comma"], [];
    FlipLayerX: "layer.flip_horizontal", "flip-layer-horizontal", [], [];
    FlipLayerY: "layer.flip_vertical", "flip-layer-vertical", [], [];
    RotateLayerHalf: "layer.rotate_half", "rotate-layer-half", [], [];
    RotateZoom: "layer.rotate_zoom", "layer-rotate-zoom", ["Ctrl+Shift+Z"], [];
    FreeTransform: "edit.free_transform", "free-transform", [], ["Ctrl+T"];
    SwapColors: "color.swap", "toggle-colors", ["X"], ["X"];
    ResetColors: "color.reset", "reset-colors", [], ["D"];
    RepeatOperation: "effects.repeat", "repeat-operation", ["Ctrl+F"], ["Ctrl+Alt+F"];
    Preferences: "settings.preferences", "preferences", [], ["Ctrl+K"];
    Settings: "settings.shortcuts", "configure-shortcuts", ["Alt+X"], ["Ctrl+Alt+Shift+K"];
    Documentation: "help.documentation", "documentation", ["F1"], ["F1"];
    ReportProblem: "help.report_problem", "report-problem", [], [];
    ProjectPage: "help.project_page", "project-page", [], [];
    About: "help.about", "about", [], [];
}

impl Command {
    fn layers_only(self) -> bool {
        matches!(
            self,
            Self::InsertLayerInPanel
                | Self::DeleteLayerInPanel
                | Self::PanelGoUp
                | Self::PanelGoDown
                | Self::PanelGoTop
                | Self::PanelGoBottom
                | Self::PanelMoveUp
                | Self::PanelMoveDown
                | Self::PanelMoveTop
                | Self::PanelMoveBottom
                | Self::PanelToggleLayer
                | Self::PanelProperties
                | Self::PanelRename
                | Self::PanelMenu
                | Self::PanelRelease
        )
    }

    fn cycle_group(self, base: Base) -> Option<u8> {
        match self {
            Self::Rectangle | Self::Ellipse => Some(1),
            Self::Lasso | Self::Wand if base == Base::PaintNet => Some(1),
            Self::MovePixels | Self::MoveMask if base == Base::PaintNet => Some(2),
            Self::Bucket | Self::Gradient if base == Base::Adobe => Some(3),
            Self::LineCurve | Self::Shape => Some(4),
            Self::Brush | Self::Pencil if base == Base::Adobe => Some(5),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Hash)]
pub(super) struct ModFlags {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl ModFlags {
    pub(super) fn from_modifiers(modifiers: Modifiers) -> Self {
        Self {
            ctrl: modifiers.ctrl || modifiers.command,
            alt: modifiers.alt,
            shift: modifiers.shift,
        }
    }

    pub(super) fn any(self) -> bool {
        self.ctrl || self.alt || self.shift
    }

    pub(super) fn matches(self, modifiers: Modifiers) -> bool {
        let primary = modifiers.ctrl || modifiers.command;
        self.ctrl == primary && self.alt == modifiers.alt && self.shift == modifiers.shift
    }

    pub(super) fn all_held(self, modifiers: Modifiers) -> bool {
        let primary = modifiers.ctrl || modifiers.command;
        (!self.ctrl || primary) && (!self.alt || modifiers.alt) && (!self.shift || modifiers.shift)
    }

    pub(super) fn apply_token(&mut self, token: &str) -> bool {
        match token.to_ascii_lowercase().as_str() {
            "ctrl" if !self.ctrl => self.ctrl = true,
            "alt" if !self.alt => self.alt = true,
            "shift" if !self.shift => self.shift = true,
            _ => return false,
        }
        true
    }

    pub(super) fn push_to(self, out: &mut String) {
        for (enabled, modifier) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            if enabled {
                out.push_str(modifier);
            }
        }
    }
}

pub(super) fn parse_key(name: &str) -> Option<Key> {
    Key::from_name(name).or_else(|| {
        Key::ALL
            .iter()
            .copied()
            .find(|candidate| candidate.name().eq_ignore_ascii_case(name))
    })
}

pub(super) fn backfill_entries<'a, S: AsRef<str> + 'a>(
    bindings: &mut BTreeMap<String, Vec<String>>,
    items: impl IntoIterator<Item = (&'a str, &'a [S])>,
    mut is_valid: impl FnMut(&BTreeMap<String, Vec<String>>) -> bool,
) {
    let mut missing = Vec::new();
    for (id, defaults) in items {
        if let std::collections::btree_map::Entry::Vacant(entry) = bindings.entry(id.into()) {
            entry.insert(Vec::new());
            missing.push((id, defaults));
        }
    }
    for (id, defaults) in missing {
        for value in defaults {
            bindings
                .get_mut(id)
                .expect("inserted missing action key")
                .push(value.as_ref().into());
            if !is_valid(bindings) {
                // On schema evolution a new default yields to an existing customization.
                bindings
                    .get_mut(id)
                    .expect("inserted missing action key")
                    .pop();
            }
        }
    }
}

pub(super) fn backfill_missing<A: BindableAction>(
    bindings: &mut BTreeMap<String, Vec<String>>,
    base: Base,
    is_valid: impl FnMut(&BTreeMap<String, Vec<String>>) -> bool,
) {
    backfill_entries(
        bindings,
        A::ALL
            .iter()
            .map(|action| (action.id(), action.defaults(base))),
        is_valid,
    );
}

fn labeled_value_error(key: &str, label_key: &str, value: &str) -> String {
    i18n::format_logical(key, &[&i18n::logical_text(label_key), &value])
}

fn labeled_conflict_error(key: &str, binding: &str, other: &str, action: &str) -> String {
    i18n::format_logical(
        key,
        &[
            &binding,
            &i18n::logical_text(other),
            &i18n::logical_text(action),
        ],
    )
}

/// Error for a binding value that `action` cannot use (`key` takes the
/// action label and the value).
pub(super) fn binding_value_error(key: &str, action: impl BindableAction, value: &str) -> String {
    labeled_value_error(key, action.label_key(), value)
}

/// Error for `binding` claimed by both `other` and `action` (`key` takes the
/// binding and both action labels).
pub(super) fn binding_conflict_error<A: BindableAction>(
    key: &str,
    binding: &str,
    other: A,
    action: A,
) -> String {
    labeled_conflict_error(key, binding, other.label_key(), action.label_key())
}

pub(super) fn binding_editor_row(
    ui: &mut egui::Ui,
    label: impl Into<egui::WidgetText>,
    id: &str,
    text_width: f32,
    values: &mut Vec<String>,
    defaults: &[&str],
) {
    ui.label(label);
    let mut text = values.join(";");
    if ui
        .add_sized(
            [text_width, 19.0],
            egui::TextEdit::singleline(&mut text).id_salt(id),
        )
        .changed()
    {
        *values = text.split(';').map(str::to_string).collect();
    }
    if ui.small_button(tr("preset-default")).clicked() {
        *values = defaults.iter().map(ToString::to_string).collect();
    }
    ui.end_row();
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(super) enum Base {
    #[serde(rename = "Paint.NET")]
    PaintNet,
    Adobe,
}

/// A keyboard action of an entry of the operation registry. The registry
/// supplies these at startup, so that no list of adjustments or effects is
/// written here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationAction {
    /// Stable identifier in `shortcuts.json`.
    pub id: String,
    pub operation: OperationId,
    pub label_key: Text,
    paint_net: Vec<String>,
    adobe: Vec<String>,
}

impl OperationAction {
    #[cfg(test)]
    pub fn new(
        id: impl Into<String>,
        operation: OperationId,
        label_key: impl Into<Text>,
        paint_net: Vec<String>,
        adobe: Vec<String>,
    ) -> Self {
        Self {
            id: id.into(),
            operation,
            label_key: label_key.into(),
            paint_net,
            adobe,
        }
    }

    /// The actions of every registry entry that declares one, except those
    /// whose identifier a command or mouse action already uses.
    pub fn from_registry(registry: &Registry) -> Vec<Self> {
        let mut actions: Vec<Self> = Vec::new();
        for entry in registry.entries() {
            let descriptor = entry.descriptor();
            let Some(id) = &descriptor.shortcut_action else {
                continue;
            };
            let taken = Command::ALL.iter().any(|command| command.id() == id)
                || mouse_shortcuts::MouseAction::ALL
                    .iter()
                    .any(|action| action.id() == id)
                || actions.iter().any(|action| action.id == *id);
            if taken {
                continue;
            }
            actions.push(Self {
                id: id.to_string(),
                operation: descriptor.id.clone(),
                label_key: descriptor.label_key.clone(),
                paint_net: descriptor
                    .shortcuts
                    .paint_net
                    .iter()
                    .map(|key| key.to_string())
                    .collect(),
                adobe: descriptor
                    .shortcuts
                    .adobe
                    .iter()
                    .map(|key| key.to_string())
                    .collect(),
            });
        }
        actions
    }

    fn defaults(&self, base: Base) -> &[String] {
        match base {
            Base::PaintNet => &self.paint_net,
            Base::Adobe => &self.adobe,
        }
    }
}
