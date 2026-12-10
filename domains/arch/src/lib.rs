//! 意匠 `dd.arch`: 壁・床・屋根・開口・仕上げ・室・平面図・断面図・建具表。
//! すべての変更は `daidalos_command::execute`(= `Host::execute`)を通る。

mod cmd;
pub mod cutview;
mod dim;
pub mod grid;
mod gridcmd;
mod model;
pub mod note;
mod rebar;
mod room;
pub mod schedule;
mod snap;
mod view;

pub use cmd::{Arch, COMMANDS, by_name, grid_lines, levels, offset, parse_points, walls};
pub use dim::{DimDef, length_locked, solve};
pub use grid::{GridDim, GridPins};
pub use model::*;
pub use room::detect as detect_rooms;
pub use snap::{Opts as SnapOpts, Snap, SnapKind, candidates as snap_candidates, intersect, snap, snap_with};
pub use view::{box_drawing, panel, plan_items, rooms, schedule_ids, schedule_table, section_drawing};
