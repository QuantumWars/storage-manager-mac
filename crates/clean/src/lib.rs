//! Proposes what to clean, and cleans what the person approved.

pub mod finds;
mod propose;
mod remove;
mod running;

pub use propose::{Group, Item, Plan, days_since, item_for_choice, propose};
pub use remove::{Outcome, Target, clean_item, true_path};
pub use running::Running;
pub use rules::{Origin, Refusal, Verdict};

/// Why an item was refused, for a person.
pub fn explain(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::Changed => "It changed since the scan",
        Refusal::Link => "It is a link to somewhere else",
        Refusal::BadPath => "Its path is not one that can be trusted",
        Refusal::OutsideHome => "It is outside your home folder",
        Refusal::Protected => "It is protected or contains something protected",
        Refusal::InUse => "It is in use right now",
        Refusal::NotOnList => "It is not on the list of things to clean",
        Refusal::NoProjectFile => "Its project file is missing, so nothing could make it again",
    }
}
