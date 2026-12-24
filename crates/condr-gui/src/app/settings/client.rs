//! The App section's pages: this Client's own preferences, which never change with the
//! Device picked (ADR 0089).

mod about;
mod appearance;
mod developer;
mod external_apps;
mod licenses;
mod notifications;
mod power;
mod shortcuts;
mod sidebar;
mod terminal;

use super::*;

pub(in crate::app) use about::*;
pub(in crate::app) use appearance::*;
pub(in crate::app) use developer::*;
pub(in crate::app) use external_apps::*;
pub(in crate::app) use licenses::*;
pub(in crate::app) use notifications::*;
pub(in crate::app) use power::*;
pub(in crate::app) use shortcuts::*;
pub(in crate::app) use sidebar::*;
pub(in crate::app) use terminal::*;
