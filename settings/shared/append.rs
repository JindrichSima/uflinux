//! Shared insertion for form rows in boxes, preferences groups and expander rows.
use gtk::prelude::*;

pub trait Append {
    fn append_row(&self, row: &impl IsA<gtk::Widget>);
}
