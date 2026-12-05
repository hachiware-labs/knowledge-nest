//! The stages of the flow on the framework (docs/framework.md): each stage fixes its layer's
//! interfaces and the data that crosses them, and its modules are built against those.

pub mod extract;
