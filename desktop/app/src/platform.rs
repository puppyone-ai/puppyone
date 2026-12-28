//! GPUI adapters are built only in the Desktop. Headless platform services
//! remain available to the Client and Server without pulling in the UI.
pub(crate) use po_platform::platform::*;

pub(crate) mod cli_install;
pub(crate) use views::iphone;
pub(crate) mod screen;
pub(crate) mod views {
    pub(crate) mod capture;
    pub(crate) mod iphone;
    pub(crate) mod screen;
}
