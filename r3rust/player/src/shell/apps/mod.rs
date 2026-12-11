//! Built-in apps. Each module owns its state and drawing; the shell only
//! routes events and shared services to the app on top of the stack.

pub mod home;
pub mod icons;
pub mod library;
pub mod player;
pub mod settings;
pub mod tools;
