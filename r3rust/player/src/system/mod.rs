//! 系统底座的四个子系统：系统事件、挂载表、电源状态机、Type-C 协商读取，
//! 外加 P2 的外部心跳。
//!
//! r145 P1 起，`event` 与 `mounts` 已经接入卡挂载、只读原因与曲库读取失败
//! 三条路径；P2 增加 `watchdog`（界面心跳），`power` 与 `pd` 仍没有调用方。
#![allow(dead_code)]

pub mod event;
pub mod mounts;
pub mod pd;
pub mod power;
pub mod watchdog;
