//! Runtime state for the Settings -> Extras tab.
//!
//! Kept out of `app.rs` so the growing set of small tools has one home and the main struct does
//! not gain a field for every text box.

#[derive(Default)]
pub struct ExtrasState {
    pub profile_name: String,
    pub flag_query: String,
    pub theme_name: String,
    pub status: String,
}
