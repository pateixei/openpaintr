//! The operation registry: every adjustment and effect, whatever its provider,
//! reaches the menus, the shortcuts, Repeat, and the command line through it.
//! The design is in `docs/plugin-architecture.md`, section 7.

pub mod adjustments;
pub mod auto_level;
pub mod host;
pub mod levels;
pub mod native;
pub mod registry;
pub mod schema;
pub mod session;

pub use host::{
    BorderMode, LastOperation, OperationContext, Prepared, RenderPlan, TILE, TileView, apply,
    apply_to_document, apply_to_editor, prepare,
};
pub use registry::{
    DefaultShortcuts, DialogKind, NATIVE_PREFIX, NativeDialog, Operation, OperationDescriptor,
    OperationId, OperationKind, OperationProvider, Origin, Reduction, Registry,
};
pub use schema::{ControlKind, ControlSpec, ParamBag, ParamValue, Text, UiNode, UiSchema};
pub use session::OperationSession;
