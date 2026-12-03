use super::{i18n::text as tr, selection::Shape, shortcuts::Command};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tool {
    Brush,
    Pencil,
    Bucket,
    Eraser,
    Eyedropper,
    CloneStamp,
    Recolor,
    Gradient,
    LineCurve,
    DrawShape,
    Text,
    Select(Shape),
    Lasso,
    Wand,
    Pan,
    Zoom,
}

impl Tool {
    pub(crate) fn shortcut(self) -> Command {
        match self {
            Self::Brush => Command::Brush,
            Self::Pencil => Command::Pencil,
            Self::Bucket => Command::Bucket,
            Self::Eraser => Command::Eraser,
            Self::Eyedropper => Command::Eyedropper,
            Self::CloneStamp => Command::CloneStamp,
            Self::Recolor => Command::Recolor,
            Self::Gradient => Command::Gradient,
            Self::LineCurve => Command::LineCurve,
            Self::DrawShape => Command::Shape,
            Self::Text => Command::Text,
            Self::Select(Shape::Rectangle) => Command::Rectangle,
            Self::Select(Shape::Ellipse) => Command::Ellipse,
            Self::Lasso => Command::Lasso,
            Self::Wand => Command::Wand,
            Self::Pan => Command::Pan,
            Self::Zoom => Command::Zoom,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        tr(self.label_key())
    }

    pub(crate) fn label_key(self) -> &'static str {
        match self {
            Self::Brush => "brush",
            Self::Pencil => "pencil",
            Self::Bucket => "bucket",
            Self::Eraser => "eraser",
            Self::Eyedropper => "eyedropper",
            Self::CloneStamp => "clone-stamp",
            Self::Recolor => "recolor",
            Self::Gradient => "gradient",
            Self::LineCurve => "line-curve",
            Self::DrawShape => "shapes",
            Self::Text => "text",
            Self::Select(Shape::Rectangle) => "rectangle-select",
            Self::Select(Shape::Ellipse) => "ellipse-select",
            Self::Lasso => "lasso",
            Self::Wand => "magic-wand",
            Self::Pan => "hand",
            Self::Zoom => "zoom",
        }
    }
}
