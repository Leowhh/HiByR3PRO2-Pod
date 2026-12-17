//! 系统底座的四个子系统：系统事件、挂载表、电源状态机、Type-C 协商读取。
//!
//! r145 P1 起，`event` 与 `mounts` 已经接入卡挂载、只读原因与曲库读取失败
//! 三条路径；`power` 与 `pd` 仍没有调用方，留到 P4 接入。
#![allow(dead_code)]

pub mod event;
pub mod mounts;
pub mod pd;
pub mod power;
