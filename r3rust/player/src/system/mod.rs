//! 系统底座的四个子系统：系统事件、挂载表、电源状态机、Type-C 协商读取。
//!
//! r145 P0 只定义接口与宿主单测，没有任何调用方，因此不改动现有行为。
//! 后续阶段的接入顺序见 docs/DEV-BOARD.md 的 r145 里程碑。
#![allow(dead_code)]

pub mod event;
pub mod mounts;
pub mod pd;
pub mod power;
