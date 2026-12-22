//! Neutral printing API for the application.
//!
//! The implementation lives with the platform backends; callers continue to
//! use this module without depending on a particular operating system.

pub(crate) use crate::platform::printing::*;
