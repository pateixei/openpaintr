//! The editing engine of OpenPaintR: documents being edited, their history,
//! selections, and the rasterizers of every tool. It knows nothing of windows or
//! widgets, and reports errors and labels as translation keys.

#![forbid(unsafe_code)]

pub mod bucket_edges;
pub mod drag;
pub mod editor;
pub mod engine_messages;
pub mod feather;
pub mod files;
pub mod floating;
pub mod geometry;
pub mod glyph_outlines;
pub mod gradient_tool;
pub mod installed_fonts;
pub mod operations;
pub mod paint;
pub mod render_settings;
pub mod scripts;
pub mod selection;
mod shape_paths;
mod soft_cut;
pub mod stroke_raster;
pub mod text_tool;
pub mod tolerance;
pub mod transform_state;
pub mod vector_tools;
