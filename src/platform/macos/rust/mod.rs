pub mod ax;
pub mod bitmap;
pub mod elevate;
pub mod focus;
pub mod image;
pub mod path_guard;
pub mod process;
pub mod screen;
pub mod selection;
pub mod skylight;
pub mod sleep;
#[cfg(not(feature = "fixtures"))]
pub mod speech;
pub mod window_list;

#[uniffi::export]
pub fn focused_text_input(pid: i32) -> Option<bool> {
    selection::focused_element_editable(pid)
}
