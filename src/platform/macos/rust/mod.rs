pub mod ax;
pub mod bitmap;
pub mod elevate;
pub mod focus;
mod framework;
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

include!("../../../../.native/identifiers.rs");

pub fn app_id(production: bool) -> &'static str {
    if production {
        RELEASE_ID
    } else {
        PREVIEW_ID
    }
}
