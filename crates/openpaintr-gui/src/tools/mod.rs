//! Every tool's answer to the pointer, and its options in the toolbar.
//!
//! The canvas handles what all tools share, such as sessions, panning, and
//! resizing, and hands the rest to the active tool's controller. A new tool
//! needs a controller and an entry in [`controller`].

mod bucket;
mod drawing;
mod eyedropper;
mod navigation;
mod paint;
pub(super) mod selecting;

use super::canvas::viewport::Layout;
use super::mouse_shortcuts::MouseBindings;
use super::selection::{Point, Selection};
use super::view::CanvasViewport;
use super::{App, Tool};
use eframe::egui;

/// What a tool may read and change.
pub(super) struct ToolContext<'a> {
    pub(super) app: &'a mut App,
}

/// The canvas and the pointer in one frame.
pub(super) struct CanvasPointerEvent<'a> {
    pub(super) ui: &'a egui::Ui,
    /// The image's interaction.
    pub(super) response: &'a egui::Response,
    pub(super) layout: &'a Layout,
    pub(super) viewport: CanvasViewport,
    pub(super) zoom: f32,
    /// The document's size.
    pub(super) size: Point,
    /// Clipped to the image.
    pub(super) painter: &'a egui::Painter,
    /// Where the pointer was pressed.
    pub(super) origin: Option<egui::Pos2>,
    pub(super) pointer: Option<egui::Pos2>,
    pub(super) modifiers: egui::Modifiers,
}

impl CanvasPointerEvent<'_> {
    /// The pixel under a screen position, if it is on the image.
    pub(super) fn document_point(&self, position: egui::Pos2) -> Option<Point> {
        self.viewport.to_pixel(position, self.size)
    }

    /// Whether the pointer is on the image, so a gesture may begin.
    pub(super) fn can_begin(&self) -> bool {
        self.response.hovered()
            || self.response.is_pointer_button_down_on()
            || self.response.clicked()
    }

    /// The pixel where a gesture beginning now starts.
    pub(super) fn start(&self) -> Option<Point> {
        self.origin
            .or(self.pointer)
            .and_then(|position| self.document_point(position))
    }

    /// The cursor of tools that act on pixels.
    pub(super) fn crosshair(&self) -> Option<egui::CursorIcon> {
        (self.response.hovered() || self.response.dragged()).then_some(egui::CursorIcon::Crosshair)
    }
}

pub(super) enum ToolOutcome {
    /// The canvas shows the document's selection.
    Unchanged,
    /// The canvas shows this selection instead.
    Preview(Option<Selection>),
}

pub(super) trait ToolController {
    fn tool(&self) -> Tool;

    /// The tool's options in the toolbar. With `second_row`, those that
    /// [`Self::wraps_options`] go to a second row instead.
    fn options_ui(&mut self, _ui: &mut egui::Ui, _cx: &mut ToolContext, _second_row: bool) {}

    /// Whether some options move to a second row on narrow windows.
    fn wraps_options(&self) -> bool {
        false
    }

    fn wrapped_options_ui(&mut self, _ui: &mut egui::Ui, _cx: &mut ToolContext) {}

    /// Handles the pointer on the canvas.
    fn on_pointer(&mut self, _event: &CanvasPointerEvent, _cx: &mut ToolContext) -> ToolOutcome {
        ToolOutcome::Unchanged
    }

    fn cursor(
        &self,
        event: &CanvasPointerEvent,
        _mouse: &MouseBindings,
    ) -> Option<egui::CursorIcon> {
        event.crosshair()
    }

    /// Marks the tool paints over the image before handling the pointer.
    fn paint_overlay(&self, _event: &CanvasPointerEvent, _cx: &mut ToolContext) {}

    /// Whether the tool moves the view: it answers the pointer ahead of the
    /// other tools, and nothing else is drawn for it.
    fn navigates(&self) -> bool {
        false
    }

    /// Whether dragging pans the canvas.
    fn pans(&self) -> bool {
        false
    }

    /// Whether a click outside the selection removes it.
    fn deselects_outside(&self) -> bool {
        true
    }
}

pub(super) fn controller(tool: Tool) -> Box<dyn ToolController> {
    match tool {
        Tool::Brush | Tool::Pencil | Tool::Eraser | Tool::Recolor | Tool::CloneStamp => {
            Box::new(paint::PaintTool(tool))
        }
        Tool::Bucket => Box::new(bucket::Bucket),
        Tool::Eyedropper => Box::new(eyedropper::Eyedropper),
        Tool::Gradient | Tool::LineCurve | Tool::DrawShape | Tool::Text => {
            Box::new(drawing::DrawingTool(tool))
        }
        Tool::Select(_) | Tool::Lasso => Box::new(selecting::SelectionTool(tool)),
        Tool::Wand => Box::new(selecting::MagicWand),
        Tool::Pan => Box::new(navigation::Hand),
        Tool::Zoom => Box::new(navigation::Zoom),
    }
}
